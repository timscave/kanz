//! Runs the `kanz` binary on a data directory of its own.
#![allow(dead_code, unreachable_pub)]

pub mod copying;
pub mod session;

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

pub struct Kanz {
    folder: tempfile::TempDir,
    /// The one that is tested, unless a test says another version of it.
    pub program: PathBuf,
}

impl Drop for Kanz {
    /// Ends the server that a command such as `kanz mcp` left in the background. It would stay for ten minutes,
    /// for a folder that is gone.
    fn drop(&mut self) {
        let address = std::fs::read(self.file("server.json")).unwrap_or_default();
        let address: Value = serde_json::from_slice(&address).unwrap_or_default();
        let Some(pid) = address["pid"].as_u64() else {
            return;
        };
        // The file may be a copy of another one's, and the number that of some other program by now.
        let process = PathBuf::from(format!("/proc/{pid}"));
        let runs = std::fs::read_to_string(process.join("cmdline")).unwrap_or_default();
        let is_of_here = runs.split('\0').any(|part| Path::new(part) == self.data());
        if !is_of_here || !runs.contains("--quit-when-unused") {
            return;
        }
        let _ = Command::new("kill")
            .args(["-s", "TERM", &pid.to_string()])
            .status();
        let start = Instant::now();
        while process.exists() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// What a command answered.
#[derive(Debug)]
pub struct Said {
    pub code: i32,
    pub out: String,
    pub err: String,
}

impl Said {
    pub fn json(&self) -> Value {
        assert_eq!(self.code, 0, "{self:?}");
        serde_json::from_str(&self.out).unwrap_or_else(|_| panic!("{self:?}"))
    }
}

impl From<Output> for Said {
    fn from(output: Output) -> Self {
        let text = |bytes| String::from_utf8(bytes).unwrap();
        Self {
            code: output.status.code().unwrap_or(-1),
            out: text(output.stdout),
            err: text(output.stderr),
        }
    }
}

/// A server, stopped when it is dropped.
pub struct Serving(pub Child);

impl Drop for Serving {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A port that is free now, at 127.0.0.1.
pub fn port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// A library that is loaded before the C library, and has the disk fail or the program killed. See
/// `files/faults.c`.
pub fn faults() -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let library = folder.path().join("faults.so");
    // SQLite is built with the same compiler, so it is there.
    let built = Command::new("cc")
        .args(["-shared", "-fPIC", "-O1", "-o"])
        .arg(&library)
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/files/faults.c"))
        .arg("-ldl")
        .status();
    assert!(built.unwrap().success());
    (folder, library)
}

fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for one in std::fs::read_dir(from).unwrap() {
        let one = one.unwrap();
        let to = to.join(one.file_name());
        if one.file_type().unwrap().is_dir() {
            copy_folder(&one.path(), &to);
        } else {
            std::fs::copy(one.path(), to).unwrap();
        }
    }
}

/// The data directory as it is, which no server has.
pub fn again(from: &Kanz) -> Kanz {
    let kanz = Kanz::empty();
    copy_folder(&from.data(), &kanz.data());
    kanz
}

/// Asks a process to stop, as the system does.
pub fn ask_to_stop(pid: &str) {
    let done = Command::new("kill").args(["-s", "TERM", pid]).status();
    assert!(done.unwrap().success());
}

impl Kanz {
    pub fn empty() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
            program: env!("CARGO_BIN_EXE_kanz").into(),
        }
    }

    pub fn with_the_sample() -> Self {
        let kanz = Self::empty();
        kanz.ask(&["seed"]);
        kanz
    }

    /// A copy of the data directory, which a server has.
    pub fn copied(&self) -> Self {
        let copy = Self::empty();
        copy_served(&self.data(), &copy.data());
        copy
    }

    /// The data directory. It is not there before the first command makes it.
    pub fn data(&self) -> PathBuf {
        self.folder.path().join("data")
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.data().join(name)
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(args)
            .env("KANZ_DATA_DIR", self.data())
            .env("KANZ_TODAY", "2026-12-15")
            .env("TZ", "UTC")
            .current_dir(self.folder.path())
            .stdin(Stdio::null());
        command
    }

    pub fn run(&self, args: &[&str]) -> Said {
        self.command(args).output().unwrap().into()
    }

    pub fn ask(&self, args: &[&str]) -> Value {
        let mut args = args.to_vec();
        args.push("--json");
        self.run(&args).json()
    }

    pub fn serve(&self) -> Serving {
        self.serve_with(&[])
    }

    pub fn serve_with(&self, args: &[&str]) -> Serving {
        let mut command = self.command(&[&["serve"], args].concat());
        let child = command.stdout(Stdio::null()).stderr(Stdio::inherit());
        let serving = Serving(child.spawn().unwrap());
        wait(|| is_written(&self.file("server.json"), serving.0.id()));
        serving
    }

    pub fn address(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(self.file("server.json")).unwrap()).unwrap()
    }
}

/// Copies a data directory that a server has, once that server writes nothing by itself any more. As it
/// starts it adds the interest that is due, and then makes the backup of the day. The backup has its
/// name only when it is whole, so with it both are done.
pub fn copy_served(data: &Path, to: &Path) {
    wait(|| {
        let backups = std::fs::read_dir(data.join("backups"));
        let names = backups.into_iter().flatten().flatten();
        let names: Vec<_> = names
            .map(|file| file.file_name().into_string().unwrap())
            .collect();
        !names.is_empty() && names.iter().all(|name| name.ends_with(".db"))
    });
    let copied = Command::new("cp").arg("-r").args([data, to]).status();
    assert!(copied.unwrap().success());
}

fn is_written(path: &Path, pid: u32) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .is_some_and(|address| address["pid"] == pid)
}

/// How a process ended. It has as long as anything else that is waited for.
pub fn ended(process: &mut Child) -> ExitStatus {
    let mut status = None;
    wait(|| {
        status = process.try_wait().unwrap();
        status.is_some()
    });
    status.unwrap()
}

pub fn wait(mut until: impl FnMut() -> bool) {
    let start = Instant::now();
    while !until() {
        assert!(start.elapsed() < Duration::from_secs(20), "it never came");
        std::thread::sleep(Duration::from_millis(10));
    }
}
