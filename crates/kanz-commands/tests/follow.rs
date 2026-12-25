//! A budget that only the log of a main server changes. The rules are those of
//! `docs/architecture/sync.md`.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use jiff::tz::TimeZone;
use kanz_commands::{Caller, Clock, Commands, Contents, Limits, Unopened, sample};
use kanz_ops::{Code, Problem};
use kanz_store::{Follows, Logged, MainServer, StoreError, open_reader, whole_after};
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

fn assign(commands: &Commands, dry_run: bool) -> Result<Value, Problem> {
    let input = json!({"category": "Groceries", "add": 1, "dry_run": dry_run});
    commands.call("assign", input, Caller::OWNER)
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
    here.accept(&new[..1], None).unwrap();
    assert_eq!(here.holds().unwrap().synced_at, None, "there is more");
    // One that was lost on the way, and one that came twice.
    for wrong in [&new[2..], &new[..1]] {
        let refused = here.accept(wrong, Some(NOW)).unwrap_err();
        assert!(matches!(refused, StoreError::NotNext { .. }), "{refused:?}");
    }
    here.accept(&new[1..], Some(NOW)).unwrap();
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

#[test]
fn it_says_how_much_there_is_before_it_goes() {
    let (_folder, here, _) = two();
    assign(&here, false).unwrap();
    let Contents {
        accounts,
        changes,
        changed,
    } = here.contents().unwrap();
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
