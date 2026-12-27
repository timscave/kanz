//! The binary that a server is started from. An update may have put another file in the place of this
//! program since it started, as under an assistant that stays open for days.

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kanz_ops::{Code, Problem};
use rustix::process::{Pid, PidfdFlags, Signal, getegid, geteuid, kill_process_group, pidfd_open};

use crate::reach::{age, ended};
use crate::stop::failed;

/// How long an update may take to put the new file in place.
const UPDATING: Duration = Duration::from_secs(2);
/// How often it is looked for.
const LOOK: Duration = Duration::from_millis(100);
/// How long a file may take to say its version.
const ANSWER: Duration = Duration::from_secs(3);
/// This program, also when its file is no longer at its path.
const OWN: &str = "/proc/self/exe";

const UPDATE_FIRST: &str = "If Kanz is being updated, wait for that and try again.";
const START_AGAIN: &str = "start again what was open, such as the assistant.";

/// Why there is nothing to start a server from.
#[derive(Debug)]
enum Not {
    /// It may be otherwise once an update that runs has ended.
    Yet(Problem),
    /// It stays like that.
    Usable(Problem),
}

/// The binary to start a server from: this program, or the file that took its place when that is of
/// this version. A server of another version would be of no use here, so there is none for it.
pub(crate) fn find() -> Result<PathBuf, Problem> {
    let begun = Instant::now();
    loop {
        let said = std::env::current_exe().map_err(|error| failed("kanz is not found", error))?;
        match installed(&said, file_at(Path::new(OWN))) {
            Ok(path) => return Ok(path),
            Err(Not::Yet(_)) if begun.elapsed() < UPDATING => std::thread::sleep(LOOK),
            Err(Not::Yet(problem) | Not::Usable(problem)) => return Err(problem),
        }
    }
}

/// Which file it is, whatever its name: the device and the number on it.
fn file_at(path: &Path) -> Option<(u64, u64)> {
    let file = std::fs::metadata(path).ok()?;
    Some((file.dev(), file.ino()))
}

/// What to start, for a program whose path the system gives as `said` and whose file is `own`.
fn installed(said: &Path, own: Option<(u64, u64)>) -> Result<PathBuf, Not> {
    if own.is_some() && file_at(said) == own {
        return Ok(said.to_owned());
    }
    let path = in_its_place(said)?;
    let Some(version) = version_of(&path) else {
        return Err(Not::Yet(says_nothing(&path)));
    };
    if version != env!("CARGO_PKG_VERSION") {
        return Err(Not::Usable(updated(&version)));
    }
    Ok(path)
}

/// Whether an update put a newer Kanz in the place of this program since it started.
pub(crate) fn is_updated() -> bool {
    let Ok(said) = std::env::current_exe() else {
        return false;
    };
    let own = file_at(Path::new(OWN));
    if own.is_none() || file_at(&said) == own {
        return false;
    }
    let version = in_its_place(&said).ok().and_then(|path| version_of(&path));
    version.is_some_and(|version| age(&version) == Ordering::Greater)
}

/// The part of the path of a program that others can change. No server takes an update from there.
pub(crate) fn who_else(program: &Path) -> Option<PathBuf> {
    let path = program.canonicalize().ok()?;
    open_to_others(&path, geteuid().as_raw()).map(Path::to_owned)
}

/// Whether a process was started from that path, whatever is there now.
pub(crate) fn is_at(process: u32, path: &Path) -> bool {
    std::fs::read_link(format!("/proc/{process}/exe"))
        .is_ok_and(|said| before_it_went(&said) == path)
}

/// Linux adds a word to the path of a file that was removed.
fn before_it_went(said: &Path) -> &Path {
    let removed = said.as_os_str().as_bytes().strip_suffix(b" (deleted)");
    removed.map_or(said, |path| Path::new(OsStr::from_bytes(path)))
}

/// The file that is now where the program `said` was, when nobody else can change it.
fn in_its_place(said: &Path) -> Result<PathBuf, Not> {
    // A mount that went away is left out of the path instead.
    let path = before_it_went(said);
    // Without links, so that what is looked at is what is run.
    let Ok(path) = path.canonicalize() else {
        return Err(Not::Yet(if path == said {
            taken_away()
        } else {
            gone(path)
        }));
    };
    if let Some(part) = open_to_others(&path, geteuid().as_raw()) {
        return Err(Not::Usable(unsafe_at(&path, part)));
    }
    Ok(path)
}

/// The part of a path that somebody other than root and the user `me` could change, and so what is
/// run there: the file itself or one of its folders.
fn open_to_others(path: &Path, me: u32) -> Option<&Path> {
    path.ancestors().find(|part| {
        let Ok(part) = std::fs::symlink_metadata(part) else {
            return true;
        };
        let mode = part.mode();
        // Many systems give each user a group of the same number, with nobody else in it, and let
        // that group write.
        let private = part.gid() == 0 || (part.gid() == me && getegid().as_raw() == me);
        let writable = mode & 0o002 != 0 || (mode & 0o020 != 0 && !private);
        // In a folder like /tmp each may only replace what is their own.
        let sticky = part.is_dir() && mode & 0o1000 != 0;
        !(part.uid() == 0 || part.uid() == me) || (writable && !sticky)
    })
}

/// What the binary at `path` says of its version. It opens no budget for that.
pub(crate) fn version_of(path: &Path) -> Option<String> {
    let mut asked = Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()?;
    let pid = Pid::from_child(&asked);
    let in_time = pidfd_open(pid, PidfdFlags::empty()).and_then(|asked| ended(&asked, ANSWER));
    // With all it started. It was not waited for yet, so its number is still its own.
    let _ = kill_process_group(pid, Signal::KILL);
    let status = asked.wait().ok()?;
    if in_time != Ok(true) || !status.success() {
        return None;
    }
    let mut said = String::new();
    asked.stdout?.take(100).read_to_string(&mut said).ok()?;
    Some(said.trim().strip_prefix("kanz ")?.to_owned())
}

fn updated(version: &str) -> Problem {
    let own = env!("CARGO_PKG_VERSION");
    Problem::new(
        Code::Refused,
        format!("Kanz {version} was installed while this was open, and this is still {own}."),
    )
    .next("Start again what was open during the update, such as the assistant.")
}

fn says_nothing(path: &Path) -> Problem {
    Problem::new(
        Code::Refused,
        format!(
            "Kanz was replaced while this was open, and {} does not say its version.",
            path.display()
        ),
    )
    .next(format!(
        "{UPDATE_FIRST} Otherwise install Kanz again, then {START_AGAIN}"
    ))
}

fn gone(path: &Path) -> Problem {
    Problem::new(
        Code::Refused,
        format!(
            "Kanz was removed or moved while this was open: {} is no longer there.",
            path.display()
        ),
    )
    .next(format!(
        "{UPDATE_FIRST} Otherwise install Kanz again, then {START_AGAIN}"
    ))
}

/// The path is left out: it is one that the person never saw.
fn taken_away() -> Problem {
    Problem::new(
        Code::Refused,
        "The files that this Kanz was started from are no longer there, as when an AppImage is closed.",
    )
    .next(
        "Open the AppImage again, and give the assistant the path of a kanz that stays in place.",
    )
}

fn unsafe_at(path: &Path, part: &Path) -> Problem {
    Problem::new(
        Code::Refused,
        format!(
            "Kanz was replaced while this was open, and {} is not started: others can change {}.",
            path.display(),
            part.display()
        ),
    )
    .next(format!(
        "Install Kanz where only you or root can write, then {START_AGAIN}"
    ))
}

#[cfg(test)]
mod tests {
    use std::fs::{Permissions, set_permissions};
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// A file that is not this program.
    const OTHER: Option<(u64, u64)> = Some((0, 0));

    fn problem(found: Result<PathBuf, Not>) -> Problem {
        match found.unwrap_err() {
            Not::Yet(problem) | Not::Usable(problem) => problem,
        }
    }

    #[test]
    fn a_program_is_known_by_its_file_and_not_by_its_name() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("kanz (deleted)");
        std::fs::write(&path, "").unwrap();
        assert_eq!(installed(&path, file_at(&path)).unwrap(), path);
        // The same name for one that was removed.
        std::fs::remove_file(&path).unwrap();
        let refused = problem(installed(&path, OTHER));
        assert!(refused.message.contains("was removed or moved"));
        assert!(!refused.message.contains("(deleted)"));
    }

    #[test]
    fn a_mount_that_went_away_has_its_own_sentence() {
        let refused = problem(installed(Path::new("/not here/bin/kanz"), OTHER));
        assert!(refused.message.contains("as when an AppImage is closed"));
        assert!(!refused.message.contains("/not here"));
        let next = refused.next.unwrap();
        assert!(next.starts_with("Open the AppImage again"), "{next}");
    }

    #[test]
    fn only_root_and_the_user_may_be_able_to_change_what_is_run() {
        let me = geteuid().as_raw();
        let top = tempfile::tempdir().unwrap();
        let top = top.path().canonicalize().unwrap();
        let folder = top.join("bin");
        let file = folder.join("kanz");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(&file, "").unwrap();
        let found = |at: &Path, mode: u32| {
            let before = std::fs::metadata(at).unwrap().permissions();
            set_permissions(at, Permissions::from_mode(mode)).unwrap();
            let found = open_to_others(&file, me).map(Path::to_owned);
            set_permissions(at, before).unwrap();
            found
        };
        assert_eq!(found(&file, 0o755), None);
        assert_eq!(found(&file, 0o757), Some(file.clone()));
        assert_eq!(found(&file, 0o1757), Some(file.clone()));
        assert_eq!(found(&folder, 0o757), Some(folder.clone()));
        assert_eq!(found(&top, 0o777), Some(top.clone()));
        assert_eq!(found(&top, 0o1777), None);
        // Another user's, seen from here. Root's own is fine for everyone.
        if me != 0 {
            assert_eq!(open_to_others(&file, me + 1), Some(file.as_path()));
        }
    }
}
