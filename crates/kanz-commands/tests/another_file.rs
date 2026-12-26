//! Somebody puts another file in the place of `kanz.db` while Kanz has it open, or removes it (R4 in
//! `docs/architecture/sync.md`). Nothing is answered as saved that the next start does not have, nobody
//! waits for ever, and the file that was put there is as it was put there.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs::{self, Permissions};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use jiff::tz::TimeZone;
use kanz_commands::admin::admin;
use kanz_commands::queue::{self, Asked};
use kanz_commands::{
    Caller, Clock, Commands, CopySays, Heard, Hello, Limits, LogPart, Operation, Run, Who,
    operation, sample,
};
use kanz_ops::{Code, Problem};
use kanz_store::{Follows, MainServer, RowState, admin_log, open_reader};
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
    assert!(next.contains("`kanz backups restore`"), "{way:?}: {why:?}");
    // What is lost is said, and where the rest of it may be.
    assert_eq!(is_lost(why), way == Way::Copied, "{way:?}: {why:?}");
}

fn is_lost(why: &Problem) -> bool {
    let says = "The budget that was open was written over, and could not be kept. Look for its latest backup";
    why.next.as_deref().is_some_and(|next| next.contains(says))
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

fn touch(path: &Path) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(std::time::SystemTime::now()).unwrap();
}

/// What Kanz says to a person about the file, wherever that is.
fn told(commands: &Commands) -> Vec<String> {
    let logged = admin_log(&commands.machine(), 1000).unwrap();
    let logged = logged.into_iter().map(|entry| entry.did);
    logged.filter(|did| did.contains("kanz.db")).collect()
}

/// A program changed the date of the file, or wrote the very same into it. All of the budget is there, and
/// part of it may be in the log. So Kanz goes on, and nobody hears of it. A title that nothing has any more is
/// still suggested, and is not suggested after a new start: that is no other budget.
#[test]
fn a_file_that_was_only_touched_is_the_same_budget() {
    let undone = |here: &Commands| {
        buy(here, "Never again").unwrap();
        here.call("undo", json!({}), Caller::OWNER).unwrap();
    };
    let deleted = |here: &Commands| {
        let bought = buy(here, "Never again").unwrap();
        let bought = json!({"transaction": bought["record"]});
        (here.call("delete_transaction", bought, Caller::OWNER)).unwrap();
    };
    let same = |path: &Path| fs::write(path, fs::read(path).unwrap()).unwrap();
    type Does<'a> = (&'a dyn Fn(&Commands), &'a dyn Fn(&Path));
    let all: [Does; 4] = [
        (&|_| (), &touch),
        (&undone, &touch),
        (&deleted, &touch),
        (&undone, &same),
    ];
    for (before, touches) in all {
        for is_copy in [false, true] {
            let machine = Machine::new();
            buy(&machine.commands, "Before").unwrap();
            before(&machine.commands);
            if is_copy {
                machine.follows();
            }
            let was = machine.commands.holds().unwrap();
            touches(machine.path());
            let now = answered(&machine.commands, Commands::holds).unwrap();
            assert_eq!((now.is_here, now.last), (true, was.last));
            touches(machine.path());
            let read = |here: &Commands| here.call("get_overview", json!({}), Caller::OWNER);
            answered(&machine.commands, read).unwrap();
            let mut titles = vec!["Before"];
            if !is_copy {
                touches(machine.path());
                answered(&machine.commands, |here| buy(here, "Meanwhile")).unwrap();
                titles.push("Meanwhile");
            }
            touches(machine.path());
            let problems = answered(&machine.commands, Commands::check).unwrap();
            assert_eq!(problems, Vec::<String>::new());
            assert_eq!(told(&machine.commands), Vec::<String>::new());
            assert!(!machine.data().join("backups").exists());

            touches(machine.path());
            let saved = machine.commands.budget().version;
            let path = machine.path().to_owned();
            let folder = machine.close();
            assert!(!path.with_file_name("backups").exists());
            let there = found(&path, &["Before", "Never again", "Meanwhile"]);
            assert_eq!(
                there,
                (saved, titles.iter().map(ToString::to_string).collect())
            );
            drop(folder);
        }
    }
}

/// It comes in the middle of them. Nobody is refused, and all that was answered as saved is there.
#[test]
fn it_is_touched_beside_reads_and_writes() {
    let machine = Machine::new();
    let before = machine.commands.budget().version;
    let (is_over, saved) = (Arc::<AtomicBool>::default(), Arc::<AtomicU64>::default());
    let work = ["", "get_overview", "find_transactions"].map(|name| {
        let here = Arc::clone(&machine.commands);
        let (is_over, saved) = (Arc::clone(&is_over), Arc::clone(&saved));
        thread::spawn(move || {
            while !is_over.load(Ordering::SeqCst) {
                if name.is_empty() {
                    buy(&here, "Beside").unwrap();
                    saved.fetch_add(1, Ordering::SeqCst);
                } else {
                    here.call(name, json!({}), Caller::OWNER).unwrap();
                }
            }
        })
    });
    for round in 0..8 {
        thread::sleep(Duration::from_millis(20 + 7 * round));
        touch(machine.path());
    }
    let start = answered(&machine.commands, |here| here.start().map(|_| ()));
    start.unwrap();
    is_over.store(true, Ordering::SeqCst);
    for one in work {
        answered(&machine.commands, move |_| one.join()).unwrap();
    }
    assert_eq!(told(&machine.commands), Vec::<String>::new());
    assert!(!machine.data().join("backups").exists());
    let path = machine.path().to_owned();
    let _folder = machine.close();
    let (version, _) = found(&path, &[]);
    assert_eq!(version, before + saved.load(Ordering::SeqCst));
}

/// Has something happen to `kanz.db` once the next commit is in the log, which is before Kanz looks at the
/// file again. Says what came of the change, and how long that took.
fn right_after_a_commit(
    machine: &Machine,
    title: &str,
    happens: impl FnOnce() + Send,
) -> (Result<Value, Problem>, Duration) {
    let log = machine.data().join("kanz.db-wal");
    let state = || fs::metadata(&log).map(|log| (log.len(), log.modified().unwrap()));
    let before = state().unwrap();
    thread::scope(|scope| {
        scope.spawn(|| {
            while state().is_ok_and(|now| now == before) {
                std::hint::spin_loop();
            }
            happens();
        });
        let began = Instant::now();
        (buy(&machine.commands, title), began.elapsed())
    })
}

/// A program writes to the file right after a commit, once or for longer than Kanz waits. Then nobody can tell
/// yet whose the file is. The change is saved once, and its caller is told so: it has no key, and would be made
/// a second time after a refusal.
#[test]
fn a_change_is_saved_once_whatever_comes_right_after_it() {
    let machine = Machine::new();
    buy(&machine.commands, "Before").unwrap();
    let mut saved = machine.commands.budget().version;
    // At rest means nothing for 0.3 seconds, and that is waited for 2 seconds.
    for (lasts, waits) in [(0, 300), (2700, 2000)] {
        let is_met = (0..5).any(|_| {
            let (bought, took) = right_after_a_commit(&machine, "Once", || {
                let began = Instant::now();
                touch(machine.path());
                while began.elapsed() < Duration::from_millis(lasts) {
                    thread::sleep(Duration::from_millis(20));
                    touch(machine.path());
                }
            });
            saved += 1;
            assert_eq!(bought.unwrap()["version"], saved);
            let now = answered(&machine.commands, Commands::holds).unwrap();
            assert_eq!(now.last.unwrap().version, saved);
            // Or it came after the last look.
            took > Duration::from_millis(waits)
        });
        assert!(is_met, "it never came in time");
    }
    assert_eq!(told(&machine.commands), Vec::<String>::new());
    let path = machine.path().to_owned();
    let _folder = machine.close();
    assert_eq!(found(&path, &[]).0, saved);
}

/// Nobody can read the log right after a commit, so nobody can say that the change is in it. The caller has to
/// look. Kanz goes on with it once the disk answers again, and it is there once.
#[test]
fn a_change_whose_log_cannot_be_read_may_be_made() {
    let machine = Machine::new();
    buy(&machine.commands, "Before").unwrap();
    let mut saved = machine.commands.budget().version;
    let log = machine.data().join("kanz.db-wal");
    let may_be_read = |mode| fs::set_permissions(&log, Permissions::from_mode(mode)).unwrap();
    may_be_read(0o000);
    if fs::File::open(&log).is_ok() {
        eprintln!("This user reads everything, so nothing can be tried here.");
        return;
    }
    may_be_read(0o600);
    let is_met = (0..5).any(|_| {
        let (bought, _) = right_after_a_commit(&machine, "Once", || {
            may_be_read(0o000);
            touch(machine.path());
        });
        may_be_read(0o600);
        saved += 1;
        for name in ["get_overview", "find_transactions"] {
            let read = move |here: &Commands| here.call(name, json!({}), Caller::OWNER);
            answered(&machine.commands, read).unwrap();
        }
        assert_eq!(machine.commands.budget().version, saved);
        // Or it came after the last look, and the change was told as saved.
        bought.is_err_and(|refused| {
            assert_eq!(refused.code, Code::NoBudget);
            assert!(
                refused.message.contains("may have been made"),
                "{refused:?}"
            );
            true
        })
    });
    assert!(is_met, "it never came in time");
    let path = machine.path().to_owned();
    let _folder = machine.close();
    assert_eq!(found(&path, &[]).0, saved);
}

/// The budget is let go of right after a commit. Whoever asked for the change hears that it may be made, and
/// nobody else does. What was open is kept with it, when that can still be.
#[test]
fn a_change_from_right_before_the_budget_went_may_be_made() {
    for way in WAYS {
        let is_met = (0..5).any(|_| {
            let machine = Machine::new();
            buy(&machine.commands, "Before").unwrap();
            let saved = machine.commands.budget().version + 1;
            let (bought, _) = right_after_a_commit(&machine, "Last", || match way {
                Way::Copied => write_over(&machine),
                _ => machine.put(way, true),
            });
            if way != Way::Copied {
                let read = |here: &Commands| here.call("get_overview", json!({}), Caller::OWNER);
                let next = answered(&machine.commands, read).unwrap_err();
                assert!(!next.message.contains("may have been made"), "{next:?}");
                assert_eq!(found(&machine.kept()[0], &[]).0, saved);
            }
            // Or it came after the last look, and the change was told as saved.
            bought.is_err_and(|refused| {
                let says = "right before that may have been made. Look for it before you make it";
                assert_eq!(refused.code, Code::NoBudget);
                assert!(refused.message.contains(says), "{refused:?}");
                assert_ne!(
                    machine.commands.budget().version,
                    saved,
                    "nobody hears of it"
                );
                true
            })
        });
        assert!(is_met, "{way:?} never came in time");
    }
}

/// The log of the main server goes on after that too, and what is made here is queued.
#[test]
fn a_copy_goes_on_after_a_touch() {
    let (main, copy) = (Machine::new(), Machine::new());
    copy.follows();
    let holds = copy.commands.holds().unwrap();
    buy(&main.commands, "At the main server").unwrap();
    let version = holds.last.unwrap().version;
    let LogPart::Next(log) = main.commands.log_after(version).unwrap() else {
        panic!("the log is damaged");
    };
    touch(copy.path());
    let joined = holds.joined.unwrap();
    copy.commands.accept(&joined, &log, Some(NOW)).unwrap();
    assert_eq!(copy.commands.budget().version, version + 1);

    let here = &copy.commands;
    let path = copy.path().to_owned();
    let asked = Asked {
        history: here.history().to_owned(),
        operation: assigns_and(move || touch(&path)),
        input: json!({"category": "Groceries", "add": 1}),
        caller: Caller::OWNER,
    };
    let Some(queue::Found::Queued(id)) = here.queue(&asked, None).unwrap() else {
        panic!("it is not queued");
    };
    assert_eq!(here.machine().how_many_wait().unwrap().queued, 1);
    touch(copy.path());
    assert!(matches!(
        here.next(id, None, None).unwrap(),
        queue::Next::Send(_)
    ));
    assert!(here.holds().unwrap().is_here);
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
    let written = answered(&machine.commands, |here| buy(here, "Meanwhile"));
    for refused in [read.unwrap_err(), written.unwrap_err()] {
        assert_eq!(refused.code, Code::NoBudget, "{refused:?}");
        assert!(!is_lost(&refused), "it is all there: {refused:?}");
    }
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

/// Has something happen once, as the work on this thread comes to a step.
#[cfg(debug_assertions)]
fn at_the_step<T>(
    name: &'static str,
    happens: impl FnOnce() + 'static,
    run: impl FnOnce() -> T,
) -> T {
    let happens = Cell::new(Some(happens));
    kanz_store::at_each_step(Some(Box::new(move |step| {
        if step == name
            && let Some(happens) = happens.take()
        {
            happens();
        }
    })));
    let done = run();
    kanz_store::at_each_step(None);
    done
}

/// A copy that a change waits on.
#[cfg(debug_assertions)]
fn a_copy_with_a_change() -> Machine {
    let machine = Machine::new();
    machine.follows();
    let here = &machine.commands;
    let asked = Asked {
        history: here.history().to_owned(),
        operation: operation("assign").unwrap(),
        input: json!({"category": "Groceries", "add": 1}),
        caller: Caller::OWNER,
    };
    assert!(here.queue(&asked, None).unwrap().is_some());
    machine
}

/// No `offline.db` can be made of a budget that is not there any more. Whoever tries hears so, and is not told
/// that nothing waits.
#[test]
#[cfg(debug_assertions)]
fn a_change_still_waits_when_the_budget_is_lost() {
    for way in WAYS {
        let machine = a_copy_with_a_change();
        let here = &machine.commands;
        assert!(here.has_what_waits().unwrap(), "{way:?}");
        put(way, &machine.older(), machine.path());
        assert_eq!(here.needs_a_budget().unwrap_err().code, Code::NoBudget);
        assert!(here.has_what_waits().unwrap(), "{way:?}");
        assert!(here.has_lost_its_file(), "{way:?}");
        let made = here.go_offline().map(|_| ());
        assert_eq!(made.unwrap_err().code, Code::NoBudget, "{way:?}");
    }
}

/// `kanz promote` with another file in the place of the budget. Until `queue.db` has it the machine stays a copy.
/// After that it is the main server, and the change waits on. The file is left alone either way.
#[test]
#[cfg(debug_assertions)]
fn a_copy_takes_over_nothing_with_another_file() {
    for way in WAYS {
        for step in [
            None,
            Some("the copy is backed up"),
            Some("the machine is the main server"),
        ] {
            let about = format!("{way:?}, {step:?}");
            let machine = a_copy_with_a_change();
            let here = &machine.commands;
            let (path, older) = (machine.path().to_owned(), machine.older());
            let expected = (way != Way::Removed).then(|| fs::read(&older).unwrap());
            let takes_over = || here.take_over(0, "Became the main server");
            let refused = match step {
                None => {
                    put(way, &older, &path);
                    takes_over()
                }
                Some(step) => {
                    let path = path.clone();
                    at_the_step(step, move || put(way, &older, &path), takes_over)
                }
            };
            assert!(refused.is_err(), "{about}");
            assert_eq!(
                here.needs_a_budget().unwrap_err().code,
                Code::NoBudget,
                "{about}"
            );
            let standing = here.standing().unwrap();
            let is_main = step == Some("the machine is the main server");
            assert_eq!(
                (standing.is_copy, standing.replaced),
                (!is_main, i64::from(is_main)),
                "{about}"
            );
            assert_eq!(here.machine().how_many_wait().unwrap().queued, 1, "{about}");
            let _folder = machine.close();
            assert_eq!(fs::read(&path).ok(), expected, "{about}");
        }
    }
}

/// A touch in the middle of it is no reason to stop, and the change that waited is made once.
#[test]
#[cfg(debug_assertions)]
fn a_copy_takes_over_after_a_touch() {
    for step in ["the copy is backed up", "the change is marked as sent"] {
        let machine = a_copy_with_a_change();
        let here = &machine.commands;
        let (path, before) = (machine.path().to_owned(), here.budget().version);
        let takes_over = || here.take_over(0, "Became the main server");
        at_the_step(step, move || touch(&path), takes_over).unwrap();
        assert_eq!(here.standing().unwrap().replaced, 1, "{step}");
        assert_eq!(here.machine().how_many_wait().unwrap().queued, 0, "{step}");
        assert_eq!(here.budget().version, before + 1, "{step}");
        let path = machine.path().to_owned();
        let _folder = machine.close();
        assert_eq!(found(&path, &[]).0, before + 1, "{step}");
    }
}

/// A main server that stays goes above the count of another one, in both files. With another file it does not, and
/// the count that is in `queue.db` stays too. After a touch it goes up once.
#[test]
fn no_count_is_written_into_another_file() {
    type Raises = fn(&Commands, &Hello) -> Result<(), Problem>;
    let old_one_said = |here: &Commands, hello: &Hello| {
        let told = here.whom_to_tell()?.unwrap();
        here.old_main_said(&told, hello)
            .map(|heard| assert_eq!(heard, Heard::Raised))
    };
    let stays = |here: &Commands, hello: &Hello| {
        here.stays_the_main_server(hello)
            .map(|stays| assert!(stays))
    };
    let another_joins = |here: &Commands, hello: &Hello| {
        let says = CopySays {
            budget: Some(hello.budget.clone()),
            replaced: Some(hello.replaced),
            joins: true,
            ..CopySays::default()
        };
        here.hello(&says, None, || ()).map(drop)
    };
    let all: [(&str, Raises); 3] = [
        ("the old one said", old_one_said),
        ("it stays", stays),
        ("another joins", another_joins),
    ];
    for (name, raises) in all {
        for way in WAYS.map(Some).into_iter().chain([None]) {
            let about = format!("{name}, {way:?}");
            let machine = Machine::new();
            let here = &machine.commands;
            let hello = here.hello(&CopySays::default(), None, || ()).unwrap();
            machine.follows();
            let joined = here.holds().unwrap().joined.unwrap();
            here.machine().main_is_named(&joined, &hello.name).unwrap();
            here.take_over(0, "Became the main server").unwrap();
            here.looks_after_the_file().unwrap();
            let hello = Hello {
                replaced: 4,
                heard: Some(0),
                ..hello
            };
            let count = || here.standing().unwrap().count();
            let Some(way) = way else {
                touch(machine.path());
                raises(here, &hello).unwrap();
                assert_eq!((count(), here.store().replaced()), (5, 5), "{about}");
                continue;
            };
            let expected = (way != Way::Removed).then(|| fs::read(machine.older()).unwrap());
            machine.put(way, true);
            is_refused(&raises(here, &hello).unwrap_err(), way);
            assert_eq!(count(), 1, "{about}");
            // It hears all the same that a person chose the other one.
            let told = here.whom_to_tell().unwrap().unwrap();
            let chosen = Hello {
                heard: Some(1),
                ..hello
            };
            let heard = here.old_main_said(&told, &chosen).unwrap();
            assert_eq!(heard, Heard::Stopped, "{about}");
            let path = machine.path().to_owned();
            let _folder = machine.close();
            assert_eq!(fs::read(&path).ok(), expected, "{about}");
        }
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

/// Kanz was killed while it compared the file, and the log has only its second name. The next start says where
/// it is.
#[test]
fn a_log_from_before_a_crash_is_told() {
    let machine = Machine::new();
    let path = machine.path().to_owned();
    let _folder = machine.close();
    fs::write(path.with_file_name("kanz.db-wal.held-1"), "The log").unwrap();
    let told = told(&open(&path));
    let kept = path
        .with_file_name("backups")
        .join("replaced-2026-12-15-1797325920.db-wal");
    assert_eq!(fs::read(&kept).unwrap(), b"The log");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains(&format!("are kept in {}", kept.display())),
        "{told:?}"
    );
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
