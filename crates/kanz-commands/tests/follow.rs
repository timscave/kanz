//! A budget that only the log of a main server changes. The rules are those of
//! `docs/architecture/sync.md`.

use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, SystemTime};

use jiff::tz::TimeZone;
use kanz_commands::admin::admin;
use kanz_commands::{
    Caller, Clock, Commands, Contents, CopySays, Heard, Hello, Limits, TOGETHER, Unopened, Who,
    sample,
};
use kanz_ops::{Code, Problem};
use kanz_store::{Follows, Logged, MainServer, StoreError, can_be_read, open_reader, whole_after};
use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::TempDir;

/// 15 December 2026, at 09:12.
const NOW: i64 = 1_797_325_920;

fn open(path: &Path) -> Commands {
    Commands::open(path, Clock::fixed(TimeZone::UTC, NOW), Limits::default()).unwrap()
}

/// A machine with the sample budget, and another one with the same.
fn two() -> (TempDir, Commands, Commands) {
    let folder = tempfile::tempdir().unwrap();
    let [here, there] = ["here", "there"].map(|name| folder.path().join(name).join("kanz.db"));
    for path in [&here, &there] {
        std::fs::create_dir(path.parent().unwrap()).unwrap();
    }
    drop(sample::seed(&there, TimeZone::UTC).unwrap());
    kanz_store::copy_file(&there, &here).unwrap();
    let (here, there) = (open(&here), open(&there));
    (folder, here, there)
}

/// What a machine says when it was compared with the main server.
fn follows(commands: &Commands) -> Follows {
    Follows {
        main: MainServer {
            address: "http://100.64.0.10:4765".to_owned(),
            token: "the token of the device".to_owned(),
        },
        last: commands.holds().unwrap().last,
    }
}

/// The join by which it follows.
fn joined(commands: &Commands) -> String {
    commands.holds().unwrap().joined.unwrap()
}

fn assign(commands: &Commands, dry_run: bool) -> Result<Value, Problem> {
    let input = json!({"category": "Groceries", "add": 1, "dry_run": dry_run});
    commands.call("assign", input, Caller::OWNER)
}

fn ask_admin(commands: &Commands, name: &str, input: Value) -> Value {
    (admin(name).unwrap().run)(input, commands, Who::Owner).unwrap()
}

/// Everything after a version. It is read in parts.
fn log(commands: &Commands, after: u64) -> Vec<Logged> {
    let file = open_reader(commands.path()).unwrap();
    let mut all: Vec<Logged> = Vec::new();
    loop {
        let after = all.last().map_or(after, |last| last.version);
        let part = whole_after(&file, after).unwrap();
        if part.is_empty() {
            return all;
        }
        all.extend(part);
    }
}

/// R3, R10 and R35.
#[test]
fn a_copy_takes_what_the_log_brings_and_nothing_else() {
    let (_folder, here, there) = two();
    assert!(!here.is_copy());
    assert!(here.follow_main(&follows(&here), 0, "Connected").unwrap());
    assert!(here.is_copy());
    let before = here.budget().version;
    let refused = assign(&here, false).unwrap_err();
    assert_eq!(refused.code, Code::Refused);
    assert_eq!(
        refused.message,
        "This computer has a copy of the budget, so nothing was changed."
    );
    let undo = here.call("undo", json!({}), Caller::OWNER);
    assert_eq!(undo.unwrap_err().message, refused.message);
    assert!(assign(&here, true).is_ok());
    here.new_day().unwrap();
    assert_eq!(here.budget().version, before);

    let told = Arc::new(Mutex::new(Vec::new()));
    let hears = Arc::clone(&told);
    here.follow(move |change| hears.lock().unwrap().push(change.version));
    for _ in 0..3 {
        assign(&there, false).unwrap();
    }
    let new = log(&there, before);
    assert_eq!(new.len(), 3);
    here.accept(&joined(&here), &new[..1], None).unwrap();
    assert_eq!(here.holds().unwrap().synced_at, None, "there is more");
    // One that was lost on the way, and one that came twice.
    for wrong in [&new[2..], &new[..1]] {
        let refused = here.accept(&joined(&here), wrong, Some(NOW)).unwrap_err();
        assert!(matches!(refused, StoreError::NotNext { .. }), "{refused:?}");
    }
    here.accept(&joined(&here), &new[1..], Some(NOW)).unwrap();
    assert_eq!(*told.lock().unwrap(), [before + 1, before + 2, before + 3]);
    let whole = |of: &Commands| json!(log(of, 0));
    assert_eq!(whole(&here), whole(&there));
    assert_eq!(here.check().unwrap(), Vec::<String>::new());
    let list = |of: &Commands| {
        let input = json!({"limit": 5});
        of.call("list_changes", input, Caller::OWNER).unwrap()
    };
    assert_eq!(list(&here), list(&there));

    // `queue.db` has the same version (R52), for a day when `kanz.db` is lost.
    let (holds, all) = (here.holds().unwrap(), there.holds().unwrap());
    assert_eq!((&holds.last, holds.synced_at), (&all.last, Some(NOW)));
    assert_eq!(holds.follows.unwrap().last, all.last);
}

/// R54: a log of A that is still open when the machine has joined B. The two have as many changes, so
/// the version alone would let it in.
#[test]
fn a_log_that_comes_late_writes_nothing_into_the_budget_of_another() {
    let (_folder, here, there) = two();
    here.follow_main(&follows(&here), 0, "Connected").unwrap();
    let (of_a, before) = (joined(&here), here.budget().version);
    assign(&there, false).unwrap();
    let late = log(&there, before);
    let refused = |here: &Commands, joined: &str| {
        let said = here.accept(joined, &late, Some(NOW + 5)).unwrap_err();
        assert!(matches!(said, StoreError::NotFollowed), "{said:?}");
        let holds = here.holds().unwrap();
        assert_eq!(
            (holds.last.unwrap().version, holds.synced_at),
            (before, None)
        );
    };
    let mut other = follows(&here);
    other.main.address = "http://100.64.0.11:4765".to_owned();
    here.follow_main(&other, 0, "Connected").unwrap();
    refused(&here, &of_a);
    assert_eq!(here.holds().unwrap().follows.unwrap(), other);
    // One that does not even fit says no more than that: whoever is told of a gap downloads the budget.
    let gone = here.accept(&of_a, &log(&there, 0)[..1], None).unwrap_err();
    assert!(matches!(gone, StoreError::NotFollowed), "{gone:?}");

    let of_b = joined(&here);
    here.leave_main("Disconnected").unwrap();
    refused(&here, &of_b);
    assign(&here, false).unwrap();
}

/// Has the file refuse something, for the next that is written.
fn refuse(here: &Commands, what: &str) {
    let cut = format!("CREATE TEMP TRIGGER cut BEFORE INSERT ON applications {what}; END");
    here.store().connection().execute_batch(&cut).unwrap();
}

fn refuse_no_more(here: &Commands) {
    let again = "DROP TRIGGER cut";
    here.store().connection().execute_batch(again).unwrap();
}

/// R10: those that come together are written together. Everybody reads all of them at once, and is told of
/// one after the other.
#[test]
fn changes_that_come_together_are_seen_at_once_and_told_in_their_order() {
    let (_folder, here, there) = two();
    let here = Arc::new(here);
    here.follow_main(&follows(&here), 0, "Connected").unwrap();
    let before = here.budget().version;
    let many = TOGETHER as u64 + 5;
    for _ in 0..many {
        assign(&there, false).unwrap();
    }
    let told = Arc::new(Mutex::new(Vec::new()));
    let (hears, reads) = (Arc::clone(&told), Arc::downgrade(&here));
    here.follow(move |change| {
        let now = reads.upgrade().unwrap().budget().version;
        hears.lock().unwrap().push((change.version, now));
    });
    here.accept(&joined(&here), &log(&there, before), Some(NOW))
        .unwrap();
    let last = before + many;
    // It is more than what goes together at most.
    let first = before + TOGETHER as u64;
    let seen = |version| if version > first { last } else { first };
    let expected: Vec<_> = (before + 1..=last).map(|one| (one, seen(one))).collect();
    assert_eq!(*told.lock().unwrap(), expected);
    assert_eq!(json!(log(&here, 0)), json!(log(&there, 0)));
    assert_eq!(here.check().unwrap(), Vec::<String>::new());
}

/// R10: one that does not follow, or that cannot be written, leaves those before it and nothing of its own.
/// What did not get to the disk at all is no part of the budget, and nobody hears of it.
#[test]
fn only_what_is_on_the_disk_is_seen_and_told() {
    let (_folder, here, there) = two();
    here.follow_main(&follows(&here), 0, "Connected").unwrap();
    let before = here.budget().version;
    for _ in 0..5 {
        assign(&there, false).unwrap();
    }
    let all = log(&there, before);
    let told = Arc::new(Mutex::new(Vec::new()));
    let hears = Arc::clone(&told);
    here.follow(move |change| hears.lock().unwrap().push(change.version));
    let is_at = |version: u64| {
        assert_eq!(here.budget().version, version);
        assert_eq!(log(&here, 0).len() as u64, version, "in the file");
        let expected: Vec<_> = (before + 1..=version).collect();
        assert_eq!(*told.lock().unwrap(), expected);
        assert_eq!(here.check().unwrap(), Vec::<String>::new());
    };

    // SQLite goes back by itself, as on a full disk.
    let third = before + 3;
    refuse(
        &here,
        &format!("WHEN new.version = {third} BEGIN SELECT RAISE(ROLLBACK, 'no room')"),
    );
    let failed = here.accept(&joined(&here), &all, Some(NOW)).unwrap_err();
    assert!(failed.to_string().contains("no room"), "{failed}");
    is_at(before);
    let known = here.machine().follows().unwrap().unwrap().last.unwrap();
    assert_eq!(known.version, before + 5, "R10: queue.db knows it first");
    refuse_no_more(&here);

    refuse(
        &here,
        &format!("WHEN new.version = {third} BEGIN SELECT RAISE(ABORT, 'cut')"),
    );
    let failed = here.accept(&joined(&here), &all, Some(NOW)).unwrap_err();
    assert!(failed.to_string().contains("cut"), "{failed}");
    is_at(before + 2);
    refuse_no_more(&here);

    let gap = [all[2].clone(), all[4].clone()];
    let failed = here.accept(&joined(&here), &gap, Some(NOW)).unwrap_err();
    assert!(matches!(failed, StoreError::NotNext { .. }), "{failed}");
    is_at(before + 3);
    assert_eq!(here.holds().unwrap().synced_at, None, "it never had all");
    here.accept(&joined(&here), &all[3..], Some(NOW)).unwrap();
    is_at(before + 5);
    assert_eq!(here.holds().unwrap().synced_at, Some(NOW));
}

/// It is compared before, and nobody holds up a write for that.
#[test]
fn a_change_since_the_comparison_keeps_a_machine_from_following() {
    let (_folder, here, _) = two();
    let compared = follows(&here);
    assign(&here, false).unwrap();
    assert!(!here.follow_main(&compared, 0, "Connected").unwrap());
    assert!(!here.is_copy());
    assert_eq!(here.holds().unwrap().follows, None);
    assign(&here, false).unwrap();
}

#[test]
fn a_copy_that_leaves_goes_on_by_itself() {
    let (_folder, here, _) = two();
    here.follow_main(&follows(&here), 3, "Connected").unwrap();
    assert_eq!(here.holds().unwrap().standing.seen, 3);
    here.clock().set("2027-02-10".parse().unwrap(), 9, 0);
    let before = here.budget().version;
    here.new_day().unwrap();
    assert_eq!(here.budget().version, before, "the main server does that");
    here.leave_main("Disconnected").unwrap();
    assert!(!here.is_copy());
    assert_eq!(here.holds().unwrap().follows, None);
    here.new_day().unwrap();
    assert!(here.budget().version > before, "the interest is due");
    assign(&here, false).unwrap();
}

/// `queue.db` says that it is no copy, and `kanz.db` cannot take the count. Memory goes by what
/// `queue.db` says.
#[test]
fn a_copy_that_leaves_is_none_though_the_rest_fails() {
    let (_folder, here, _) = two();
    here.follow_main(&follows(&here), 3, "Connected").unwrap();
    let full = "CREATE TEMP TRIGGER no_room BEFORE UPDATE ON budget
                BEGIN SELECT RAISE(ABORT, 'no room'); END";
    here.store().connection().execute_batch(full).unwrap();
    let failed = here.leave_main("Disconnected").unwrap_err();
    assert!(failed.message.contains("no room"), "{failed:?}");
    assert!(!here.is_copy());
    let again = "DROP TRIGGER no_room";
    here.store().connection().execute_batch(again).unwrap();
    assign(&here, false).unwrap();
    // The next start gives both files the count.
    let path = here.path().to_owned();
    drop(here);
    let here = open(&path);
    assert_eq!(here.store().replaced(), 3);
}

/// R41: which of two main servers stops, by what the old one heard of before it was one again.
#[test]
fn the_one_that_a_person_made_the_main_server_last_stays() {
    let (_folder, here, there) = two();
    here.follow_main(&follows(&here), 0, "Connected").unwrap();
    let hello = there.hello(&CopySays::default(), None, || ()).unwrap();
    let join = joined(&here);
    let named = here.machine().main_is_named(&join, &hello.name);
    named.unwrap();
    here.take_over(0, "Became the main server").unwrap();
    let count = || here.standing().unwrap().count();
    let says = |replaced, heard, name: &str| {
        let hello = Hello {
            replaced,
            heard,
            name: name.to_owned(),
            ..hello.clone()
        };
        let told = here.whom_to_tell().unwrap().unwrap();
        here.old_main_said(&told, &hello).unwrap()
    };
    let old = &*hello.name;
    for (replaced, heard, name, means) in [
        (0, Some(0), old, Heard::NotYet),
        (9_000, Some(0), old, Heard::NotYet),
        // Nobody can know what whoever made it the main server knew of.
        (1, None, old, Heard::Two),
        (4, None, old, Heard::Two),
        // It joined this one, and left again.
        (1, Some(1), old, Heard::Two),
        (1, Some(0), "another", Heard::Two),
        (4, Some(0), "another", Heard::Two),
    ] {
        let about = format!("{replaced} {heard:?} {name}");
        assert_eq!(says(replaced, heard, name), means, "{about}");
        assert_eq!(count(), 1, "{about}");
        assert!(assign(&here, false).is_ok(), "{about}");
    }
    assert_eq!(says(1, Some(0), old), Heard::Raised);
    assert_eq!(count(), 2);
    assert_eq!(says(5, Some(1), old), Heard::Raised);
    assert_eq!(count(), 6);
    assert_eq!(says(7, Some(6), "another"), Heard::Stopped);
    assert_eq!(assign(&here, false).unwrap_err().code, Code::Replaced);
    assert_eq!(here.whom_to_tell().unwrap(), None);
}

/// R10: `queue.db` has the version first. The other way round, a file that is lost a moment later was
/// at a version that nothing knows of.
#[test]
fn the_version_is_in_the_file_of_the_machine_before_the_budget_has_it() {
    let (_folder, here, there) = two();
    here.follow_main(&follows(&here), 0, "Connected").unwrap();
    let before = here.budget().version;
    assign(&there, false).unwrap();
    assign(&there, false).unwrap();
    let new = log(&there, before);
    let cut = "CREATE TEMP TRIGGER cut BEFORE INSERT ON applications
               BEGIN SELECT RAISE(ABORT, 'cut'); END";
    here.store().connection().execute_batch(cut).unwrap();
    assert!(here.accept(&joined(&here), &new, None).is_err());
    assert_eq!(here.holds().unwrap().last.unwrap().version, before);
    let known = here.machine().follows().unwrap().unwrap().last.unwrap();
    assert_eq!(known.version, before + 2);
    let again = "DROP TRIGGER cut";
    here.store().connection().execute_batch(again).unwrap();
    here.accept(&joined(&here), &new, None).unwrap();
    assert_eq!(here.holds().unwrap().last, Some(known));
}

/// R5: the main server makes them, of the same budget.
#[test]
fn a_copy_makes_no_backup_of_the_day() {
    let (_folder, here, _) = two();
    let backups = here.path().with_file_name("backups");
    here.follow_main(&follows(&here), 0, "Connected").unwrap();
    here.daily().unwrap();
    assert!(!backups.exists());
    here.leave_main("Disconnected").unwrap();
    here.daily().unwrap();
    assert!(backups.join("kanz-2026-12-15.db").exists());
}

/// Two files of one machine: what is asked of the machine while one is served counts for the other one
/// too, once it has looked.
#[test]
fn a_budget_that_was_opened_before_learns_what_the_machine_became() {
    let (folder, here, _) = two();
    let path = folder.path().join("here/other.db");
    kanz_store::copy_file(here.path(), &path).unwrap();
    let other = open(&path);
    here.follow_main(&follows(&here), 0, "Connected").unwrap();
    assert!(!other.is_copy());
    other.read_machine().unwrap();
    assert!(other.is_copy());
}

/// It looked at the interest of the day before it was a copy. What the log brought since may make some
/// due on that day.
#[test]
fn the_interest_is_looked_at_again_once_a_copy_left() {
    let (_folder, here, there) = two();
    for one in [&here, &there] {
        one.clock().set("2027-02-10".parse().unwrap(), 9, 0);
    }
    let before = here.budget().version;
    there.new_day().unwrap();
    let brought = there.budget().version;
    assert!(brought > before);
    // A loan that began last month, which the main server has not looked at yet.
    let loan = json!({
        "action": "add", "what": "account", "name": "Bike", "balance": 1000,
        "loan": {"kind": "interest", "rate": 6},
    });
    there.clock().set("2027-01-10".parse().unwrap(), 9, 0);
    there.call("manage_setup", loan, Caller::OWNER).unwrap();
    let all = log(&there, before);
    let (interest, loan) = all.split_at(usize::try_from(brought - before).unwrap());
    assert_eq!(loan.len(), 1);

    let join = |here: &Commands| here.follow_main(&follows(here), 0, "Connected").unwrap();
    assert!(join(&here));
    here.accept(&joined(&here), interest, None).unwrap();
    here.leave_main("Disconnected").unwrap();
    here.new_day().unwrap();
    assert_eq!(here.budget().version, brought, "nothing is due");
    assert!(join(&here));
    here.accept(&joined(&here), loan, None).unwrap();
    here.leave_main("Disconnected").unwrap();
    here.new_day().unwrap();
    assert_eq!(here.budget().version, brought + 2, "it is due again");
}

#[test]
fn it_says_how_much_there_is_before_it_goes() {
    let (_folder, here, _) = two();
    assign(&here, false).unwrap();
    let Contents {
        accounts,
        changes,
        changed,
        waiting,
    } = here.contents().unwrap();
    assert_eq!((waiting.queued, waiting.conflicts), (0, 0));
    assert_eq!(accounts, here.budget().accounts().len());
    // One that was taken back is one change, and was written twice.
    let all: BTreeSet<_> = log(&here, 0).iter().map(|one| one.change.id).collect();
    assert_eq!(changes, i64::try_from(all.len()).unwrap());
    assert_eq!(changed.unwrap().text, "today at 09:12");
}

/// R52: nothing makes an empty budget where one was lost, and everyone hears why there is none.
#[test]
fn a_copy_without_its_budget_answers_that_it_has_none() {
    let (_folder, here, _) = two();
    here.follow_main(&follows(&here), 0, "Connected").unwrap();
    let last = here.holds().unwrap().last;
    let path = here.path().to_owned();
    drop(here);
    std::fs::remove_file(&path).unwrap();
    let here = open(&path);
    assert!(!here.has_a_budget() && here.is_copy() && !path.exists());
    let holds = here.holds().unwrap();
    assert!(!holds.is_here && !holds.is_started);
    assert_eq!(holds.last, last, "it is in queue.db");
    let says = |next: &str| {
        for name in ["get_overview", "list_changes", "assign", "undo"] {
            let input = match name {
                "assign" => json!({"category": "Groceries", "add": 1}),
                _ => json!({}),
            };
            let refused = here.call(name, input, Caller::OWNER).unwrap_err();
            assert_eq!(refused.code, Code::NoBudget, "{name}");
            assert_eq!(refused.message, "The budget is not on this computer yet.");
            assert_eq!(refused.next.as_deref(), Some(next), "{name}");
        }
        assert_eq!(here.check().unwrap_err().code, Code::NoBudget);
        assert_eq!(here.contents().unwrap_err().code, Code::NoBudget);
        assert!(here.start().is_err());
    };
    says("It comes by itself once the main server answers.");
    here.waits_for(Some("Update Kanz on this computer."));
    says("Update Kanz on this computer.");
    assert!(here.new_day().is_ok());
}

/// What belongs to the machine is here all the same, such as the number of an app to cut off.
#[test]
fn a_copy_without_its_budget_says_what_the_machine_has() {
    let (_folder, here, _) = two();
    let script = here.connect("Script", "token").unwrap();
    here.follow_main(&follows(&here), 0, "Connected").unwrap();
    let path = here.path().to_owned();
    drop(here);
    std::fs::remove_file(&path).unwrap();
    let here = open(&path);
    let status = |here: &Commands| ask_admin(here, "get_status", json!({}));
    let says = status(&here);
    assert_eq!(says["connections"][0]["name"], "Script", "{says}");
    for (field, expected) in [("bytes", 0), ("file_version", 0), ("changes", 0)] {
        assert_eq!(says[field], expected, "{field}");
    }
    assert_eq!(says["last_change"], Value::Null);
    let revoke = json!({"connection": script.id});
    ask_admin(&here, "revoke_connection", revoke);
    assert!(status(&here)["connections"][0]["revoked"] != Value::Null);
}

/// Every page of a budget in turn, as a disk loses them. Runs `look` with each on a machine of its own
/// that is as `folder` was.
fn each_page_damaged(folder: &Path, look: impl Fn(&Path, usize) + Sync) {
    let [budget, queue] =
        ["kanz.db", "queue.db"].map(|name| std::fs::read(folder.join(name)).unwrap());
    let size = usize::from(u16::from_be_bytes([budget[16], budget[17]]));
    let pages = budget.len() / size;
    assert!(pages > 100, "{pages}");
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let own = tempfile::tempdir().unwrap();
                loop {
                    let page = next.fetch_add(1, Ordering::Relaxed);
                    if page >= pages {
                        return;
                    }
                    for one in std::fs::read_dir(own.path()).unwrap() {
                        let path = one.unwrap().path();
                        if path.is_file() {
                            std::fs::remove_file(path).unwrap();
                        }
                    }
                    let mut damaged = budget.clone();
                    damaged[page * size..][..size].fill(0xa5);
                    std::fs::write(own.path().join("kanz.db"), damaged).unwrap();
                    std::fs::write(own.path().join("queue.db"), &queue).unwrap();
                    look(&own.path().join("kanz.db"), page + 1);
                }
            });
        }
    });
}

fn try_to_open(path: &Path) -> Result<Commands, Problem> {
    Commands::open(path, Clock::fixed(TimeZone::UTC, NOW), Limits::default())
}

/// R4: the main server has the right one, so a copy opens whatever is wrong with its file. Without a
/// budget it asks for it again.
#[test]
fn a_copy_opens_whichever_page_of_its_budget_is_damaged() {
    let (folder, here, _) = two();
    here.follow_main(&follows(&here), 0, "Connected").unwrap();
    let budget = here.budget();
    drop(here);
    let without = AtomicUsize::new(0);
    each_page_damaged(&folder.path().join("here"), |path, page| {
        let here = try_to_open(path).unwrap_or_else(|why| panic!("page {page}: {why:?}"));
        assert!(here.is_copy());
        if here.has_a_budget() {
            assert_eq!(here.budget(), budget, "page {page}");
        } else {
            without.fetch_add(1, Ordering::Relaxed);
            assert_eq!(here.holds().unwrap().last.unwrap().version, budget.version);
        }
    });
    assert!(without.into_inner() > 20);
}

/// R4: the same while it is served. Every page counts, also one that no start would read.
#[test]
fn whichever_page_is_damaged_the_file_cannot_be_read() {
    let (folder, here, _) = two();
    let path = here.path().to_owned();
    drop(here);
    assert!(can_be_read(&path).unwrap());
    each_page_damaged(&folder.path().join("here"), |path, page| {
        assert!(!can_be_read(path).unwrap(), "page {page}");
    });
}

/// Writes over a part of a file that others have open. `at` is when it says that it was written.
fn overwrite(path: &Path, from: u64, length: usize, at: Option<SystemTime>) {
    let mut file = OpenOptions::new().write(true).open(path).unwrap();
    file.seek(SeekFrom::Start(from)).unwrap();
    file.write_all(&vec![0xa5; length]).unwrap();
    if let Some(at) = at {
        file.set_modified(at).unwrap();
    }
}

/// R4: a copy goes on as one whose budget is not here, with the version that `queue.db` knows. A main
/// server has no other file to get, and says what is wrong. Both also when the disk does not say that
/// the file was written. When it does, nobody reads there first.
#[test]
fn a_budget_that_is_damaged_while_it_is_served_is_not_here() {
    for is_told in [true, false] {
        let (_folder, here, there) = two();
        here.follow_main(&follows(&here), 0, "Connected").unwrap();
        let before = here.holds().unwrap();
        assert!(before.is_here);
        for commands in [&here, &there] {
            let file = std::fs::metadata(commands.path()).unwrap();
            let length = usize::try_from(file.len()).unwrap();
            let at = (!is_told).then(|| file.modified().unwrap());
            overwrite(commands.path(), 0, length, at);
        }
        for _ in 0..2 {
            let now = here.holds().unwrap();
            assert!(!now.is_here, "{is_told}");
            assert_eq!(now.last, before.last);
            assert_eq!(now.joined, before.joined);
            let read = here.contents().unwrap_err();
            assert_eq!(read.code == Code::NoBudget, is_told, "{read}");
        }
        let problem = there.holds().unwrap_err();
        assert_eq!(problem.code == Code::NoBudget, is_told, "{problem}");
        assert_eq!(problem.message.contains("malformed"), !is_told, "{problem}");
    }
}

/// A disk that loses something does not say so, and the file looks as if nobody had touched it. A copy
/// finds out when somebody reads there.
#[test]
fn a_read_that_fails_has_the_file_looked_at_again() {
    let (_folder, here, _) = two();
    here.follow_main(&follows(&here), 0, "Connected").unwrap();
    assert!(here.holds().unwrap().is_here);
    let file = open_reader(here.path()).unwrap();
    let page = "SELECT rootpage FROM sqlite_schema WHERE name = 'transactions'";
    let page: u32 = file.query_row(page, [], |row| row.get(0)).unwrap();
    let size: u32 = file
        .pragma_query_value(None, "page_size", |row| row.get(0))
        .unwrap();
    drop(file);
    let at = std::fs::metadata(here.path()).unwrap().modified().unwrap();
    let from = u64::from(page - 1) * u64::from(size);
    let length = usize::try_from(size).unwrap();
    overwrite(here.path(), from, length, Some(at));
    assert!(here.holds().unwrap().is_here, "nobody has read it yet");

    let find = json!({"text": "central"});
    let problem = here
        .call("find_transactions", find, Caller::OWNER)
        .unwrap_err();
    assert_eq!(problem.code, Code::Internal, "{problem}");
    assert!(!here.holds().unwrap().is_here);
}

/// Whether it is the fault of the file here that a change could not be written. A file that can be read
/// and says something else than its log is no better than one that cannot, for as long as it is there.
#[test]
fn a_change_that_does_not_fit_is_the_fault_of_a_file_that_is_wrong_by_itself() {
    let (_folder, here, _) = two();
    here.follow_main(&follows(&here), 0, "Connected").unwrap();
    let misfit = StoreError::NotNext { after: 1, came: 3 };
    assert!(!here.is_to_blame_for(&misfit));
    assert!(here.holds().unwrap().is_here);

    let file = Connection::open(here.path()).unwrap();
    let change =
        "UPDATE transactions SET title = 'Marché' WHERE id = (SELECT max(id) FROM transactions)";
    assert_eq!(file.execute(change, []).unwrap(), 1);
    drop(file);
    assert!(here.is_to_blame_for(&misfit));
    for _ in 0..2 {
        assert!(!here.holds().unwrap().is_here);
    }
}

/// A read that failed once is none of the main server's doing, also when the next one goes through.
#[test]
fn a_change_that_met_a_bad_read_is_the_fault_of_the_file_here() {
    let (_folder, here, _) = two();
    here.follow_main(&follows(&here), 0, "Connected").unwrap();
    let malformed = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT);
    let malformed = StoreError::Sql(rusqlite::Error::SqliteFailure(malformed, None));
    assert!(here.is_to_blame_for(&malformed));
    assert!(!here.holds().unwrap().is_here);
}

/// The budget of a main server is nowhere else. It says what is wrong, and never goes on without one
/// or with an empty one.
#[test]
fn a_main_server_never_goes_on_without_a_budget_that_is_damaged() {
    let (folder, here, _) = two();
    let budget = here.budget();
    drop(here);
    let refused = AtomicUsize::new(0);
    each_page_damaged(
        &folder.path().join("here"),
        |path, page| match try_to_open(path) {
            Ok(here) => {
                assert!(here.has_a_budget() && !here.is_copy(), "page {page}");
                assert_eq!(here.budget(), budget, "page {page}");
            }
            Err(why) => {
                refused.fetch_add(1, Ordering::Relaxed);
                assert_eq!(why.code, Code::Internal, "page {page}");
            }
        },
    );
    assert!(refused.into_inner() > 20);
}

/// Whoever replaces the file opens it again as it was, with the same clock.
#[test]
fn a_budget_is_closed_and_opened_again() {
    let (_folder, here, _) = two();
    let path = here.path().to_owned();
    let (version, clock) = (here.budget().version, here.clock().now());
    let closed = here.close();
    let away = path.with_extension("away");
    std::fs::rename(&path, &away).unwrap();
    std::fs::write(&path, "This is no budget.").unwrap();
    let Err(failed) = closed.open() else {
        panic!("it was opened");
    };
    let Unopened { again, .. } = *failed;
    std::fs::rename(&away, &path).unwrap();
    let here = again.open().unwrap();
    assert_eq!(here.budget().version, version);
    assert_eq!(here.clock().now(), clock);
}

/// The budget, what belongs to the machine and the day of the interest have a lock each. Everything
/// that takes more than one of them does so in one order.
#[test]
fn nobody_waits_for_ever_while_a_machine_joins_and_leaves() {
    let (_folder, here, _) = two();
    let here = Arc::new(here);
    let (done, all_done) = mpsc::channel();
    let work: [fn(&Commands); 5] = [
        |here| {
            if here.follow_main(&follows(here), 0, "Connected").unwrap() {
                here.leave_main("Disconnected").unwrap();
            }
        },
        |here| here.new_day().unwrap(),
        |here| drop(assign(here, false)),
        |here| drop(here.holds().unwrap()),
        |here| drop(here.contents().unwrap()),
    ];
    for one in work {
        let (here, done) = (Arc::clone(&here), done.clone());
        thread::spawn(move || {
            (0..150).for_each(|_| one(&here));
            done.send(()).unwrap();
        });
    }
    for _ in work {
        let waits = all_done.recv_timeout(Duration::from_secs(60));
        waits.expect("two of them wait for each other");
    }
    assert!(here.check().unwrap().is_empty());
}
