//! Shows a folder on the screen of this computer.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// How long `xdg-open` is waited for. It may stay as long as the window does, so one that still runs
/// has opened it.
const PATIENCE: Duration = Duration::from_secs(1);
const LOOK: Duration = Duration::from_millis(10);

/// What tells a program where the screen is, and how the file manager is found.
const SCREEN: [&str; 2] = ["DISPLAY", "WAYLAND_DISPLAY"];
const DESKTOP: [&str; 8] = [
    "XAUTHORITY",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_TYPE",
    "DESKTOP_SESSION",
    "KDE_FULL_SESSION",
    "KDE_SESSION_VERSION",
    "XDG_DATA_DIRS",
];

type Variables = Vec<(String, String)>;

fn has_a_screen(variables: &Variables) -> bool {
    let is_one = |(name, value): &(String, String)| SCREEN.contains(&&**name) && !value.is_empty();
    variables.iter().any(is_one)
}

/// The variables among what `systemctl show-environment` says that are about the desktop. A value with
/// a character that a shell would not take as it is comes as `$'…'`, and none of these has one.
fn about_the_desktop(said: &str) -> Variables {
    let all = said.lines().filter_map(|line| line.split_once('='));
    all.filter(|(name, value)| {
        (SCREEN.contains(name) || DESKTOP.contains(name)) && !value.starts_with("$'")
    })
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .collect()
}

/// The desktop as the person's own systemd knows it. A desktop tells it at the sign-in.
fn of_now() -> Option<Variables> {
    let said = Command::new("systemctl")
        .args(["--user", "show-environment"])
        // An AppImage sets this for its own libraries.
        .env_remove("LD_LIBRARY_PATH")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let found = about_the_desktop(&String::from_utf8_lossy(&said.stdout));
    has_a_screen(&found).then_some(found)
}

/// Whether systemd started this very process. It may be older than the sign-in then.
fn is_a_service() -> bool {
    let started = std::env::var("SYSTEMD_EXEC_PID");
    started.is_ok_and(|pid| pid == std::process::id().to_string())
}

fn start(folder: &Path) -> Option<Child> {
    let own = SCREEN.map(|name| (name.to_owned(), std::env::var(name).unwrap_or_default()));
    let has_own = has_a_screen(&own.to_vec());
    let now = (is_a_service() || !has_own).then(of_now).flatten();
    let mut open = match &now {
        // Apart from the service, which would take the file manager with it when it stops.
        Some(now) => {
            let mut run = Command::new("systemd-run");
            run.args(["--user", "--scope", "--quiet", "--collect", "xdg-open"]);
            for name in SCREEN {
                run.env_remove(name);
            }
            run.envs(now.iter().map(|(name, value)| (name, value)));
            run.env_remove("LD_LIBRARY_PATH");
            run
        }
        None if has_own => Command::new("xdg-open"),
        // Without a screen it would look for a browser that needs none.
        None => return None,
    };
    open.arg(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// Opens a folder in the file manager, and says whether it did.
pub(crate) fn open(folder: &Path) -> bool {
    let Some(mut opening) = start(folder) else {
        return false;
    };
    let begun = Instant::now();
    while begun.elapsed() < PATIENCE {
        match opening.try_wait() {
            Ok(Some(ended)) => return ended.success(),
            Ok(None) => std::thread::sleep(LOOK),
            Err(_) => return false,
        }
    }
    // Waited for all the same, so that it does not stay as a dead process.
    std::thread::spawn(move || opening.wait());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_is_read_from_what_systemd_says() {
        let of = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        let said = "HOME=/home/you\nWAYLAND_DISPLAY=wayland-1\nXDG_DATA_DIRS=/a:/b=c\n\
                    XAUTHORITY=$'/a b'\nPATH=/bin\nDISPLAY=\n";
        let found = about_the_desktop(said);
        assert_eq!(
            found,
            [
                of("WAYLAND_DISPLAY", "wayland-1"),
                of("XDG_DATA_DIRS", "/a:/b=c"),
                of("DISPLAY", ""),
            ]
        );
        assert!(has_a_screen(&found));
        assert!(!has_a_screen(&about_the_desktop("DISPLAY=\nHOME=/a\n")));
    }
}
