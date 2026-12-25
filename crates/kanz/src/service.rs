//! `kanz service`: the server as a service of the person's own systemd, so that it runs with no window
//! open and nobody signed in. While it is installed it is the server of its budget: whoever needs one
//! asks for the service, and nothing else stops it or starts another beside it.

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant};

use clap::{ArgMatches, Command};
use kanz_api::client::Address;
use kanz_commands::admin::write_private;
use kanz_ops::{Code, Problem};
use rustix::process::geteuid;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::place::Place;
use crate::reach::{age, end, newer};
use crate::stop::{Stop, failed};
use crate::{program, settings};

/// The name of the unit. A test sets another one, so that it never touches the one of a person.
const UNIT: &str = "kanz.service";
const UNIT_OF_A_TEST: &str = "KANZ_SERVICE_NAME";
/// How long an installed service may take to answer: it may have to bring the budget to this version.
const ANSWERS: Duration = Duration::from_secs(30);
const LOOK: Duration = Duration::from_millis(50);
/// Runs a program whose path has a quote or a backslash, which systemd does not take as a program.
const SHELL: &str = r#""/bin/sh" "-c" "exec \"$0\" \"$@\"" "#;

pub(crate) fn command() -> Command {
    Command::new("service")
        .about("Run Kanz in the background, with no window and nobody signed in")
        .subcommand_required(true)
        .arg_required_else_help(true)
        .subcommand(
            Command::new("install").about(
                "Have the server start by itself. Again after a change, it changes the rest",
            ),
        )
        .subcommand(Command::new("status").about("Whether it runs, and when it starts by itself"))
        .subcommand(Command::new("remove").about("Take it away. The budget stays where it is"))
        // For the desktop app, which has no systemd of its own to ask.
        .subcommand(Command::new("bring").hide(true))
}

/// What the data directory keeps of its service, in `service.json`.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    unit: String,
    /// The file of the unit.
    file: PathBuf,
    /// The program it runs.
    program: PathBuf,
}

fn kept_in(place: &Place) -> PathBuf {
    place.folder().join("service.json")
}

/// Where the program is copied to when its own place goes away, as in an AppImage.
fn copy_in(place: &Place) -> PathBuf {
    place.folder().join("bin/kanz")
}

impl Kept {
    fn read(place: &Place) -> Option<Self> {
        serde_json::from_str(&std::fs::read_to_string(kept_in(place)).ok()?).ok()
    }

    fn write(&self, place: &Place) -> Result<(), Problem> {
        let path = kept_in(place);
        serde_json::to_string(self)
            .map_err(std::io::Error::from)
            .and_then(|text| write_private(&path, &text))
            .map_err(|error| failed(format!("{} cannot be written", path.display()), error))
    }
}

/// One at a time: several programs may find an old service at once, and one restart is enough.
fn alone(place: &Place) -> Result<File, Problem> {
    let path = place.folder().join("service.lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(&path);
    file.and_then(|file| file.lock().map(|()| file))
        .map_err(|error| failed(format!("{} cannot be locked", path.display()), error))
}

/// Where the person's own systemd answers. A program that cron or su started is not told.
fn runtime_folder() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|folder| !folder.is_empty())
        .map_or_else(
            || PathBuf::from(format!("/run/user/{}", geteuid().as_raw())),
            PathBuf::from,
        )
}

/// Asks the person's own systemd.
fn systemctl(args: &[&OsStr]) -> Result<String, Problem> {
    let said = Process::new("systemctl")
        .arg("--user")
        .env("XDG_RUNTIME_DIR", runtime_folder())
        .args(args)
        // An AppImage sets this for its own libraries.
        .env_remove("LD_LIBRARY_PATH")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| match error.kind() {
            ErrorKind::NotFound => no_systemd(),
            _ => failed("systemctl cannot be run", error),
        })?;
    if said.status.success() {
        return Ok(String::from_utf8_lossy(&said.stdout).into_owned());
    }
    let why = String::from_utf8_lossy(&said.stderr);
    let why = why.trim().trim_end_matches('.');
    if why.contains("not been booted with systemd") {
        return Err(no_systemd());
    }
    if why.contains("bus") {
        return Err(Problem::refused(format!(
            "systemd does not answer for this user: {why}."
        ))
        .next(
            "Sign in to this computer as the user who has the budget, on its screen or with ssh, \
             and try again. sudo and su are not enough.",
        ));
    }
    let what = args
        .first()
        .map_or_else(Default::default, |one| one.to_string_lossy());
    Err(failed(format!("systemctl --user {what} failed"), why))
}

fn no_systemd() -> Problem {
    Problem::refused("This computer has no systemd, so Kanz cannot install a service here.").next(
        "Have what starts programs on this computer run kanz serve, as the user who has the \
         budget. The app and kanz mcp use that server too.",
    )
}

/// What systemd knows of a unit.
#[derive(Debug, Default, PartialEq, Eq)]
struct Unit {
    loaded: bool,
    active: String,
    process: u32,
    enabled: bool,
}

impl Unit {
    fn ask(name: &str) -> Result<Self, Problem> {
        let args = [
            "show",
            name,
            "-p",
            "LoadState,ActiveState,MainPID,UnitFileState",
        ];
        Ok(Self::read(&systemctl(&args.map(OsStr::new))?))
    }

    fn read(said: &str) -> Self {
        let of = |name: &str| {
            let mut lines = said.lines().filter_map(|line| line.split_once('='));
            lines
                .find(|(one, _)| *one == name)
                .map_or("", |(_, value)| value)
        };
        Self {
            loaded: of("LoadState") == "loaded",
            active: of("ActiveState").to_owned(),
            process: of("MainPID").parse().unwrap_or(0),
            enabled: of("UnitFileState") == "enabled",
        }
    }

    fn has(&self, server: &Address) -> bool {
        self.process != 0 && self.process == server.pid
    }
}

/// A path as systemd reads it: in quotes, with what has a meaning there written so that it has none.
fn quoted(path: &Path) -> Result<String, Problem> {
    let text = path
        .to_str()
        .filter(|text| !text.contains(char::is_control));
    let text = text.ok_or_else(|| {
        Problem::refused(format!(
            "{} has a character in its name that systemd does not take.",
            path.display()
        ))
        .next("Give that folder a name of ordinary letters.")
    })?;
    let text = text
        .replace('\\', r"\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    Ok(format!("\"{text}\""))
}

/// The end of the line that starts the server: how a unit is known as the one of this budget.
fn of_the_budget(place: &Place) -> Result<String, Problem> {
    Ok(format!(
        "serve --as-service --data-dir {}\n",
        quoted(place.folder())?
    ))
}

fn text(place: &Place, program: &Path) -> Result<String, Problem> {
    let written = quoted(program)?;
    // Without the colon systemd would put variables in the place of what follows a $.
    let program = if written.contains('\\') || written.contains('\'') {
        format!(":{SHELL}{written}")
    } else {
        format!(":{written}")
    };
    let budget = of_the_budget(place)?;
    Ok(format!(
        "\
# Made by `kanz service install`. `kanz service remove` takes it away.
[Unit]
Description=Kanz, the server of the budget
Documentation=https://github.com/timscave/kanz/blob/main/docs/guides/main-server.md
# It is tried again for as long as it takes: nobody may be at this computer.
StartLimitIntervalSec=0

[Service]
Type=exec
ExecStart={program} {budget}Restart=on-failure
RestartSec=5
TimeoutStopSec=5

[Install]
WantedBy=default.target
"
    ))
}

/// Where the units of a person are, and the name of this one.
fn usual_file() -> Result<PathBuf, Problem> {
    let from = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let folder = from("XDG_CONFIG_HOME")
        .filter(|folder| folder.is_absolute())
        .or_else(|| from("HOME").map(|home| home.join(".config")))
        .ok_or_else(|| Problem::invalid("There is no home folder to install a service in."))?;
    let name = std::env::var(UNIT_OF_A_TEST).unwrap_or_else(|_| UNIT.to_owned());
    Ok(folder.join("systemd/user").join(name))
}

/// The service of this budget. A unit that lost its `service.json` is still known by its text.
fn installed(place: &Place) -> Result<Option<Kept>, Problem> {
    if let Some(kept) = Kept::read(place) {
        return Ok(Some(kept));
    }
    let file = usual_file()?;
    let is_ours = std::fs::read_to_string(&file)
        .is_ok_and(|text| of_the_budget(place).is_ok_and(|budget| text.contains(&budget)));
    Ok(is_ours.then(|| Kept {
        unit: name_of(&file),
        file,
        program: PathBuf::new(),
    }))
}

fn name_of(file: &Path) -> String {
    file.file_name().map_or_else(
        || UNIT.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// This program at a path that stays. The files of an AppImage go when it is closed, so the service
/// has a copy of its own then.
fn that_stays(place: &Place) -> Result<PathBuf, Problem> {
    let program = program::find()?;
    let image = std::env::var_os("APPDIR").and_then(|image| Path::new(&image).canonicalize().ok());
    if !image.is_some_and(|image| program.starts_with(image)) {
        return Ok(program);
    }
    let copy = copy_in(place);
    let own = Some(env!("CARGO_PKG_VERSION"));
    if program::version_of(&copy).as_deref() == own {
        return Ok(copy);
    }
    let making = copy.with_extension("making");
    let folder = place.folder().join("bin");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
        .and_then(|()| std::fs::copy(&program, &making))
        .and_then(|_| File::open(&making)?.sync_all())
        .and_then(|()| std::fs::rename(&making, &copy))
        .map_err(|error| failed(format!("{} cannot be written", copy.display()), error))?;
    if program::version_of(&copy).as_deref() == own {
        return Ok(copy);
    }
    Err(Problem::refused(format!(
        "{} cannot be run, as on a disk that takes no programs.",
        copy.display()
    ))
    .next("Install the .deb, or put kanz in a folder that stays, and run it from there."))
}

/// Writes the unit where it differs, and says whether it did.
fn write(place: &Place, kept: &Kept) -> Result<bool, Problem> {
    let text = text(place, &kept.program)?;
    let is_there = std::fs::read_to_string(&kept.file).is_ok_and(|there| there == text);
    if !is_there {
        let folder = kept.file.parent().unwrap_or(Path::new("/"));
        std::fs::create_dir_all(folder)
            .and_then(|()| write_private(&kept.file, &text))
            .map_err(|error| failed(format!("{} cannot be written", kept.file.display()), error))?;
    }
    // After the unit: whoever reads it asks systemd for that.
    if Kept::read(place).as_ref() != Some(kept) {
        kept.write(place)?;
    }
    if !is_there {
        systemctl(&["daemon-reload".as_ref()])?;
    }
    Ok(!is_there)
}

/// Whether a server runs in that unit, as the kernel knows it without systemd.
fn is_in(unit: &str, server: &Address) -> bool {
    let groups = std::fs::read_to_string(format!("/proc/{}/cgroup", server.pid));
    groups.is_ok_and(|groups| {
        groups
            .lines()
            .any(|line| line.ends_with(&format!("/{unit}")))
    })
}

/// Whether the program of a service is of this version or a newer one.
fn is_fit(program: &Path) -> bool {
    program::version_of(program).is_some_and(|version| age(&version) != Ordering::Less)
}

/// Has the service serve this budget, with this version or a newer one. `false` when it has none, when
/// it cannot start, or when a server that is not the service has the budget: the caller goes on as if
/// there was no service then. Whoever calls it waits for the server to answer.
pub(crate) fn bring(place: &Place) -> Result<bool, Problem> {
    // The usual case, which costs one look.
    if !kept_in(place).exists() {
        return Ok(false);
    }
    let _alone = alone(place)?;
    let Some(mut kept) = Kept::read(place) else {
        return Ok(false);
    };
    let server = place.server();
    let unit = match Unit::ask(&kept.unit) {
        Ok(unit) if unit.loaded => unit,
        // It is the service all the same, and nobody would start it again.
        Err(problem)
            if server
                .as_ref()
                .is_some_and(|server| is_in(&kept.unit, server)) =>
        {
            return Err(problem);
        }
        _ => return Ok(false),
    };
    let is_old = match &server {
        Some(server) if !unit.has(server) => return Ok(false),
        Some(server) => age(&server.version) == Ordering::Less,
        None => false,
    };
    if server.is_some() && !is_old {
        return Ok(true);
    }
    // An update of the package is at the same path. Another one, such as an AppImage beside an older
    // package, takes the place of the program: an older one could not read the budget any more.
    if !is_fit(&kept.program) {
        kept.program = that_stays(place)?;
        write(place, &kept)?;
    }
    let what = if is_old { "restart" } else { "start" };
    match systemctl(&[what.as_ref(), kept.unit.as_ref()]) {
        Ok(_) => Ok(true),
        Err(problem) if is_old => Err(problem),
        Err(_) => Ok(false),
    }
}

/// What to do when the budget is needed without a server and the service is the one that has it.
pub(crate) fn how_to_stop(place: &Place, server: &Address) -> Option<String> {
    let kept = Kept::read(place)?;
    let unit = Unit::ask(&kept.unit).ok()?;
    unit.has(server).then(|| {
        format!(
            "It is the service. Close the app, stop it with systemctl --user stop {name}, and start \
             it again after this with systemctl --user start {name}.",
            name = kept.unit
        )
    })
}

/// Whether this user's services run while nobody is signed in. `None` when that is not known.
fn lingers() -> Option<bool> {
    let user = geteuid().as_raw().to_string();
    let said = Process::new("loginctl")
        .args(["show-user", &user, "-p", "Linger"])
        .env_remove("LD_LIBRARY_PATH")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    match String::from_utf8_lossy(&said.stdout).trim() {
        "Linger=yes" => Some(true),
        "Linger=no" => Some(false),
        _ => None,
    }
}

fn status(place: &Place) -> Result<Value, Problem> {
    let kept = installed(place)?;
    // Asked also when there is none, so that a computer without systemd says so.
    let name = kept.as_ref().map_or(UNIT, |kept| &kept.unit);
    let unit = Unit::ask(name)?;
    let Some(kept) = kept.filter(|_| unit.loaded) else {
        return Ok(json!({
            "service": "not installed", "running": false,
            "next": "kanz service install has Kanz start by itself.",
        }));
    };
    let server = place.server();
    let own = server.as_ref().filter(|server| unit.has(server));
    let mut next = Vec::new();
    let state = match (&server, unit.active.as_str()) {
        _ if own.is_some() => "running".to_owned(),
        (Some(other), "active") => format!(
            "waiting for the budget, which another Kanz has: process {}",
            other.pid
        ),
        (None, "active") => "starting, or waiting for a command that has the budget".to_owned(),
        (_, active) => {
            next.push(format!(
                "journalctl --user -u {} says what happened. systemctl --user start {} starts it.",
                kept.unit, kept.unit
            ));
            if active == "activating" {
                "not running. It failed and is tried again every 5 seconds".to_owned()
            } else {
                "not running".to_owned()
            }
        }
    };
    let starts = match (unit.enabled, lingers()) {
        (false, _) => {
            next.push("kanz service install has it start by itself again.".to_owned());
            "not by itself"
        }
        (true, Some(true)) => "with the computer, also when nobody signs in",
        (true, said) => {
            next.push(
                "To have it run also when nobody is signed in: loginctl enable-linger".to_owned(),
            );
            if said.is_some() {
                "when you sign in, and stops when you sign out"
            } else {
                "when you sign in. Whether also without that is not known here"
            }
        }
    };
    let mut answer = json!({
        "service": kept.unit, "running": own.is_some(), "state": state, "starts": starts,
        "budget": place.folder(), "file": kept.file,
    });
    if let Some(server) = own {
        answer["version"] = json!(server.version);
        answer["address"] = json!(server.url);
        answer["network"] = json!(server.network);
    }
    if !kept.program.as_os_str().is_empty() {
        let version = program::version_of(&kept.program);
        answer["program"] = json!(kept.program);
        match (&version, own) {
            (None, _) => next.push(format!(
                "{} cannot be run any more. Install Kanz again, then run kanz service install.",
                kept.program.display()
            )),
            (Some(version), Some(server)) if *version != server.version => {
                answer["installed_version"] = json!(version);
                next.push(
                    "The version that is installed starts within a few minutes, once nobody uses \
                     Kanz."
                        .to_owned(),
                );
            }
            _ => {}
        }
    }
    if !next.is_empty() {
        answer["next"] = json!(next.join(" "));
    }
    Ok(answer)
}

/// Waits until the service has the budget and answers. A server that something else runs makes way.
fn answers(place: &Place, name: &str) -> Result<(), Problem> {
    let begun = Instant::now();
    while begun.elapsed() < ANSWERS {
        match place.server() {
            Some(server) if Unit::ask(name)?.has(&server) => match age(&server.version) {
                Ordering::Less => {
                    bring(place)?;
                }
                Ordering::Equal => return Ok(()),
                Ordering::Greater => return Err(newer(&server)),
            },
            Some(other) if age(&other.version) == Ordering::Greater => return Err(newer(&other)),
            Some(other) => end(place, &other)?,
            None => {
                bring(place)?;
            }
        }
        std::thread::sleep(LOOK);
    }
    Err(Problem::new(
        Code::Internal,
        "The service is installed, and it does not answer.",
    )
    .next(format!("journalctl --user -u {name} says why.")))
}

fn install(place: &Place) -> Result<Value, Problem> {
    let file = usual_file()?;
    systemctl(&["show".as_ref(), "-p".as_ref(), "Version".as_ref()])?;
    if !place.has_a_budget() {
        // An empty one would be in the way of a backup that is brought here.
        return Err(Problem::new(
            Code::NotSetUp,
            format!("There is no budget in {} yet.", place.folder().display()),
        )
        .next(
            "To bring the budget of another computer: kanz backups restore <file>. For a new one: \
             kanz init. Then try again.",
        ));
    }
    settings::read(place)?;
    if let Some(server) = place.server()
        && age(&server.version) == Ordering::Greater
    {
        return Err(newer(&server));
    }
    let held = alone(place)?;
    let there = installed(place)?;
    if there.is_none() && (file.exists() || Unit::ask(&name_of(&file))?.loaded) {
        return Err(Problem::refused(format!(
            "There is a service {} already, and it is not for the budget in {}.",
            name_of(&file),
            place.folder().display()
        ))
        .next(format!(
            "Look at {}. kanz --data-dir <its folder> service remove takes it away.",
            file.display()
        )));
    }
    // One that a newer Kanz installed keeps its program.
    let newer = there
        .as_ref()
        .map(|kept| kept.program.clone())
        .filter(|one| {
            program::version_of(one).is_some_and(|version| age(&version) == Ordering::Greater)
        });
    let kept = Kept {
        unit: there
            .as_ref()
            .map_or_else(|| name_of(&file), |kept| kept.unit.clone()),
        file: there.as_ref().map_or(file, |kept| kept.file.clone()),
        program: newer.map_or_else(|| that_stays(place), Ok)?,
    };
    let is_new = write(place, &kept)?;
    let before = Unit::ask(&kept.unit)?;
    if !before.enabled || !before.loaded {
        // By its path: systemd may have another folder of configuration than this terminal.
        systemctl(&["enable".as_ref(), kept.file.as_ref()])?;
    }
    if is_new && before.process != 0 {
        systemctl(&["restart".as_ref(), kept.unit.as_ref()])?;
    }
    drop(held);
    answers(place, &kept.unit)?;
    let mut answer = status(place)?;
    let is_same = !is_new && before.enabled && before.process != 0;
    answer["did"] = json!(match (is_same, there.is_some()) {
        (true, _) => "The service was installed already. Nothing changed.",
        (false, true) => "The service was there, and is as it should be now",
        (false, false) => "Installed the service, and started it",
    });
    Ok(answer)
}

fn remove(place: &Place) -> Result<Value, Problem> {
    let nothing = json!({"did": "There is no service for this budget. Nothing changed."});
    if !place.folder().is_dir() {
        return Ok(nothing);
    }
    // Whoever loses the server waits here, and finds no service after it.
    let _alone = alone(place)?;
    let Some(kept) = installed(place)? else {
        return Ok(nothing);
    };
    if Unit::ask(&kept.unit)?.loaded {
        systemctl(&["disable".as_ref(), "--now".as_ref(), kept.unit.as_ref()])?;
    }
    let gone = |path: &Path| match std::fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(failed(
            format!("{} cannot be removed", path.display()),
            error,
        )),
        _ => Ok(()),
    };
    gone(&kept.file)?;
    systemctl(&["daemon-reload".as_ref()])?;
    // It is refused when the unit did not fail, which is as good.
    let _ = systemctl(&["reset-failed".as_ref(), kept.unit.as_ref()]);
    gone(&copy_in(place))?;
    let _ = std::fs::remove_dir(place.folder().join("bin"));
    // Last: until here the command can be run again.
    gone(&kept_in(place))?;
    Ok(json!({
        "did": "Removed the service",
        "next": format!(
            "The budget and kanz.toml are still in {}.",
            place.folder().display()
        ),
    }))
}

pub(crate) fn run(place: &Place, given: &ArgMatches) -> Result<Option<Value>, Stop> {
    Ok(Some(match given.subcommand_name() {
        Some("install") => install(place)?,
        Some("status") => status(place)?,
        Some("remove") => remove(place)?,
        Some("bring") => json!({"service": bring(place)?}),
        _ => return Ok(None),
    }))
}
