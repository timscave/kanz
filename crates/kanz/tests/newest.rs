//! `kanz update`: the newest release takes the place of the program, or everything stays as it was.
//! `service.rs` has the one of a service.

mod common;

use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

use common::feed::{Answer, Feed};
use common::{Kanz, Said};
use serde_json::json;

const OWN: &str = env!("CARGO_PKG_VERSION");
const NEW: &str = "99.0.1";

/// A program that says it is Kanz of that version, and nothing else.
fn program(version: &str) -> Vec<u8> {
    format!("#!/bin/sh\n[ \"$1\" != --version ] || echo 'kanz {version}'\n").into_bytes()
}

/// A person's own `kanz`, and a stand-in for GitHub.
struct Computer {
    kanz: Kanz,
    feed: Feed,
    program: PathBuf,
    before: Vec<u8>,
}

impl Computer {
    fn new() -> Self {
        let mut kanz = Kanz::empty();
        let folder = kanz.data().with_file_name("bin");
        std::fs::create_dir(&folder).unwrap();
        let program = folder.join("kanz");
        // Written by another program: one that this process has open for writing could not be run by the
        // tests beside this one.
        let mut copy = Command::new("cp");
        copy.arg(env!("CARGO_BIN_EXE_kanz")).arg(&program);
        assert!(copy.status().unwrap().success());
        kanz.program.clone_from(&program);
        Self {
            before: std::fs::read(&program).unwrap(),
            feed: Feed::new(),
            kanz,
            program,
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = self.kanz.command(args);
        command.env("KANZ_UPDATE_FEED", &self.feed.url);
        command
    }

    fn update(&self, args: &[&str]) -> Said {
        let args = [&["update"], args].concat();
        self.command(&args).output().unwrap().into()
    }

    /// The program is as it was, and nothing else is beside it.
    fn is_as_it_was(&self) {
        assert!(std::fs::read(&self.program).unwrap() == self.before);
        self.has_nothing_else();
    }

    fn has_nothing_else(&self) {
        let folder = self.program.parent().unwrap();
        let names: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|file| file.unwrap().file_name())
            .collect();
        assert_eq!(names, ["kanz"]);
    }

    /// It was refused with these words, and nothing changed.
    fn refuses(&self, words: &str) {
        let said = self.update(&[]);
        assert_eq!(said.code, 1, "{said:?}");
        assert!(said.err.contains(words), "{said:?}");
        self.is_as_it_was();
    }
}

#[test]
fn the_newest_release_takes_the_place_of_the_program() {
    let computer = Computer::new();
    computer.feed.publish("99.0.0", &program("99.0.0"));
    computer.feed.publish(NEW, &program(NEW));
    computer.feed.publish("0.0.1", &program("0.0.1"));

    let said = computer.update(&["--check", "--json"]).json();
    assert_eq!(said["newer"], NEW);
    computer.is_as_it_was();
    assert_eq!(computer.feed.asked().len(), 1, "only the list");

    let said = computer.update(&["--json"]).json();
    assert_eq!(said["did"], format!("Updated Kanz from {OWN} to {NEW}"));
    assert_eq!(said["program"], json!(computer.program));
    assert_eq!(std::fs::read(&computer.program).unwrap(), program(NEW));
    let mode = std::fs::metadata(&computer.program).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o755);
    computer.has_nothing_else();
    assert!(!computer.kanz.data().exists(), "it needs no budget");
}

#[test]
fn there_is_nothing_to_do_without_a_newer_one() {
    let computer = Computer::new();
    for release in [None, Some("0.0.1"), Some(OWN)] {
        if let Some(version) = release {
            computer.feed.publish(version, &program(version));
        }
        for args in [&[][..], &["--check"]] {
            let said = computer.update(args);
            let expected = format!("Kanz {OWN} is the newest version. Nothing changed\n");
            assert_eq!((said.code, said.out), (0, expected), "{release:?}");
        }
    }
    computer.is_as_it_was();
}

#[test]
fn what_is_not_the_file_of_the_release_is_thrown_away() {
    let computer = Computer::new();
    computer.feed.publish(NEW, &program(NEW));
    let file = Feed::at(NEW, &format!("kanz-{NEW}-x86_64"));
    let sums = Feed::at(NEW, "SHA256SUMS");

    let mut other = program(NEW);
    other.push(b'\n');
    computer.feed.answer(&file, other);
    computer.refuses("What was downloaded is not the kanz-99.0.1-x86_64 of the release");

    let mut cut = Answer::from(program(NEW));
    cut.is_cut = true;
    computer.feed.answer(&file, cut);
    computer.refuses("nothing changed");

    computer.feed.answer(&file, program(NEW));
    computer.feed.answer(&sums, b"aa  another\n".to_vec());
    computer.refuses("does not say what kanz-99.0.1-x86_64 has to be");
}

#[test]
fn one_that_does_not_run_here_never_takes_the_place() {
    let wrong = [
        b"\x7fELF for another computer".to_vec(),
        b"#!/bin/sh\necho 'libc.so.6: version not found' >&2\nexit 1\n".to_vec(),
        // It is another version than the release says.
        program("99.0.2"),
    ];
    for file in wrong {
        let computer = Computer::new();
        computer.feed.publish(NEW, &file);
        computer.refuses(&format!(
            "Kanz {NEW} does not run on this computer, so {OWN} stays."
        ));
    }
}

#[test]
fn it_says_so_when_github_does_not_answer() {
    let mut computer = Computer::new();
    let mut busy = Answer::from(b"{}".to_vec());
    busy.status = 403;
    computer.feed.list(busy);
    computer.refuses("GitHub answers no more questions from this network for now");
    let mut broken = Answer::from(Vec::new());
    broken.status = 502;
    computer.feed.list(broken);
    computer.refuses("GitHub answered 502");
    computer
        .feed
        .list(b"<html>sign in to this Wi-Fi</html>".to_vec());
    computer.refuses("GitHub's list of the versions cannot be read");
    computer.feed.url = format!("http://127.0.0.1:{}", common::port());
    computer.refuses("GitHub was not reached, so nothing changed");
}

/// GitHub sends each file from another address.
#[test]
fn it_goes_where_github_sends_it() {
    let computer = Computer::new();
    computer.feed.publish(NEW, &program(NEW));
    computer.feed.answer("/elsewhere", program(NEW));
    let mut moved = Answer::from(Vec::new());
    moved.status = 302;
    moved.to = Some(format!("{}/elsewhere", computer.feed.url));
    let file = Feed::at(NEW, &format!("kanz-{NEW}-x86_64"));
    computer.feed.answer(&file, moved);
    computer.update(&["--json"]).json();
    assert_eq!(std::fs::read(&computer.program).unwrap(), program(NEW));
    assert_eq!(computer.feed.asked().last().unwrap(), "/elsewhere");
}

#[test]
fn a_program_that_is_not_this_persons_to_change_stays() {
    let computer = Computer::new();
    computer.feed.publish(NEW, &program(NEW));
    let folder = computer.program.parent().unwrap();
    let with = |mode: u32| {
        std::fs::set_permissions(folder, Permissions::from_mode(mode)).unwrap();
    };
    // Root may write there all the same.
    if !is_root() {
        with(0o555);
        computer.refuses("Run it as the user who installed Kanz there, or with sudo.");
    }
    with(0o777);
    computer.refuses("others can change");
    with(0o755);

    // A part of an AppImage goes when that is closed.
    let mut command = computer.command(&["update"]);
    let said = command.env("APPDIR", folder).output().unwrap();
    let said = Said::from(said);
    assert!(
        said.err.contains("use the button beside Settings"),
        "{said:?}"
    );
    computer.is_as_it_was();
}

fn is_root() -> bool {
    let me = Command::new("id").arg("-u").output().unwrap();
    me.stdout == b"0\n"
}

#[test]
fn only_this_computer_can_stand_in_for_github() {
    let computer = Computer::new();
    for feed in [
        "http://example.com:80",
        "https://127.0.0.1:1",
        "http://127.0.0.1:1/x",
        "http://127.0.0.1:1@example.com",
    ] {
        let mut command = computer.command(&["update"]);
        let said = Said::from(command.env("KANZ_UPDATE_FEED", feed).output().unwrap());
        assert_eq!(said.code, 2, "{said:?}");
        assert!(
            said.err.contains("must be http://127.0.0.1:<port>"),
            "{said:?}"
        );
    }
    computer.is_as_it_was();
}
