//! Somebody puts another file in the place of `kanz.db` while Kanz has it open, or removes it (R4 in
//! `docs/architecture/sync.md`). Nothing is answered as saved that the next start does not have, nobody
//! waits for ever, and the file that was put there is as it was put there.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, mpsc};
use std::thread;
use std::time::Duration;

use jiff::tz::TimeZone;
use kanz_commands::admin::admin;
use kanz_commands::queue::{self, Asked};
use kanz_commands::{Caller, Clock, Commands, Limits, Operation, Run, Who, operation, sample};
use kanz_ops::{Code, Problem};
use kanz_store::{Follows, MainServer, RowState, open_reader};
use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::TempDir;

/// 15 December 2026, at 09:12.
const NOW: i64 = 1_797_325_920;

fn open(path: &Path) -> Commands {
    Commands::open(path, Clock::fixed(TimeZone::UTC, NOW), Limits::default()).unwrap()
}

/// How somebody does it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// `mv another.db kanz.db`
    Moved,
    /// `cp another.db kanz.db`, which writes into the file that is open.
    Copied,
    /// `rm kanz.db`
    Removed,
}

const WAYS: [Way; 3] = [Way::Moved, Way::Copied, Way::Removed];

fn put(way: Way, older: &Path, path: &Path) {
    match way {
        Way::Moved => fs::rename(older, path).unwrap(),
        Way::Copied => drop(fs::copy(older, path).unwrap()),
        Way::Removed => fs::remove_file(path).unwrap(),
    }
}

/// Made once: that takes longer than all the rest.
static SAMPLE: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kanz.db");
    drop(sample::seed(&path, TimeZone::UTC).unwrap());
    fs::read(path).unwrap()
});

/// A machine with the sample budget, and an older state of it in a file of its own.
struct Machine {
    folder: TempDir,
    commands: Arc<Commands>,
}

impl Machine {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("data/kanz.db");
        fs::create_dir(path.parent().unwrap()).unwrap();
        fs::write(&path, &*SAMPLE).unwrap();
        let commands = Arc::new(open(&path));
        let machine = Self { folder, commands };
        kanz_store::copy_file(&path, &machine.older()).unwrap();
        machine
    }

    fn path(&self) -> &Path {
        self.commands.path()
    }

    fn data(&self) -> &Path {
        self.path().parent().unwrap()
    }

    fn older(&self) -> PathBuf {
        self.folder.path().join("older.db")
    }

    fn follows(&self) {
        let follows = Follows {
            main: MainServer {
                address: "http://100.64.0.10:4765".to_owned(),
                token: "the token of the device".to_owned(),
            },
            last: self.commands.holds().unwrap().last,
        };
        assert!(self.commands.follow_main(&follows, 0, "Connected").unwrap());
    }

    /// Puts the older state there. `with_log` leaves what was beside the file.
    fn put(&self, way: Way, with_log: bool) {
        put(way, &self.older(), self.path());
        if !with_log {
            for name in ["kanz.db-wal", "kanz.db-shm"] {
                fs::remove_file(self.data().join(name)).unwrap();
            }
        }
    }

    fn close(self) -> TempDir {
        let commands = Arc::into_inner(self.commands).expect("somebody still has the budget");
        drop(commands.close());
        self.folder
    }

    /// What was open when the file lost its name.
    fn kept(&self) -> Vec<PathBuf> {
        kept(self.data())
    }
}

fn kept(data: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(data.join("backups")).into_iter().flatten();
    let mut all: Vec<PathBuf> = all.map(|one| one.unwrap().path()).collect();
    // The log of a file that was written over is of use to nobody but a person who looks for something.
    all.retain(|path| {
        let path = path.to_str().unwrap();
        path.contains("/replaced-") && path.ends_with(".db")
    });
    all.sort();
    all
}

/// Everything in a folder, to see whether anybody touched it.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let files = fs::read_dir(folder).unwrap().map(Result::unwrap);
    files
        .filter(|one| one.path().is_file())
        .map(|one| {
            let name = one.file_name().into_string().unwrap();
            (name, fs::read(one.path()).unwrap())
        })
        .collect()
}

/// Nobody may wait for ever.
fn answered<T: Send + 'static>(
    commands: &Arc<Commands>,
    ask: impl FnOnce(&Commands) -> T + Send + 'static,
) -> T {
    let (says, hears) = mpsc::channel();
    let commands = Arc::clone(commands);
    let asks = thread::spawn(move || {
        says.send(ask(&commands)).ok();
        drop(commands);
    });
    let answer = hears.recv_timeout(Duration::from_secs(20));
    let answer = answer.expect("it is never answered");
    asks.join().unwrap();
    answer
}

fn buy(commands: &Commands, title: &str) -> Result<Value, Problem> {
    let bought = json!({"amount": 1, "title": title, "category": "Groceries", "account": "Cash"});
    commands.call("add_transaction", bought, Caller::OWNER)
}

/// The version that a file has when nobody has it open, and which of these were bought there.
fn found(path: &Path, titles: &[&str]) -> (u64, Vec<String>) {
    let commands = open(path);
    assert_eq!(commands.check().unwrap(), Vec::<String>::new());
    let is_there = |title: &&&str| {
        let find = json!({"text": title});
        let found = commands.call("find_transactions", find, Caller::OWNER);
        !found.unwrap()["transactions"]
            .as_array()
            .unwrap()
            .is_empty()
    };
    let there = titles.iter().filter(is_there).map(ToString::to_string);
    (commands.budget().version, there.collect())
}

fn is_refused(why: &Problem, way: Way) {
    assert_eq!(why.code, Code::NoBudget, "{way:?}: {why:?}");
    let says = match way {
        Way::Moved => "Another file was put in the place of kanz.db while Kanz was running",
        Way::Copied => "Something else than Kanz wrote kanz.db while Kanz was running",
        Way::Removed => "kanz.db was removed or moved away while Kanz was running",
    };
    assert!(why.message.starts_with(says), "{way:?}: {why:?}");
    let next = why.next.as_deref().unwrap();
    assert!(next.contains("`kanz backups restore`"), "{way:?}: {next}");
}

/// The worst that can happen: a change that is answered as saved, and is in a file that nobody finds
/// again.
#[test]
fn no_change_is_saved_into_a_file_that_is_not_there_any_more() {
    for way in WAYS {
        for with_log in [true, false] {
            let machine = Machine::new();
            let before = answered(&machine.commands, |here| buy(here, "Before")).unwrap();
            machine.put(way, with_log);
            let put = fs::read(machine.path()).ok();
            for _ in 0..3 {
                let refused = answered(&machine.commands, |here| buy(here, "Meanwhile"));
                is_refused(&refused.unwrap_err(), way);
            }
            // It is not closed: a crash is no worse than a stop.
            assert_eq!(fs::read(machine.path()).ok(), put, "{way:?}, {with_log}");
            let crashed = machine.folder.path().join("crashed");
            fs::create_dir(&crashed).unwrap();
            for (name, content) in files(machine.data()) {
                fs::write(crashed.join(name), content).unwrap();
            }

            let kept = machine.kept();
            let path = machine.path().to_owned();
            let folder = machine.close();
            assert_eq!(fs::read(&path).ok(), put, "{way:?}, {with_log}");
            let version = before["version"].as_u64().unwrap();
            for data in [path, crashed.join("kanz.db")] {
                if way != Way::Removed {
                    let (there, titles) = found(&data, &["Before", "Meanwhile"]);
                    assert_eq!(
                        (there, titles),
                        (version - 1, vec![]),
                        "{way:?}, {with_log}"
                    );
                }
            }
            // `cp` wrote over it, so there is nothing left to keep.
            assert_eq!(kept.len(), usize::from(way != Way::Copied), "{kept:?}");
            for kept in kept {
                let own = folder.path().join("own.db");
                fs::copy(kept, &own).unwrap();
                let (there, titles) = found(&own, &["Before", "Meanwhile"]);
                assert_eq!((there, titles), (version, vec!["Before".to_owned()]));
            }
        }
    }
}

/// The version of the budget in memory is never the one of the other file. A read waited for that.
#[test]
fn a_read_is_answered_whatever_is_there() {
    for way in WAYS {
        let machine = Machine::new();
        buy(&machine.commands, "Before").unwrap();
        machine.put(way, true);
        for name in ["get_overview", "find_transactions", "list_changes"] {
            let answer = answered(&machine.commands, |here| {
                here.call(name, json!({}), Caller::OWNER)
            });
            is_refused(&answer.unwrap_err(), way);
        }
        let start = answered(&machine.commands, |here| here.start().map(|_| ()));
        is_refused(&start.unwrap_err(), way);
        let missed = answered(&machine.commands, |here| here.missed(1).map(|_| ()));
        is_refused(&missed.unwrap_err(), way);
        let checked = answered(&machine.commands, Commands::check);
        is_refused(&checked.unwrap_err(), way);
        let sent = answered(&machine.commands, |here| here.file_to_send().map(|_| ()));
        is_refused(&sent.unwrap_err(), way);
        let holds = answered(&machine.commands, Commands::holds);
        is_refused(&holds.unwrap_err(), way);
        assert!(!machine.commands.has_a_budget());
    }
}

/// Writes the older state into the file that is open, which stays as long as it was. `cp` makes it empty
/// first, and a read in that very moment ends the program: the file is mapped.
fn write_over(machine: &Machine) {
    let older = fs::read(machine.older()).unwrap();
    let mut file = (fs::File::options().write(true))
        .open(machine.path())
        .unwrap();
    file.write_all(&older).unwrap();
}

/// What was mapped is not there any more, and to read it would end the program. So the file is looked at
/// before.
#[test]
fn a_file_that_is_shorter_is_not_read() {
    let machine = Machine::new();
    let find = |here: &Commands| {
        let find = json!({"text": "central", "limit": 200});
        here.call("find_transactions", find, Caller::OWNER)
    };
    answered(&machine.commands, find).unwrap();
    fs::write(machine.path(), "This is no budget.").unwrap();
    let answer = answered(&machine.commands, find);
    is_refused(&answer.unwrap_err(), Way::Copied);
}

/// Reads and writes go on while it happens, so that it comes in the middle of them.
fn it_happens_beside_others(way: Way) {
    let last = Arc::new(AtomicU64::new(0));
    for round in 0..8 {
        let machine = Machine::new();
        let is_over = Arc::new(AtomicBool::new(false));
        let work = [true, false, false].map(|writes| {
            let (here, last) = (Arc::clone(&machine.commands), Arc::clone(&last));
            let is_over = Arc::clone(&is_over);
            thread::spawn(move || {
                loop {
                    let was_over = is_over.load(Ordering::SeqCst);
                    let answer = match writes {
                        true => buy(&here, "Beside"),
                        false => here.call("get_overview", json!({}), Caller::OWNER),
                    };
                    match answer {
                        Err(why) if why.code == Code::NoBudget => return,
                        Err(why) => panic!("{way:?}: {why:?}"),
                        Ok(_) if was_over => panic!("{way:?}: it goes on"),
                        Ok(saved) if writes => {
                            last.store(saved["version"].as_u64().unwrap(), Ordering::SeqCst);
                        }
                        Ok(_) => {}
                    }
                }
            })
        });
        thread::sleep(Duration::from_millis(5 + 3 * round));
        match way {
            Way::Copied => write_over(&machine),
            _ => machine.put(way, true),
        }
        let put = fs::read(machine.path()).ok();
        is_over.store(true, Ordering::SeqCst);
        for one in work {
            answered(&machine.commands, move |_| one.join()).unwrap();
        }
        let (path, kept) = (machine.path().to_owned(), machine.kept());
        let folder = machine.close();
        assert_eq!(fs::read(&path).ok(), put, "{way:?}");
        assert_eq!(kept.len(), usize::from(way != Way::Copied), "{kept:?}");
        for kept in kept {
            let own = folder.path().join("own.db");
            fs::copy(kept, &own).unwrap();
            let (version, saved) = (found(&own, &[]).0, last.load(Ordering::SeqCst));
            assert!(
                version >= saved,
                "{way:?}: {version}, and {saved} was saved"
            );
        }
        last.store(0, Ordering::SeqCst);
    }
}

#[test]
fn it_is_moved_there_beside_reads_and_writes() {
    it_happens_beside_others(Way::Moved);
}

#[test]
fn it_is_removed_beside_reads_and_writes() {
    it_happens_beside_others(Way::Removed);
}

#[test]
fn it_is_written_over_beside_reads_and_writes() {
    it_happens_beside_others(Way::Copied);
}

/// Somebody touched it, or wrote the very same into it. All of the budget is there, and part of it may
/// be in the log. A title that nothing has any more is still suggested, and is not suggested after a new
/// start: that is no other budget.
#[test]
fn a_file_that_says_the_same_keeps_its_log() {
    let machine = Machine::new();
    buy(&machine.commands, "Before").unwrap();
    buy(&machine.commands, "Never again").unwrap();
    let saved = machine.commands.call("undo", json!({}), Caller::OWNER);
    let saved = saved.unwrap();
    let file = fs::File::options()
        .write(true)
        .open(machine.path())
        .unwrap();
    file.set_modified(std::time::SystemTime::now()).unwrap();
    drop(file);
    let refused = answered(&machine.commands, |here| buy(here, "Meanwhile"));
    is_refused(&refused.unwrap_err(), Way::Copied);
    assert!(!machine.data().join("backups").exists());
    let path = machine.path().to_owned();
    let _folder = machine.close();
    let (version, titles) = found(&path, &["Before", "Never again", "Meanwhile"]);
    assert_eq!(version, saved["version"].as_u64().unwrap());
    assert_eq!(titles, ["Before"]);
}

/// Another program can write to a budget as SQLite does it. Kanz did not make that change, so it does
/// not go on with it, and takes nothing away.
#[test]
fn a_change_of_another_program_is_no_reason_to_wait() {
    let machine = Machine::new();
    buy(&machine.commands, "Before").unwrap();
    let other = Connection::open(machine.path()).unwrap();
    other.pragma_update(None, "foreign_keys", false).unwrap();
    let change = "UPDATE applications SET version = version + 1
        WHERE version = (SELECT max(version) FROM applications)";
    assert_eq!(other.execute(change, []).unwrap(), 1);
    let before = files(machine.data());
    let read = answered(&machine.commands, |here| {
        here.call("get_overview", json!({}), Caller::OWNER)
    });
    is_refused(&read.unwrap_err(), Way::Copied);
    let written = answered(&machine.commands, |here| buy(here, "Meanwhile"));
    is_refused(&written.unwrap_err(), Way::Copied);
    let after = files(machine.data());
    for name in ["kanz.db", "kanz.db-wal"] {
        assert!(before[name] == after[name], "{name}");
    }
}

/// The main server has the budget, so a copy counts it as gone and gets it again.
#[test]
fn a_copy_counts_it_as_gone() {
    for way in WAYS {
        let machine = Machine::new();
        machine.follows();
        let before = machine.commands.holds().unwrap();
        assert!(before.is_here);
        machine.put(way, true);
        for _ in 0..2 {
            let now = answered(&machine.commands, Commands::holds).unwrap();
            assert!(!now.is_here, "{way:?}");
            assert_eq!(
                (now.last, now.joined),
                (before.last.clone(), before.joined.clone())
            );
            let read = answered(&machine.commands, |here| here.start().map(|_| ()));
            let why = read.unwrap_err();
            assert_eq!(why.code, Code::NoBudget);
            assert_eq!(why.message, "The budget is not on this computer yet.");
        }
        machine.commands.waits_for(Some("Update Kanz."));
        let why = machine.commands.start().map(|_| ()).unwrap_err();
        assert_eq!(why.next.as_deref(), Some("Update Kanz."));
    }
}

/// `assign`, and something that happens once it was worked out.
fn assigns_and(happens: impl FnOnce() + 'static) -> &'static Operation {
    type Happens = Box<dyn FnOnce()>;
    thread_local! { static HAPPENS: RefCell<Option<Happens>> = const { RefCell::new(None) }; }
    HAPPENS.set(Some(Box::new(happens)));
    let run = Run::Write(|input, context| {
        let Run::Write(plan) = operation("assign").unwrap().run else {
            panic!("it is no write");
        };
        let planned = plan(input, context);
        HAPPENS.take().into_iter().for_each(|happens| happens());
        planned
    });
    let assign = *operation("assign").unwrap();
    Box::leak(Box::new(Operation { run, ..assign }))
}

/// What a copy notes of a change stays when the budget comes again. So nothing is noted that was worked
/// out with another file, and what waits goes on waiting.
#[test]
fn nothing_is_noted_of_a_change_with_another_file() {
    for way in WAYS {
        let machine = Machine::new();
        machine.follows();
        let here = &machine.commands;
        let asked = |operation| Asked {
            history: here.history().to_owned(),
            operation,
            input: json!({"category": "Groceries", "add": 1}),
            caller: Caller::OWNER,
        };
        let first = here.queue(&asked(operation("assign").unwrap()), None);
        let Some(queue::Found::Queued(id)) = first.unwrap() else {
            panic!("it is not queued");
        };
        let (path, older) = (machine.path().to_owned(), machine.older());
        let comes = assigns_and(move || put(way, &older, &path));
        let refused = here.queue(&asked(comes), None).unwrap_err();
        assert_eq!(refused.code, Code::NoBudget, "{way:?}");
        assert_eq!(here.machine().how_many_wait().unwrap().queued, 1, "{way:?}");

        let refused = here.next(id, None, None).err().unwrap();
        assert_eq!(refused.code, Code::NoBudget, "{way:?}");
        let row = here.machine().queued(id).unwrap().unwrap();
        assert_eq!(row.state, RowState::Queued, "{way:?}");
        assert!(here.answer(id, false, true).unwrap().is_none(), "{way:?}");
    }
}

/// What a main server says is not for the follower of a copy to change.
#[test]
fn a_main_server_waits_for_nobody() {
    let machine = Machine::new();
    machine.put(Way::Moved, true);
    is_refused(&machine.commands.needs_a_budget().unwrap_err(), Way::Moved);
    machine.commands.waits_for(None);
    is_refused(&machine.commands.needs_a_budget().unwrap_err(), Way::Moved);
}

/// Another file is no backup of this budget.
#[test]
fn it_never_becomes_the_backup_of_the_day() {
    for way in WAYS {
        let machine = Machine::new();
        machine.put(way, true);
        let backs_up = admin("make_backup").unwrap().run;
        let answer = answered(&machine.commands, move |here| {
            backs_up(json!({}), here, Who::Owner)
        });
        is_refused(&answer.unwrap_err(), way);
        let names = fs::read_dir(machine.data().join("backups"));
        let names = names.into_iter().flatten().map(|one| one.unwrap().path());
        let mut others = names.filter(|path| !path.to_str().unwrap().contains("/replaced-"));
        assert_eq!(others.next(), None, "{way:?}");
    }
}

/// There is no room for it. It stays open, and is kept once there is some.
#[test]
fn what_was_open_is_kept_later_when_it_cannot_be_now() {
    let machine = Machine::new();
    buy(&machine.commands, "Before").unwrap();
    let backups = machine.data().join("backups");
    fs::write(&backups, "Something is in the way.").unwrap();
    machine.put(Way::Moved, true);
    let why = answered(&machine.commands, |here| buy(here, "Meanwhile"));
    let why = why.unwrap_err();
    is_refused(&why, Way::Moved);
    assert!(why.next.unwrap().contains("could not be kept"));
    fs::remove_file(&backups).unwrap();
    let (data, put) = (machine.data().to_owned(), fs::read(machine.path()).unwrap());
    let folder = machine.close();
    assert_eq!(fs::read(data.join("kanz.db")).unwrap(), put);
    let kept = kept(&data);
    assert_eq!(kept.len(), 1, "{kept:?}");
    let own = folder.path().join("own.db");
    fs::copy(&kept[0], &own).unwrap();
    assert_eq!(found(&own, &["Before", "Meanwhile"]).1, ["Before"]);
}

/// The new start is with what is there, as it says.
#[test]
fn the_next_start_uses_the_file_that_was_put_there() {
    let machine = Machine::new();
    buy(&machine.commands, "Before").unwrap();
    machine.put(Way::Moved, true);
    let told = Arc::new(AtomicUsize::new(0));
    let tells = Arc::clone(&told);
    machine.commands.when_gone(move || {
        tells.fetch_add(1, Ordering::SeqCst);
    });
    for _ in 0..3 {
        assert!(machine.commands.needs_a_budget().is_err());
    }
    assert_eq!(told.load(Ordering::SeqCst), 1, "once");
    let path = machine.path().to_owned();
    let _folder = machine.close();
    let commands = open(&path);
    assert!(buy(&commands, "After").is_ok());
    drop(commands);
    assert!(open_reader(&path).is_ok());
    assert_eq!(found(&path, &["Before", "After"]).1, ["After"]);
}
