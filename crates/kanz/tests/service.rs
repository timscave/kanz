//! `kanz service`, with a stand-in for systemd: `files/systemctl`. The same tests run with the systemd
//! of this user when `KANZ_REAL_SYSTEMD=1` is set. Each has a unit with a name of its own then, and
//! takes it away at the end.

mod common;

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use common::feed::Feed;
use common::{Kanz, Said, Serving, ask_to_stop, copy_served, ended, port, wait};
use serde_json::{Value, json};

const OWN: &str = env!("CARGO_PKG_VERSION");
const FILES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/files");

fn is_real() -> bool {
    std::env::var_os("KANZ_REAL_SYSTEMD").is_some()
}

/// A version as long as this one, so that it fits in its place in the binary.
fn older() -> String {
    format!("0.0.{}", "9".repeat(OWN.len() - 4))
}

fn newer() -> String {
    format!("{}.9.9", "9".repeat(OWN.len() - 4))
}

fn done(command: &mut Command) {
    assert!(command.status().unwrap().success(), "{command:?}");
}

/// This binary with another version in it. It is made once, by other programs: a file that this
/// process has open for writing could not be run by the tests beside this one.
fn binary_of(version: &str) -> PathBuf {
    static MADE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let mut made = MADE.lock().unwrap();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let binary = folder.join(format!("kanz-{version}"));
    if made.insert(version.to_owned()) {
        let making = folder.join(format!("kanz-{version}-{}", std::process::id()));
        // Without what a debugger needs it is much smaller, and works the same.
        done(
            Command::new("strip")
                .arg("-o")
                .arg(&making)
                .arg(env!("CARGO_BIN_EXE_kanz")),
        );
        let change = format!("s/{}/{version}/g", OWN.replace('.', "\\."));
        done(
            Command::new("sed")
                .env("LC_ALL", "C")
                .args(["-i", &change])
                .arg(&making),
        );
        std::fs::rename(making, &binary).unwrap();
    }
    binary
}

/// A data directory with the sample budget, made once.
fn sample() -> PathBuf {
    static MADE: Mutex<bool> = Mutex::new(false);
    let mut made = MADE.lock().unwrap();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sample of the service");
    if !*made {
        let _ = std::fs::remove_dir_all(&folder);
        let mut seed = Command::new(env!("CARGO_BIN_EXE_kanz"));
        done(
            seed.arg("seed")
                .env("KANZ_DATA_DIR", &folder)
                .stdout(Stdio::null()),
        );
        *made = true;
    }
    folder
}

/// Puts a program in the place of another at once, as a package does.
fn put(program: &Path, binary: &Path) {
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    let new = program.with_extension("new");
    done(Command::new("cp").arg(binary).arg(&new));
    std::fs::rename(new, program).unwrap();
}

/// A computer with the sample budget and a systemd.
struct Computer {
    kanz: Kanz,
    data: PathBuf,
    unit: String,
    /// The `kanz` that is run, and that a package replaces.
    program: PathBuf,
}

impl Computer {
    fn new() -> Self {
        Self::at("data", "opt/kanz")
    }

    /// With the data and the program at these places.
    fn at(data: &str, program: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let kanz = Kanz::empty();
        let top = kanz.data().parent().unwrap().to_owned();
        let computer = Self {
            data: top.join(data),
            unit: format!("kanz-test-113-{}-{next}.service", std::process::id()),
            program: top.join(program),
            kanz,
        };
        std::fs::create_dir(computer.fake()).unwrap();
        put(&computer.program, &binary_of(OWN));
        std::fs::create_dir_all(computer.data.parent().unwrap()).unwrap();
        done(
            Command::new("cp")
                .arg("-r")
                .arg(sample())
                .arg(&computer.data),
        );
        computer
    }

    fn top(&self) -> &Path {
        self.program
            .ancestors()
            .find(|one| one.join("systemd").is_dir())
            .unwrap()
    }

    fn fake(&self) -> PathBuf {
        self.kanz.data().with_file_name("systemd")
    }

    fn unit_file(&self) -> PathBuf {
        self.top().join("my config/systemd/user").join(&self.unit)
    }

    fn surroundings<'a>(&self, command: &'a mut Command) -> &'a mut Command {
        let path = std::env::var("PATH").unwrap();
        if !is_real() {
            command
                .env("PATH", format!("{FILES}:{path}"))
                .env("KANZ_FAKE_SYSTEMD", self.fake());
        }
        command
            .env("KANZ_SERVICE_NAME", &self.unit)
            // Another folder of configuration than systemd's own.
            .env("XDG_CONFIG_HOME", self.top().join("my config"))
    }

    fn command_of(&self, program: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(program);
        self.surroundings(&mut command)
            .args(args)
            .env("KANZ_DATA_DIR", &self.data)
            .env("TZ", "UTC")
            .current_dir(self.top())
            .stdin(Stdio::null());
        command
    }

    fn run_of(&self, program: &Path, args: &[&str]) -> Said {
        self.command_of(program, args).output().unwrap().into()
    }

    fn run(&self, args: &[&str]) -> Said {
        self.run_of(&self.program, args)
    }

    fn ask(&self, args: &[&str]) -> Value {
        self.run(&[args, &["--json"]].concat()).json()
    }

    fn systemctl(&self, args: &[&str]) -> Said {
        let mut command = Command::new(if is_real() {
            "systemctl".to_owned()
        } else {
            format!("{FILES}/systemctl")
        });
        self.surroundings(&mut command).arg("--user").args(args);
        command.output().unwrap().into()
    }

    fn address(&self) -> Option<Value> {
        let text = std::fs::read_to_string(self.data.join("server.json")).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// The number of the process of the service, 0 when there is none.
    fn process(&self) -> u64 {
        let said = self.systemctl(&["show", &self.unit, "-p", "MainPID"]).out;
        let line = said.lines().find_map(|line| line.strip_prefix("MainPID="));
        line.and_then(|pid| pid.parse().ok()).unwrap_or(0)
    }

    /// Waits until the service has the budget, and gives its address.
    fn served(&self) -> Value {
        let mut found = Value::Null;
        wait(|| {
            found = self.address().unwrap_or_default();
            found["pid"]
                .as_u64()
                .is_some_and(|pid| pid == self.process())
        });
        found
    }

    /// How many processes have the budget or wait for it: those with its lock open.
    fn servers(&self) -> usize {
        let lock = self.data.join("kanz.lock").canonicalize().unwrap();
        let all = std::fs::read_dir("/proc").unwrap().flatten();
        all.filter(|one| {
            let files = std::fs::read_dir(one.path().join("fd"));
            files.is_ok_and(|files| {
                let mut files = files.flatten();
                files.any(|file| std::fs::read_link(file.path()).is_ok_and(|to| to == lock))
            })
        })
        .count()
    }

    /// A command while systemd does not do one thing: `then` is run in the place of `what`. In it $PPID is
    /// the command.
    fn run_without(&self, what: &str, then: &str, program: &Path, args: &[&str]) -> Said {
        let folder = self.top().join("in the way");
        std::fs::create_dir_all(&folder).unwrap();
        let script = format!(
            "#!/bin/sh\n[ \"$2\" != {what} ] || {{ {then}; exit 1; }}\nPATH=${{PATH#*:}}\nexec systemctl \"$@\"\n"
        );
        let file = folder.join("systemctl");
        // Written by another program, as in `binary_of`.
        let mut write = Command::new("sh");
        write.args(["-c", "printf %s \"$1\" >\"$2\" && chmod +x \"$2\"", "sh"]);
        done(write.arg(&script).arg(&file));
        let mut command = self.command_of(program, args);
        let path = command
            .get_envs()
            .find_map(|(name, value)| (name == "PATH").then_some(value?))
            .map_or_else(
                || std::env::var("PATH").unwrap(),
                |path| path.to_str().unwrap().to_owned(),
            );
        command.env("PATH", format!("{}:{path}", folder.display()));
        command.output().unwrap().into()
    }

    /// This version at another place than the one the service has.
    fn another(&self) -> PathBuf {
        let program = self.top().join("another/kanz");
        put(&program, &binary_of(OWN));
        program
    }

    /// Whether systemd still has the links that start the service.
    fn has_links(&self) -> bool {
        if !is_real() {
            let units = self.unit_file().with_file_name("default.target.wants");
            return units.join(&self.unit).symlink_metadata().is_ok();
        }
        let said = self.systemctl(&["show", "-p", "UnitPath"]).out;
        let folders = said.trim().trim_start_matches("UnitPath=").split(' ');
        folders.map(Path::new).any(|folder| {
            [folder.to_owned(), folder.join("default.target.wants")]
                .iter()
                .any(|folder| folder.join(&self.unit).symlink_metadata().is_ok())
        })
    }

    fn mcp(&self) -> Child {
        let mut assistant = self
            .command_of(&self.program, &["mcp"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "test", "version": "1"}}});
        let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        let asks = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {"name": "get_overview", "arguments": {}}});
        let to = assistant.stdin.as_mut().unwrap();
        std::io::Write::write_all(to, format!("{hello}\n{ready}\n{asks}\n").as_bytes()).unwrap();
        assistant
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        // Whatever failed, nothing of a test stays.
        self.systemctl(&["stop", &self.unit]);
        self.systemctl(&["disable", &self.unit]);
        let _ = std::fs::remove_file(self.unit_file());
        self.systemctl(&["daemon-reload"]);
        if let Some(address) = self.address() {
            let _ = Command::new("kill")
                .arg(address["pid"].to_string())
                .status();
        }
    }
}

#[test]
fn it_is_installed_answers_comes_back_and_is_removed() {
    let computer = Computer::new();
    let before = computer.ask(&["service", "status"]);
    assert_eq!(before["service"], "not installed");
    assert_eq!(before["running"], false);

    let said = computer.ask(&["service", "install"]);
    assert_eq!(said["did"], "Installed the service, and started it");
    assert_eq!(
        (&said["running"], &said["version"]),
        (&json!(true), &json!(OWN))
    );
    assert_eq!(said["file"], json!(computer.unit_file()));
    let address = computer.served();
    assert_eq!(said["address"], address["url"]);
    computer.ask(&["get-overview"]);
    assert_eq!(computer.address().unwrap(), address, "a command uses it");

    // Killed, as by a crash.
    let killed = Command::new("kill")
        .args(["-9", &address["pid"].to_string()])
        .status();
    assert!(killed.unwrap().success());
    wait(|| {
        computer
            .address()
            .is_some_and(|now| now["pid"] != address["pid"])
    });
    computer.served();

    let settings = std::fs::read(computer.data.join("kanz.toml")).unwrap();
    let versions = computer.ask(&["log"]);
    assert_eq!(
        computer.ask(&["service", "remove"])["did"],
        "Removed the service"
    );
    assert!(computer.address().is_none() && computer.process() == 0);
    assert!(!computer.unit_file().exists() && !computer.data.join("service.json").exists());
    assert_eq!(
        std::fs::read(computer.data.join("kanz.toml")).unwrap(),
        settings
    );
    assert_eq!(computer.ask(&["log"]), versions);
    let again = computer.ask(&["service", "remove"]);
    assert!(again["did"].as_str().unwrap().contains("Nothing changed"));
    assert_eq!(
        computer.ask(&["service", "status"])["service"],
        "not installed"
    );
}

#[test]
fn installing_it_twice_changes_nothing() {
    let computer = Computer::new();
    computer.ask(&["service", "install"]);
    let address = computer.served();
    let read = |path: PathBuf| std::fs::read(path).unwrap();
    let files = || {
        [
            read(computer.unit_file()),
            read(computer.data.join("service.json")),
        ]
    };
    let before = files();
    let said = computer.ask(&["service", "install"]);
    assert_eq!(
        said["did"],
        "The service was installed already. Nothing changed."
    );
    assert_eq!(files(), before);
    assert_eq!(
        computer.address().unwrap(),
        address,
        "it was not started again"
    );
    if !is_real() {
        let calls = std::fs::read_to_string(computer.fake().join("calls")).unwrap();
        let of = |what: &str| calls.lines().filter(|line| line.starts_with(what)).count();
        assert_eq!(
            (of("daemon-reload"), of("enable"), of("restart")),
            (1, 1, 0),
            "{calls}"
        );
        let place = |what: &str| {
            calls
                .lines()
                .position(|line| line.starts_with(what))
                .unwrap()
        };
        assert!(place("daemon-reload") < place("enable") && place("enable") < place("start"));
    }
}

/// What `status` says when the service is stopped, when it does not start by itself, and when
/// something else has the budget.
#[test]
fn the_status_is_true() {
    let computer = Computer::new();
    computer.ask(&["service", "install"]);
    computer.served();
    let status = || computer.ask(&["service", "status"]);
    if !is_real() {
        assert!(
            status()["starts"]
                .as_str()
                .unwrap()
                .starts_with("when you sign in, and stops")
        );
        assert!(
            status()["next"]
                .as_str()
                .unwrap()
                .contains("loginctl enable-linger")
        );
        std::fs::write(computer.fake().join("lingers"), "").unwrap();
        assert!(
            status()["starts"]
                .as_str()
                .unwrap()
                .starts_with("with the computer")
        );
        assert!(status()["next"].is_null());
        std::fs::remove_file(computer.fake().join("enabled")).unwrap();
        assert_eq!(status()["starts"], "not by itself");
    }
    assert_eq!(computer.systemctl(&["stop", &computer.unit]).code, 0);
    let stopped = status();
    assert_eq!(
        (&stopped["running"], &stopped["state"]),
        (&json!(false), &json!("not running"))
    );
    assert!(stopped["version"].is_null() && stopped["address"].is_null());
    assert!(
        stopped["next"]
            .as_str()
            .unwrap()
            .contains("systemctl --user start")
    );

    let other = computer
        .command_of(&computer.program, &["serve"])
        .stdout(Stdio::null())
        .spawn();
    let mut other = Serving(other.unwrap());
    wait(|| computer.address().is_some());
    assert_eq!(
        status()["running"],
        false,
        "another server is not the service"
    );
    assert_eq!(computer.systemctl(&["start", &computer.unit]).code, 0);
    assert!(
        status()["state"]
            .as_str()
            .unwrap()
            .starts_with("waiting for the budget")
    );
    // It comes once the budget is free.
    ask_to_stop(&other.0.id().to_string());
    assert!(ended(&mut other.0).success());
    computer.served();
    assert_eq!(status()["running"], true);
}

/// The unit, letter by letter, and with names that have a meaning for systemd.
#[test]
fn names_with_a_meaning_for_systemd_are_only_names() {
    for (data, program) in [
        ("my budget 100%h $HOME é/da ta", "a b %u $x/kanz"),
        ("it's \"mine\" \\ `x`/data", "it's \"here\" \\/kanz"),
    ] {
        let computer = Computer::at(data, program);
        let said = computer.run(&["service", "install", "--json"]).json();
        assert_eq!(said["budget"], json!(computer.data), "{data}");
        assert_eq!(said["program"], json!(computer.program));
        let address = computer.served();
        assert_eq!(address["version"], OWN, "{data}");
        computer.ask(&["service", "remove"]);
    }
    let computer = Computer::at("line\nbreak", "opt/kanz");
    let refused = computer.run(&["service", "install"]);
    assert_eq!(refused.code, 1, "{refused:?}");
    assert!(refused.err.contains("systemd does not take"), "{refused:?}");
    assert!(!computer.unit_file().exists());
}

#[test]
fn the_unit_is_as_written_here() {
    let computer = Computer::new();
    computer.ask(&["service", "install"]);
    let text = std::fs::read_to_string(computer.unit_file()).unwrap();
    let line = format!(
        "ExecStart=:\"{}\" serve --as-service --data-dir \"{}\"",
        computer.program.display(),
        computer.data.display()
    );
    for expected in [
        &*line,
        "Restart=on-failure",
        "StartLimitIntervalSec=0",
        "WantedBy=default.target",
    ] {
        assert!(
            text.lines().any(|line| line == expected),
            "{expected}: {text}"
        );
    }
}

/// The package puts a newer program at the same place, and whoever comes first has it run.
#[test]
fn an_update_of_the_package_is_one_restart_of_the_service() {
    let computer = Computer::new();
    put(&computer.program, &binary_of(&older()));
    computer.ask(&["service", "install"]);
    let old = computer.served();
    assert_eq!(old["version"], older());

    put(&computer.program, &binary_of(OWN));
    let status = computer.ask(&["service", "status"]);
    assert_eq!(
        (&status["version"], &status["installed_version"]),
        (&json!(older()), &json!(OWN))
    );
    let next = status["next"].as_str().unwrap();
    assert!(next.contains("starts within a few minutes"), "{next}");
    // All in the same moment: commands, assistants, and the app, which asks with `bring`.
    let mut all = Vec::new();
    let mut assistants = Vec::new();
    for _ in 0..3 {
        for args in [&["get-overview"][..], &["service", "bring"]] {
            let mut command = computer.command_of(&computer.program, args);
            all.push(command.stdout(Stdio::null()).spawn().unwrap());
        }
        assistants.push(computer.mcp());
    }
    for one in &mut all {
        assert!(ended(one).success());
    }
    let new = computer.served();
    assert_eq!(new["version"], OWN);
    for mut one in assistants {
        drop(one.stdin.take());
        ended(&mut one);
    }
    assert_eq!(
        computer.address().unwrap(),
        new,
        "it was started again once"
    );
    assert_eq!(computer.servers(), 1);
    if !is_real() {
        let calls = std::fs::read_to_string(computer.fake().join("calls")).unwrap();
        assert_eq!(
            calls
                .lines()
                .filter(|line| line.starts_with("restart"))
                .count(),
            1
        );
    }
    assert!(
        ended(
            &mut computer
                .command_of(&computer.program, &["check"])
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        )
        .success()
    );
}

/// A newer app at another place, such as an AppImage. Its files go when it is closed.
#[test]
fn a_newer_kanz_at_another_place_takes_the_service_along() {
    let computer = Computer::new();
    put(&computer.program, &binary_of(&older()));
    computer.ask(&["service", "install"]);
    assert_eq!(computer.served()["version"], older());

    let mount = computer.top().join("mount");
    let image = mount.join("resources/bin/kanz");
    put(&image, &binary_of(OWN));
    // What a person put in the folder is theirs.
    let theirs = computer.data.join("bin/kanz");
    put(&theirs, &binary_of(&older()));
    let mut bring = computer.command_of(&image, &["service", "bring", "--json"]);
    let said: Said = bring.env("APPDIR", &mount).output().unwrap().into();
    assert_eq!(said.json(), json!({"service": true}));
    std::fs::remove_dir_all(&mount).unwrap();
    assert_eq!(computer.served()["version"], OWN);
    let status = computer.ask(&["service", "status"]);
    let copy = computer.data.join("bin/kanz-of-the-service");
    assert_eq!(status["program"], json!(copy));
    // After a restart of the computer too, with the app closed.
    computer.systemctl(&["restart", &computer.unit]);
    assert_eq!(computer.served()["version"], OWN);

    // The older one that is still there says so, and takes nothing back.
    let refused = computer.run(&["service", "install"]);
    assert!(refused.err.contains("Update this one"), "{refused:?}");
    // A package of this version then has the service follow it.
    put(&computer.program, &binary_of(OWN));
    computer.ask(&["service", "install"]);
    assert_eq!(
        computer.ask(&["service", "status"])["program"],
        json!(computer.program)
    );
    computer.served();
    computer.ask(&["service", "remove"]);
    assert!(!copy.exists());
    assert!(theirs.exists());
}

#[test]
fn a_newer_service_is_left_alone() {
    let computer = Computer::new();
    put(&computer.program, &binary_of(&newer()));
    computer.ask(&["service", "install"]);
    let address = computer.served();
    let own = Path::new(env!("CARGO_BIN_EXE_kanz"));
    let refused = computer.run_of(own, &["get-overview"]);
    assert!(refused.err.contains("Update this one."), "{refused:?}");
    assert_eq!(computer.address().unwrap(), address);
}

/// Whatever was started before, there is one server, and it is the one of the service.
#[test]
fn a_server_that_runs_makes_way_when_the_service_is_installed() {
    let computer = Computer::new();
    let other = computer
        .command_of(&computer.program, &["serve"])
        .stdout(Stdio::null())
        .spawn();
    let mut other = Serving(other.unwrap());
    wait(|| computer.address().is_some());
    computer.ask(&["service", "install"]);
    assert!(ended(&mut other.0).success(), "it was asked, not forced");
    computer.served();
    assert_eq!(computer.servers(), 1);
}

#[test]
fn whoever_needs_a_server_starts_the_service_that_is_stopped() {
    let computer = Computer::new();
    computer.ask(&["service", "install"]);
    computer.systemctl(&["stop", &computer.unit]);
    assert!(computer.address().is_none());
    let mut all: Vec<_> = (0..4).map(|_| computer.mcp()).collect();
    computer.served();
    for one in &mut all {
        drop(one.stdin.take());
        ended(one);
    }
    computer.served();
    assert_eq!(computer.servers(), 1);

    // It has the budget, so a backup is not restored under it, and the refusal says how.
    let refused = computer.run(&["migrate"]);
    assert_eq!(refused.code, 3);
    let stop = format!("systemctl --user stop {}", computer.unit);
    assert!(refused.err.contains(&stop), "{refused:?}");
}

/// Without systemd, or with a service that does not start, the budget can be used all the same.
#[test]
fn a_service_that_cannot_start_keeps_nobody_from_the_budget() {
    if is_real() {
        return;
    }
    let computer = Computer::new();
    computer.ask(&["service", "install"]);
    computer.systemctl(&["stop", &computer.unit]);
    std::fs::write(computer.fake().join("refuses"), "").unwrap();
    let mut assistant = computer.mcp();
    wait(|| computer.address().is_some());
    assert_eq!(computer.process(), 0);
    drop(assistant.stdin.take());
    ended(&mut assistant);
}

#[test]
fn a_computer_without_systemd_says_what_to_do() {
    let computer = Computer::new();
    let mut install = computer.command_of(&computer.program, &["service", "install"]);
    let said: Said = install.env("PATH", computer.top()).output().unwrap().into();
    assert_eq!(said.code, 1);
    assert!(said.err.contains("has no systemd"), "{said:?}");
    assert!(said.err.contains("kanz serve"), "{said:?}");
    if is_real() {
        return;
    }
    // It is there, and does not run for this user, as under su.
    let mut install = computer.command_of(&computer.program, &["service", "install"]);
    install
        .env("KANZ_FAKE_SYSTEMD", "/not here")
        .env_remove("XDG_RUNTIME_DIR")
        .env_remove("DBUS_SESSION_BUS_ADDRESS");
    let said: Said = install.output().unwrap().into();
    assert!(
        said.err.contains("does not answer for this user"),
        "{said:?}"
    );
    assert!(said.err.contains("ssh"), "{said:?}");
    assert!(!computer.data.join("service.json").exists() && !computer.unit_file().exists());
}

/// As under cron, where nothing says how to reach systemd: the service is not stopped for good.
#[test]
fn a_service_that_cannot_be_asked_for_is_not_stopped() {
    if !is_real() {
        // Only the kernel knows then that the server is the one of the service.
        return;
    }
    let computer = Computer::new();
    put(&computer.program, &binary_of(&older()));
    computer.ask(&["service", "install"]);
    let old = computer.served();
    put(&computer.program, &binary_of(OWN));
    let mut command = computer.command_of(&computer.program, &["get-overview"]);
    command
        .env("XDG_RUNTIME_DIR", "/not here")
        .env_remove("DBUS_SESSION_BUS_ADDRESS");
    let refused: Said = command.output().unwrap().into();
    assert!(
        refused.err.contains("does not answer for this user"),
        "{refused:?}"
    );
    assert_eq!(computer.address().unwrap(), old);
    // It is found by itself when nothing says where it is.
    let mut command = computer.command_of(&computer.program, &["get-overview"]);
    command
        .env_remove("XDG_RUNTIME_DIR")
        .env_remove("DBUS_SESSION_BUS_ADDRESS");
    assert_eq!(Said::from(command.output().unwrap()).code, 0);
    assert_eq!(computer.served()["version"], OWN);
}

#[test]
fn it_is_not_installed_over_another_or_where_there_is_no_budget() {
    let computer = Computer::new();
    let elsewhere = computer.top().join("another");
    let mut install = computer.command_of(&computer.program, &["service", "install"]);
    let said: Said = install
        .env("KANZ_DATA_DIR", &elsewhere)
        .output()
        .unwrap()
        .into();
    assert!(said.err.contains("kanz backups restore"), "{said:?}");
    assert!(!elsewhere.exists(), "nothing is in the way of a backup");

    computer.ask(&["service", "install"]);
    let address = computer.served();
    let in_another = |args: &[&str]| -> Said {
        let mut command = computer.command_of(&computer.program, args);
        command
            .env("KANZ_DATA_DIR", &elsewhere)
            .output()
            .unwrap()
            .into()
    };
    assert_eq!(in_another(&["seed"]).code, 0);
    let said = in_another(&["service", "install"]);
    assert!(said.err.contains("not for the budget in"), "{said:?}");
    assert_eq!(in_another(&["service", "remove"]).code, 0);
    assert_eq!(computer.address().unwrap(), address);

    // A service whose service.json is gone is still known.
    std::fs::remove_file(computer.data.join("service.json")).unwrap();
    let said = computer.ask(&["service", "install"]);
    assert_eq!(
        said["did"],
        "The service was installed already. Nothing changed."
    );
    assert_eq!(computer.address().unwrap(), address);
}

/// The address for the other machines is the one of `kanz.toml`, also after a restart.
#[test]
fn it_opens_the_address_of_the_settings() {
    let computer = Computer::new();
    let port = port();
    let network = format!("[network]\nhost = \"127.0.0.1\"\nport = {port}\nallow_remote = true\n");
    std::fs::write(computer.data.join("kanz.toml"), network).unwrap();
    let url = json!(format!("http://127.0.0.1:{port}"));
    assert_eq!(computer.ask(&["service", "install"])["network"]["url"], url);
    computer.systemctl(&["restart", &computer.unit]);
    assert_eq!(computer.served()["network"]["url"], url);
}

/// As when the disk with the budget is not there yet.
#[test]
fn the_service_makes_no_empty_budget() {
    let computer = Computer::new();
    computer.ask(&["service", "install"]);
    computer.served();
    computer.systemctl(&["stop", &computer.unit]);
    let away = computer.data.with_extension("away");
    std::fs::rename(&computer.data, &away).unwrap();
    computer.systemctl(&["start", &computer.unit]);
    std::thread::sleep(Duration::from_millis(500));
    assert!(!computer.data.exists());
    std::fs::rename(&away, &computer.data).unwrap();
    computer.served();
}

/// Nobody may be at the main server, so its server sees by itself that it was updated.
#[test]
fn the_service_ends_for_an_update_once_nobody_uses_it() {
    let computer = Computer::new();
    put(&computer.program, &binary_of(&older()));
    let args = ["serve", "--as-service", "--look-every", "1"];
    let mut command = computer.command_of(&computer.program, &args);
    let mut serving = Serving(
        command
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    wait(|| computer.address().is_some());
    // The same version, and an older one, are no update.
    for version in [older(), "0.0.1".to_owned() + &"0".repeat(OWN.len() - 5)] {
        put(&computer.program, &binary_of(&version));
        std::thread::sleep(Duration::from_millis(1500));
        assert!(serving.0.try_wait().unwrap().is_none(), "{version}");
    }
    // It is used all the time, so the update waits.
    let ask = || computer.run_of(&binary_of(&older()), &["get-overview"]);
    put(&computer.program, &binary_of(OWN));
    let begun = std::time::Instant::now();
    while begun.elapsed() < Duration::from_secs(4) {
        assert_eq!(ask().code, 0);
        assert!(serving.0.try_wait().unwrap().is_none(), "it is in use");
        std::thread::sleep(Duration::from_millis(100));
    }
    // Nobody uses it any more, and the update was taken back in the meantime.
    put(&computer.program, &binary_of(&older()));
    std::thread::sleep(Duration::from_millis(3500));
    assert!(serving.0.try_wait().unwrap().is_none(), "nothing is newer");
    put(&computer.program, &binary_of(OWN));
    assert_eq!(
        ended(&mut serving.0).code(),
        Some(1),
        "systemd starts it again"
    );
    assert!(computer.address().is_none());
}

/// Another machine that keeps a copy follows the log all day. It connects again by itself, so the main
/// server does not wait for it with an update. The computer has no app and no command open.
#[test]
fn the_service_ends_for_an_update_while_a_copy_follows_the_log() {
    let computer = Computer::new();
    let port = port();
    let network = format!("[network]\nhost = \"127.0.0.1\"\nport = {port}\nallow_remote = true\n");
    std::fs::write(computer.data.join("kanz.toml"), network).unwrap();
    let old = binary_of(&older());
    put(&computer.program, &old);
    let args = ["serve", "--as-service", "--look-every", "1"];
    let mut command = computer.command_of(&computer.program, &args);
    let mut serving = Serving(command.stdout(Stdio::null()).spawn().unwrap());
    // Another program at this port would be asked in its place.
    wait(|| {
        computer
            .address()
            .is_some_and(|address| address["network"]["open"] == true)
    });
    let file = computer.top().join("laptop.kanz");
    let add = ["devices", "add", "Laptop", "--to", file.to_str().unwrap()];
    assert_eq!(computer.run_of(&old, &add).code, 0);
    let laptop: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();

    let mut log = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let token = laptop["token"].as_str().unwrap();
    let asks = format!(
        "GET /v1/copy/log?after=0 HTTP/1.1\r\nhost: kanz\r\nauthorization: Bearer {token}\r\n\r\n"
    );
    log.write_all(asks.as_bytes()).unwrap();
    let mut lines = BufReader::new(log).lines();
    assert!(lines.next().unwrap().unwrap().contains(" 200 "));
    let mut beats = |many: usize| {
        let said = lines.by_ref().map_while(Result::ok);
        said.filter(|line| line == ": beat").take(many).count()
    };
    // Without an update it goes on, though nobody else asks for anything.
    assert_eq!(beats(3), 3);
    assert!(serving.0.try_wait().unwrap().is_none());
    put(&computer.program, &binary_of(OWN));
    // The copy is there until the end, and is told by the end of its log.
    let more = beats(20);
    assert!((1..20).contains(&more), "{more} beats after the update");
    assert_eq!(
        ended(&mut serving.0).code(),
        Some(1),
        "systemd starts it again"
    );
}

/// A program that ends between writing the unit and having systemd read it, or that systemd refuses:
/// the next one makes up for it, and the old version is not started again and again.
#[test]
fn a_unit_that_systemd_did_not_read_is_read_the_next_time() {
    for then in ["kill -9 $PPID", "echo no >&2"] {
        for what in ["bring", "install"] {
            let computer = Computer::new();
            put(&computer.program, &binary_of(&older()));
            computer.ask(&["service", "install"]);
            let old = computer.served();
            let new = computer.another();
            let said = computer.run_without("daemon-reload", then, &new, &["service", what]);
            assert_ne!(said.code, 0, "{said:?}");
            assert_eq!(computer.address().unwrap(), old);
            let text = std::fs::read_to_string(computer.unit_file()).unwrap();
            assert!(text.contains(new.to_str().unwrap()), "{text}");

            let said = computer.run_of(&new, &["service", what]);
            assert_eq!(said.code, 0, "{then}, {what}: {said:?}");
            assert_eq!(computer.served()["version"], OWN, "{then}, {what}");
        }
    }
}

/// People copy a data folder, and `service.json` comes along.
#[test]
fn a_copy_of_the_folder_has_no_service() {
    let computer = Computer::new();
    put(&computer.program, &binary_of(&older()));
    computer.ask(&["service", "install"]);
    let address = computer.served();
    let unit = std::fs::read(computer.unit_file()).unwrap();
    let copy = computer.top().join("copy");
    copy_served(&computer.data, &copy);
    let new = computer.another();
    let of = |program: &Path, folder: &Path, args: &[&str]| -> Said {
        let mut command = computer.command_of(program, args);
        let said = command.env("KANZ_DATA_DIR", folder).output();
        said.unwrap().into()
    };
    let is_as_before = |after: &str| {
        assert_eq!(computer.address().unwrap(), address, "{after}");
        assert_eq!(
            std::fs::read(computer.unit_file()).unwrap(),
            unit,
            "{after}"
        );
        assert_eq!(
            computer.process(),
            address["pid"].as_u64().unwrap(),
            "{after}"
        );
    };
    for program in [&computer.program, &new] {
        let said = of(program, &copy, &["service", "status", "--json"]).json();
        assert_eq!(said["service"], "not installed");
        let said = of(program, &copy, &["service", "bring", "--json"]).json();
        assert_eq!(said, json!({"service": false}));
        is_as_before("bring");
        let said = of(program, &copy, &["service", "remove", "--json"]).json();
        assert!(
            said["did"]
                .as_str()
                .unwrap()
                .contains("no service for this budget")
        );
        is_as_before("remove");
        let said = of(program, &copy, &["service", "install"]);
        assert_eq!(said.code, 1, "{said:?}");
        assert!(said.err.contains("not for the budget in"), "{said:?}");
        assert!(
            said.err.contains(computer.data.to_str().unwrap()),
            "{said:?}"
        );
        assert!(said.err.contains("service remove"), "{said:?}");
        is_as_before("install");
    }
    assert_eq!(of(&new, &copy, &["get-overview"]).code, 0);
    is_as_before("a command");

    // The same folder by another path is no copy.
    let link = computer.top().join("link");
    std::os::unix::fs::symlink(&computer.data, &link).unwrap();
    let said = of(&computer.program, &link, &["service", "status", "--json"]).json();
    assert_eq!(said["running"], true);

    // The first folder is gone, as when it was moved: another command helps then.
    let away = computer.data.with_extension("away");
    std::fs::rename(&computer.data, &away).unwrap();
    let said = of(&new, &copy, &["service", "install"]);
    assert!(said.err.contains("which is gone"), "{said:?}");
    assert!(said.err.contains("systemctl --user disable"), "{said:?}");
    std::fs::rename(&away, &computer.data).unwrap();
}

/// Its file was deleted by hand, and systemd goes on with the process. The link that starts it is still there,
/// also after systemd was asked to take it away.
#[test]
fn a_service_without_its_file_is_seen_and_removed() {
    for is_noted in [true, false] {
        let computer = Computer::new();
        computer.ask(&["service", "install"]);
        assert!(computer.has_links());
        let address = computer.served();
        std::fs::remove_file(computer.unit_file()).unwrap();
        computer.systemctl(&["daemon-reload"]);
        if !is_noted {
            std::fs::remove_file(computer.data.join("service.json")).unwrap();
        }
        let status = computer.ask(&["service", "status"]);
        assert_eq!(status["running"], true, "{status}");
        assert_eq!(status["starts"], "not by itself", "{status}");
        let next = status["next"].as_str().unwrap();
        assert!(next.contains("kanz service remove stops it"), "{status}");
        assert_eq!(computer.address().unwrap(), address);

        computer.ask(&["service", "remove"]);
        assert_eq!(computer.process(), 0);
        assert!(computer.address().is_none() && !computer.has_links());
        assert!(!computer.data.join("service.json").exists());
        assert_eq!(
            computer.ask(&["service", "status"])["service"],
            "not installed"
        );
    }
}

/// The same, and nobody told systemd: it still says that the unit is loaded, and refuses to disable it.
#[test]
fn a_service_whose_file_was_deleted_just_now_is_removed() {
    let computer = Computer::new();
    computer.ask(&["service", "install"]);
    computer.served();
    std::fs::remove_file(computer.unit_file()).unwrap();
    computer.ask(&["service", "remove"]);
    assert_eq!(computer.process(), 0);
    assert!(computer.address().is_none() && !computer.has_links());
}

/// `status` says that the installed version comes by itself only when it does.
#[test]
fn the_status_promises_only_an_update_that_comes() {
    let next = |computer: &Computer| {
        let status = computer.ask(&["service", "status"]);
        assert_ne!(status["version"], status["installed_version"], "{status}");
        let next = status["next"].as_str().unwrap().to_owned();
        assert!(!next.contains("few minutes"), "{next}");
        next
    };
    let computer = Computer::new();
    computer.ask(&["service", "install"]);
    computer.served();
    put(&computer.program, &binary_of(&older()));
    let said = next(&computer);
    assert!(said.contains("older than the one that runs"), "{said}");
    computer.ask(&["service", "remove"]);

    // Others could put a program of theirs there.
    computer.ask(&["service", "install"]);
    assert_eq!(computer.served()["version"], older());
    put(&computer.program, &binary_of(OWN));
    let folder = computer.program.parent().unwrap();
    done(Command::new("chmod").arg("777").arg(folder));
    let said = next(&computer);
    assert!(said.contains("others can change"), "{said}");
    done(Command::new("chmod").arg("755").arg(folder));

    // The unit has another program than the one that runs, which looks only at its own place.
    put(&computer.program, &binary_of(&older()));
    let new = computer.another();
    let said = computer.run_without("restart", "echo no >&2", &new, &["service", "bring"]);
    assert_ne!(said.code, 0, "{said:?}");
    let said = next(&computer);
    assert!(said.contains("systemctl --user restart"), "{said}");
}

/// The guide has the two commands in one box.
#[test]
fn the_status_right_after_a_restart_waits_for_the_answer() {
    let computer = Computer::new();
    computer.ask(&["service", "install"]);
    computer.served();
    if !is_real() {
        std::fs::write(computer.fake().join("slow"), "").unwrap();
    }
    computer.systemctl(&["restart", &computer.unit]);
    let status = computer.ask(&["service", "status"]);
    assert_eq!(status["running"], true, "{status}");
}

#[test]
fn an_update_with_a_broken_service_json_is_still_one_of_the_service() {
    for broken in [Some("{\"file\": "), None] {
        let computer = Computer::new();
        put(&computer.program, &binary_of(&older()));
        computer.ask(&["service", "install"]);
        computer.served();
        let noted = computer.data.join("service.json");
        let before = std::fs::read(&noted).unwrap();
        match broken {
            Some(text) => std::fs::write(&noted, text).unwrap(),
            None => std::fs::remove_file(&noted).unwrap(),
        }
        put(&computer.program, &binary_of(OWN));
        let mut assistant = computer.mcp();
        wait(|| {
            computer
                .address()
                .is_some_and(|address| address["version"] == OWN)
        });
        assert_eq!(
            computer.address().unwrap()["pid"].as_u64().unwrap(),
            computer.process()
        );
        drop(assistant.stdin.take());
        ended(&mut assistant);
        assert_eq!(std::fs::read(&noted).unwrap(), before, "it is whole again");
    }
}

/// The unit or the copy of the program cannot be written. Nothing runs, so the caller has a server of
/// its own.
#[test]
fn a_program_that_cannot_be_put_in_place_keeps_nobody_from_the_budget() {
    let computer = Computer::new();
    put(&computer.program, &binary_of(&older()));
    computer.ask(&["service", "install"]);
    computer.systemctl(&["stop", &computer.unit]);
    let new = computer.another();
    let folder = computer.unit_file().parent().unwrap().to_owned();
    done(Command::new("chmod").arg("555").arg(&folder));
    let said = computer.run_of(&new, &["service", "bring", "--json"]);
    done(Command::new("chmod").arg("755").arg(&folder));
    assert_eq!(said.json(), json!({"service": false}));

    std::fs::write(computer.data.join("bin"), "in the way").unwrap();
    let mut bring = computer.command_of(&new, &["service", "bring", "--json"]);
    bring.env("APPDIR", new.parent().unwrap());
    let said: Said = bring.output().unwrap().into();
    assert_eq!(said.json(), json!({"service": false}));
}

/// The service may start with the computer, before there is a screen. A desktop tells systemd its screen
/// at the sign-in.
#[test]
fn the_backups_open_on_the_screen_of_who_signed_in_after_the_service_started() {
    if is_real() {
        // It would open a window. scripts/service-smoke.sh does this with a systemd of its own.
        return;
    }
    let computer = Computer::new();
    let mut install = computer.command_of(&computer.program, &["service", "install"]);
    install.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY");
    done(install.stdout(Stdio::null()));
    computer.served();
    let folder = computer.data.join("backups");
    let folder = folder.to_str().unwrap();
    let is_refused = || {
        let refused = computer.run(&["backups", "open"]);
        assert_eq!(refused.code, 1, "{refused:?}");
        assert!(refused.err.contains("could not be opened"), "{refused:?}");
        assert!(refused.err.contains(folder), "{refused:?}");
    };
    let put = |name: &str, text: &str| std::fs::write(computer.fake().join(name), text).unwrap();
    let opened = || std::fs::read_to_string(computer.fake().join("opened"));

    is_refused();
    put("environment", "HOME=/home/you\n");
    is_refused();
    assert!(opened().is_err(), "nothing was tried without a screen");

    put("environment", "HOME=/home/you\nDISPLAY=:7\n");
    let said = computer.ask(&["backups", "open"]);
    assert_eq!(said["did"], format!("Opened {folder}"));
    assert_eq!(opened().unwrap(), format!(":7 {folder}\n"));

    put("stays", "");
    computer.ask(&["backups", "open"]);
    put("no-manager", "");
    is_refused();
}

/// As on a main server that nobody sits at: one command, and the service goes on with the new version.
#[test]
fn an_update_from_the_release_is_what_the_service_runs() {
    let computer = Computer::new();
    computer.ask(&["service", "install"]);
    let before = computer.served();
    let changes = computer.ask(&["log", "--limit", "1000"]);
    let feed = Feed::new();
    let new = std::fs::read(binary_of(&newer())).unwrap();
    feed.publish(&newer(), &new);

    let mut command = computer.command_of(&computer.program, &["update", "--json"]);
    command.env("KANZ_UPDATE_FEED", &feed.url);
    let said = Said::from(command.output().unwrap()).json();
    let did = format!("Updated Kanz from {OWN} to {}", newer());
    assert_eq!(said["did"], json!(did));
    assert_eq!(
        said["service"],
        json!(format!("runs {}", newer())),
        "{said}"
    );
    assert_eq!(said["next"], Value::Null);
    assert_eq!(std::fs::read(&computer.program).unwrap(), new);

    let after = computer.served();
    assert_eq!(after["version"], json!(newer()));
    assert_ne!(after["pid"], before["pid"]);
    assert_eq!(computer.servers(), 1);
    assert_eq!(computer.ask(&["log", "--limit", "1000"]), changes);
    assert_eq!(computer.ask(&["check"])["fine"], true);
    let status = computer.ask(&["service", "status"]);
    assert_eq!(status["installed_version"], Value::Null, "{status}");
}
