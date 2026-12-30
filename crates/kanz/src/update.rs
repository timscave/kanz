//! `kanz update`: the newest release takes the place of this program, on a computer where nobody opens the
//! app. It goes online only when somebody runs it. The app has an updater of its own.
//! docs/architecture/updates.md, "The command".

use std::cmp::Ordering;
use std::fs::File;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use clap::{Arg, ArgAction, ArgMatches, Command as Asked};
use kanz_ops::{Code, Problem};
use semver::Version;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::place::Place;
use crate::program;
use crate::reach::age;
use crate::stop::failed;

const OWN: &str = env!("CARGO_PKG_VERSION");
const REPOSITORY: &str = "timscave/kanz";
/// The file of a release with the SHA-256 of the others.
const SUMS: &str = "SHA256SUMS";
/// Where the .deb puts the app.
const OF_THE_DEB: &str = "/opt/Kanz";
/// Another place than GitHub, for the tests: on this computer only.
const FEED: &str = "KANZ_UPDATE_FEED";
/// How long the network may say nothing. A slow one is waited for.
const SILENT: Duration = Duration::from_secs(30);
/// No release is near these, and a wrong answer does not fill the memory.
const LONGEST_LIST: u64 = 8 << 20;
const LARGEST_FILE: u64 = 512 << 20;

pub(crate) fn command() -> Asked {
    Asked::new("update")
        .about("Put the newest version of Kanz in the place of this one")
        .long_about(
            "Looks for a newer version on GitHub, checks what it downloads and puts it in the place of this \
             program. The service goes on with it at once. The budget stays as it is. This is the only \
             command that goes on the internet",
        )
        .arg(
            Arg::new("check")
                .long("check")
                .action(ArgAction::SetTrue)
                .help("Only say whether there is a newer version"),
        )
}

/// GitHub: the list of the releases, and their files.
struct Source {
    agent: ureq::Agent,
    api: String,
    web: String,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

/// How this program came to this computer, and so what an update of it is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// A file that is replaced.
    Program,
    /// A package that only root can install.
    Deb,
}

impl Kind {
    fn file(self, version: &Version) -> String {
        match self {
            Self::Program => format!("kanz-{version}-x86_64"),
            Self::Deb => format!("Kanz-{version}-amd64.deb"),
        }
    }
}

/// The version of the tag of a release. What comes before a release, such as `v0.4.0-rc.1`, has none.
fn version_in(tag: &str) -> Option<Version> {
    let version = Version::parse(tag.strip_prefix('v')?).ok()?;
    (version.pre.is_empty() && version.build.is_empty()).then_some(version)
}

/// The highest release that has what this computer needs, when it is above `own`.
fn choose(releases: &[Release], kind: Kind, own: &Version) -> Option<Version> {
    releases
        .iter()
        .filter(|release| !release.draft && !release.prerelease)
        .filter_map(|release| {
            let version = version_in(&release.tag_name)?;
            let has = |name: &str| release.assets.iter().any(|asset| asset.name == name);
            (has(&kind.file(&version)) && has(SUMS)).then_some(version)
        })
        .max()
        .filter(|version| version > own)
}

/// What `SHA256SUMS` says of a file.
fn sum_of<'a>(sums: &'a str, name: &str) -> Option<&'a str> {
    sums.lines().find_map(|line| {
        let (sum, of) = line.split_once(char::is_whitespace)?;
        // `sha256sum` puts a star before a file that it read as binary.
        (of.trim_start().trim_start_matches('*') == name).then_some(sum)
    })
}

fn is_whole(bytes: &[u8], sum: &str) -> bool {
    let own: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    own.eq_ignore_ascii_case(sum)
}

fn not_reached(error: &ureq::Error) -> Problem {
    Problem::new(
        Code::Internal,
        format!("GitHub was not reached, so nothing changed: {error}."),
    )
    .next("Look at the internet connection of this computer, and try again.")
}

impl Source {
    fn find() -> Result<Self, Problem> {
        let feed = std::env::var(FEED).ok().filter(|feed| !feed.is_empty());
        if let Some(feed) = &feed {
            let port = feed.strip_prefix("http://127.0.0.1:");
            if port.is_none_or(|port| port.parse::<u16>().is_err()) {
                return Err(Problem::invalid(format!(
                    "{FEED} must be http://127.0.0.1:<port>."
                )));
            }
        }
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            // For every address on the way: a file is sent from another one.
            .https_only(feed.is_none())
            .timeout_connect(Some(SILENT))
            .timeout_recv_response(Some(SILENT))
            .timeout_per_read(Some(SILENT))
            .user_agent("kanz")
            .build()
            .into();
        let at = |usual: &str| feed.clone().unwrap_or_else(|| usual.to_owned());
        Ok(Self {
            agent,
            api: at("https://api.github.com"),
            web: at("https://github.com"),
        })
    }

    fn get(&self, address: &str, longest: u64) -> Result<Vec<u8>, Problem> {
        let mut answer = self
            .agent
            .get(address)
            .call()
            .map_err(|error| not_reached(&error))?;
        let status = answer.status().as_u16();
        if status == 403 || status == 429 {
            return Err(Problem::refused(
                "GitHub answers no more questions from this network for now. Nothing changed.",
            )
            .next("Try again in an hour."));
        }
        if status != 200 {
            return Err(Problem::new(
                Code::Internal,
                format!("GitHub answered {status} for {address}. Nothing changed."),
            )
            .next("Try again later."));
        }
        let body = answer.body_mut().with_config().limit(longest);
        body.read_to_vec().map_err(|error| not_reached(&error))
    }

    fn newest(&self, kind: Kind) -> Result<Option<Version>, Problem> {
        let address = format!("{}/repos/{REPOSITORY}/releases?per_page=50", self.api);
        let list = self.get(&address, LONGEST_LIST)?;
        let releases: Vec<Release> = serde_json::from_slice(&list)
            .map_err(|error| failed("GitHub's list of the versions cannot be read", error))?;
        let own = Version::parse(OWN).map_err(|error| failed("The version of Kanz", error))?;
        Ok(choose(&releases, kind, &own))
    }

    /// A file of a release, which is what the release says it is.
    fn file(&self, version: &Version, name: &str) -> Result<Vec<u8>, Problem> {
        let at = |name: &str| {
            format!(
                "{}/{REPOSITORY}/releases/download/v{version}/{name}",
                self.web
            )
        };
        let sums = self.get(&at(SUMS), LONGEST_LIST)?;
        let sums = String::from_utf8_lossy(&sums);
        let sum = sum_of(&sums, name).ok_or_else(|| {
            Problem::refused(format!(
                "The release {version} does not say what {name} has to be. Nothing changed."
            ))
        })?;
        let bytes = self.get(&at(name), LARGEST_FILE)?;
        if !is_whole(&bytes, sum) {
            return Err(Problem::refused(format!(
                "What was downloaded is not the {name} of the release. It was thrown away, and nothing \
                 changed."
            ))
            .next("Try again. If it says so once more, do not install that version by hand either."));
        }
        Ok(bytes)
    }
}

/// A file that is there only until it has its place.
struct Making(PathBuf);

impl Drop for Making {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Writes a new file with nobody else's hands on it, down to the disk.
fn write_new(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Puts `bytes` in the place of `program` in one step, once they have run here and said that they are
/// `version`. Until then the old one stays as it is.
fn put(program: &Path, bytes: &[u8], version: &Version) -> Result<(), Problem> {
    let cannot = |error: std::io::Error| {
        let problem = failed(format!("{} cannot be replaced", program.display()), &error);
        match error.kind() {
            ErrorKind::PermissionDenied => {
                problem.next("Run it as the user who installed Kanz there, or with sudo.")
            }
            _ => problem,
        }
    };
    let folder = program.parent().unwrap_or(Path::new("/"));
    let making = Making(folder.join(format!(".kanz-update-{}", std::process::id())));
    write_new(&making.0, bytes, 0o755).map_err(cannot)?;
    if program::version_of(&making.0) != Some(version.to_string()) {
        return Err(Problem::refused(format!(
            "Kanz {version} does not run on this computer, so {OWN} stays."
        ))
        .next("It may need a newer Linux. README.md of Kanz says which ones it is for."));
    }
    std::fs::rename(&making.0, program)
        .and_then(|()| File::open(folder)?.sync_all())
        .map_err(cannot)
}

/// Asks the program that was just installed. This one is too old for the service by now.
fn ask(program: &Path, place: &Place, what: &[&str]) -> Option<Value> {
    let said = Command::new(program)
        .args(what)
        .arg("--json")
        .arg("--data-dir")
        .arg(place.folder())
        .stdin(Stdio::null())
        .output()
        .ok()?;
    serde_json::from_slice(&said.stdout).ok()
}

/// Has the service run the version that was installed, and says how it is.
fn after(program: &Path, place: &Place, version: &Version, answer: &mut Value) {
    let brought = ask(program, place, &["service", "bring"]);
    if brought.is_some_and(|brought| brought["service"] == false) {
        answer["next"] = json!("Start again what is open, such as the assistant.");
        return;
    }
    let status = ask(program, place, &["service", "status"]).unwrap_or_default();
    if status["running"] == true && status["version"] == version.to_string() {
        answer["service"] = json!(format!("runs {version}"));
    } else {
        answer["service"] = json!("does not run the new version yet");
        answer["next"] = json!("Look at it in a minute with kanz service status.");
    }
}

/// The program that an update replaces, and how.
fn installed() -> Result<(PathBuf, Kind), Problem> {
    if !cfg!(target_arch = "x86_64") {
        return Err(
            Problem::refused("There is no Kanz to download for this kind of computer.")
                .next("Build it from its source, as for the version that is here."),
        );
    }
    let program = program::find()?;
    let image = std::env::var_os("APPDIR").and_then(|image| Path::new(&image).canonicalize().ok());
    if image.is_some_and(|image| program.starts_with(image)) {
        return Err(Problem::refused("This kanz is a part of the AppImage.")
            .next("Open Kanz, and use the button beside Settings."));
    }
    if program.starts_with(OF_THE_DEB) {
        return Ok((program, Kind::Deb));
    }
    if let Some(part) = program::who_else(&program) {
        return Err(Problem::refused(format!(
            "{} is not replaced, since others can change {}.",
            program.display(),
            part.display()
        ))
        .next("Install Kanz where only you or root can write."));
    }
    Ok((program, Kind::Program))
}

/// Leaves the package in the downloads of this user, and says how root installs it.
fn keep_deb(bytes: &[u8], name: &str, version: &Version) -> Result<Value, Problem> {
    let from = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let folder = from("XDG_CACHE_HOME")
        .filter(|folder| folder.is_absolute())
        .or_else(|| from("HOME").map(|home| home.join(".cache")))
        .ok_or_else(|| Problem::invalid("There is no home folder to download to."))?
        .join("kanz");
    let to = folder.join(name);
    let making = Making(folder.join(format!(".{name}-{}", std::process::id())));
    std::fs::create_dir_all(&folder)
        .and_then(|()| write_new(&making.0, bytes, 0o644))
        .and_then(|()| std::fs::rename(&making.0, &to))
        .map_err(|error| failed(format!("{} cannot be written", to.display()), error))?;
    Ok(json!({
        "did": format!("Downloaded Kanz {version} and checked it. It is not installed yet"),
        "next": format!(
            "sudo apt-get install '{}' installs it. The service takes it up by itself.",
            to.display()
        ),
    }))
}

pub(crate) fn run(place: &Place, given: &ArgMatches) -> Result<Value, Problem> {
    let (program, kind) = installed()?;
    let source = Source::find()?;
    let Some(version) = source.newest(kind)? else {
        return Ok(json!({"did": format!("Kanz {OWN} is the newest version. Nothing changed")}));
    };
    if given.get_flag("check") {
        return Ok(json!({
            "did": format!("There is a newer version: {version}. This is {OWN}"),
            "newer": version.to_string(),
            "next": "kanz update installs it.",
        }));
    }
    if !given.get_flag("json") {
        eprintln!("Downloading Kanz {version}");
    }
    let name = kind.file(&version);
    let bytes = source.file(&version, &name)?;
    if kind == Kind::Deb {
        return keep_deb(&bytes, &name, &version);
    }
    // Somebody else may have done it meanwhile.
    if program::version_of(&program).is_some_and(|there| age(&there) == Ordering::Greater) {
        return Err(Problem::refused(
            "A newer version was installed meanwhile. This one changed nothing.",
        ));
    }
    put(&program, &bytes, &version)?;
    let mut answer = json!({
        "did": format!("Updated Kanz from {OWN} to {version}"),
        "program": program,
    });
    after(&program, place, &version, &mut answer);
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, files: &[&str]) -> Release {
        Release {
            tag_name: tag.to_owned(),
            draft: false,
            prerelease: false,
            assets: files
                .iter()
                .map(|name| Asset {
                    name: (*name).to_owned(),
                })
                .collect(),
        }
    }

    fn whole(version: &str) -> Release {
        let file = format!("kanz-{version}-x86_64");
        release(&format!("v{version}"), &[&file, SUMS])
    }

    fn chosen(releases: &[Release], own: &str) -> Option<String> {
        let own = Version::parse(own).unwrap();
        choose(releases, Kind::Program, &own).map(|version| version.to_string())
    }

    #[test]
    fn the_highest_release_above_this_one_is_chosen() {
        // In the order in which they were published: a fix of an older one comes last.
        let all = [whole("0.9.1"), whole("0.10.0"), whole("0.9.0")];
        assert_eq!(chosen(&all, "0.9.0").as_deref(), Some("0.10.0"));
        assert_eq!(chosen(&all, "0.10.0"), None);
        assert_eq!(chosen(&all, "1.0.0"), None, "it never goes back");
        assert_eq!(chosen(&[], "0.9.0"), None);
    }

    #[test]
    fn what_is_no_release_for_this_computer_is_left_out() {
        let (mut draft, mut early) = (whole("2.0.0"), whole("2.0.1"));
        draft.draft = true;
        early.prerelease = true;
        let all = [
            draft,
            early,
            whole("2.0.2-rc.1"),
            release("v2.0.3", &["Kanz-2.0.3-amd64.deb", SUMS]),
            release("v2.0.4", &["kanz-2.0.4-x86_64"]),
            release("2.0.5", &["kanz-2.0.5-x86_64", SUMS]),
            release("v2.0.6", &["kanz-2.0.5-x86_64", SUMS]),
            release("nightly", &[SUMS]),
            whole("1.0.1"),
        ];
        assert_eq!(chosen(&all, "1.0.0").as_deref(), Some("1.0.1"));
        let own = Version::parse("1.0.0").unwrap();
        let deb = choose(&all, Kind::Deb, &own);
        assert_eq!(deb, Some(Version::new(2, 0, 3)));
    }

    #[test]
    fn a_sum_is_the_one_of_the_very_file() {
        let sums = "aa  Kanz-1.0.0-amd64.deb\nbb *kanz-1.0.0-x86_64\ncc  old/kanz-1.0.0-x86_64\n";
        assert_eq!(sum_of(sums, "kanz-1.0.0-x86_64"), Some("bb"));
        assert_eq!(sum_of(sums, "kanz-1.0.0"), None);
        assert_eq!(sum_of("", "kanz-1.0.0-x86_64"), None);
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert!(is_whole(b"", empty) && is_whole(b"", &empty.to_uppercase()));
        assert!(!is_whole(b"x", empty) && !is_whole(b"", "") && !is_whole(b"", &empty[..63]));
    }
}
