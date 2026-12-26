//! How often a copy waits for the disk, and what is so before it did (R10, R12, R14). Each wait is a write
//! that is whole and on the disk.

use std::path::Path;
use std::thread;
use std::time::Duration;

use kanz_commands::TOGETHER;
use rusqlite::Connection;
use serde_json::json;

use crate::alone::{is_in_sync, queues};
use crate::disk::{Bad, Power, Waits};
use crate::pc::{Pc, until};
use crate::writing::{ASSIGN, asked_for, log_is_behind, rows, times, two, with_key};

const QUEUE: &str = "copy/queue.db-wal";
const BUDGET: &str = "copy/kanz.db-wal";
const MAIN: &str = "main/kanz.db-wal";

fn waits_of(main: &Pc, copy: &Pc) -> Waits {
    Waits::of(&[("main", main.folder.path()), ("copy", copy.folder.path())])
}

/// The states in the file as another program reads them now, whether something was put off or not.
fn in_the_file(folder: &Path) -> Vec<String> {
    let sql = Connection::open(folder.join("queue.db")).unwrap();
    let mut read = (sql.prepare("SELECT state FROM queue ORDER BY position")).unwrap();
    let all = read.query_map([], |row| row.get(0)).unwrap();
    all.map(Result::unwrap).collect()
}

/// R10: a copy that was away for 3 000 changes writes many of them together.
#[test]
fn a_copy_that_catches_up_waits_for_the_disk_once_for_many_changes() {
    const MANY: usize = 3000;
    let (main, mut copy) = (Pc::with_another(), Pc::empty());
    let _relay = copy.follow(&main);
    copy.stop();
    let before = main.version();
    for _ in 0..MANY {
        main.assign(1);
    }
    let waits = waits_of(&main, &copy);
    copy.start();
    copy.gets_all_of(&main);
    let waited = waits.so_far();
    assert_eq!(copy.version(), before + MANY as u64);
    let of = |file: &str| waited.iter().filter(|one| *one == file).count();
    println!("{} waits, {} for {QUEUE}", waited.len(), of(QUEUE));
    // Two for each 64 of them, and what SQLite needs to bring its log into the file now and then.
    assert!(of(QUEUE) >= MANY / 64, "all of it came by the log");
    assert!(waited.len() < MANY / 10, "{}", waited.len());
    copy.is_like(&main);
}

/// Without what comes by itself every 2 seconds: the log of a budget is put into its file and begun anew.
fn without_the_look(waited: Vec<String>) -> Vec<String> {
    let mut left: Vec<String> = Vec::new();
    let mut begins = Vec::new();
    for one in waited {
        let log = format!("{one}-wal");
        if one.ends_with("/kanz.db") {
            // The log was waited for right before the file, and is once more after it.
            let of_the_look = left.iter().rposition(|before| *before == log);
            left.remove(of_the_look.expect("the log comes first"));
            begins.push(log);
        } else if let Some(place) = begins.iter().position(|begun| *begun == one) {
            begins.remove(place);
        } else {
            left.push(one);
        }
    }
    left
}

/// Has something happen a few times, and looks at the waits until it was over and at those that come
/// `later`. Those may have begun when this looks, so one time has to be without them.
fn waits_for(main: &Pc, copy: &Pc, does: impl Fn(), before: &[&str], later: &[&str]) {
    let all = [before, later].concat();
    // SQLite makes the files beside each budget with the first change.
    does();
    for _ in 0..10 {
        // What was put off is written, and nothing is on its way.
        thread::sleep(Duration::from_millis(300));
        let waits = waits_of(main, copy);
        does();
        let so_far = || without_the_look(waits.so_far());
        let waited = so_far();
        assert_eq!(waited[..before.len()], *before, "{waited:?}");
        until("the rest is written", || so_far().len() >= all.len());
        thread::sleep(Duration::from_millis(300));
        assert_eq!(so_far(), all);
        if waited.len() == before.len() {
            return;
        }
    }
    panic!("there are always more");
}

/// #182: a new change that has its turn at once waits four times: for its row, for the main server, for the
/// version that `queue.db` knows first and for the budget. That its row is over is written later.
#[test]
fn a_change_waits_for_the_disk_four_times_before_its_answer() {
    let (main, copy, _relay) = two();
    let does = || {
        let answer = copy.assign(1);
        assert_eq!(answer["version"], main.version());
    };
    let before = [QUEUE, MAIN, QUEUE, BUDGET];
    waits_for(&main, &copy, does, &before, &[QUEUE]);
    assert!(rows(&copy).iter().all(|state| state == "saved"));
}

/// The same for one that comes long after the last. The changes are put into `kanz.db` within 2 seconds, and SQLite
/// begins the log anew after that. Nobody who makes a change waits for it.
#[test]
fn a_change_that_comes_later_waits_as_often() {
    let (main, copy, _relay) = two();
    copy.assign(1);
    for _ in 0..3 {
        main.has_put_them_in();
        copy.has_put_them_in();
        // The log is begun right after that.
        thread::sleep(Duration::from_millis(300));
        let waits = waits_of(&main, &copy);
        copy.assign(1);
        assert_eq!(waits.so_far()[..4], [QUEUE, MAIN, QUEUE, BUDGET]);
    }
}

/// R10: one change of the main server waits for nothing but its own two files, as before.
#[test]
fn a_change_on_the_main_server_waits_twice_on_the_copy() {
    let (main, copy, _relay) = two();
    let does = || {
        main.assign(1);
        copy.gets_all_of(&main);
    };
    // The moment that is noted later is the one from before: the clock of a test stands.
    waits_for(&main, &copy, does, &[MAIN, QUEUE, BUDGET], &[]);
}

/// R12: the disk has the row, and it says `sent`, before a byte of the change goes.
#[test]
fn a_change_is_sent_on_the_disk_before_its_first_byte_goes() {
    let (main, copy, relay) = two();
    // So that nothing else is written about it for a while.
    log_is_behind(&relay, &copy, Duration::from_secs(1));
    thread::sleep(Duration::from_millis(300));
    let waits = waits_of(&main, &copy);
    let slow = Bad::stands(&copy.file("queue.db-wal"));
    let answer = thread::scope(|scope| {
        let asks = scope.spawn(|| copy.ask("POST", ASSIGN, &with_key(1, "slow")));
        slow.is_waited_for(&waits);
        thread::sleep(Duration::from_millis(300));
        assert_eq!(asked_for(&relay, ASSIGN), 0, "nothing of it is on the disk");
        assert_eq!(waits.so_far(), [QUEUE]);
        drop(slow);
        until("it goes", || asked_for(&relay, ASSIGN) == 1);
        assert_eq!(in_the_file(copy.folder.path()), ["sent"]);
        asks.join().unwrap()
    });
    assert_eq!(answer.0, 200, "{}", answer.1);
    assert_eq!(
        waits.so_far()[..2],
        [QUEUE, MAIN],
        "one wait before it went"
    );
    assert_eq!(times(&main, "slow"), 1);
}

/// R13, R14: that the row is over does not get to the disk. Nobody hears of that: nothing waits, and whoever
/// asks again gets the first answer. The next start finds the change in the budget, and so does the next
/// write once the disk is well.
#[test]
fn a_row_that_is_not_written_yet_is_over_for_everybody() {
    let (main, mut copy, relay) = two();
    thread::sleep(Duration::from_millis(300));
    let queue = copy.file("queue.db-wal");
    // Its row and the version before the budget. The third is that it is over.
    let bad = Bad::fails_after(&queue, 2);
    let waits = waits_of(&main, &copy);
    let first = copy.ask("POST", ASSIGN, &with_key(1, "once"));
    assert_eq!(first.0, 200, "{}", first.1);
    assert!(first.1.get("queued").is_none(), "{}", first.1);
    until("it was tried", || waits.so_far().len() > 4);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(in_the_file(copy.folder.path()), ["sent"]);
    let sync = copy.sync();
    assert_eq!(
        (&sync["queued"], &sync["text"]),
        (&json!(0), &json!("Up to date"))
    );
    assert_eq!(copy.ask("POST", ASSIGN, &with_key(1, "once")), first);
    let other = copy.ask("POST", ASSIGN, &with_key(2, "once"));
    assert_eq!(other.1["code"], "key_reused", "{}", other.1);
    assert_eq!(asked_for(&relay, ASSIGN), 1);

    // The computer stops there.
    let folder = tempfile::tempdir().unwrap();
    for name in ["kanz.db", "kanz.db-wal", "queue.db", "queue.db-wal"] {
        std::fs::copy(copy.file(name), folder.path().join(name)).unwrap();
    }
    drop(bad);
    let again = Pc::on(folder);
    assert_eq!(in_the_file(again.folder.path()), ["saved"]);
    until("it is up to date", || again.sync()["text"] == "Up to date");
    assert_eq!(again.ask("POST", ASSIGN, &with_key(1, "once")), first);
    assert_eq!((times(&main, "once"), times(&again, "once")), (1, 1));
    drop(again);

    // This one goes on.
    copy.assign(3);
    assert_eq!(rows(&copy), ["saved", "saved"]);
    copy.assign(4);
    copy.stop();
    assert_eq!(
        in_the_file(copy.folder.path()),
        ["saved"; 3],
        "it stops with nothing put off"
    );
    copy.start();
    assert_eq!(times(&main, "once"), 1);
}

/// What the files in a folder say, before anything is made of them: how often `kanz.db` has a change, its
/// version, and the one that `queue.db` knows.
fn on_the_disk(folder: &Path, key: &str) -> (i64, u64, u64) {
    let one = |file: &str, says: &str| -> i64 {
        let sql = Connection::open(folder.join(file)).unwrap();
        sql.query_row(says, [], |row| row.get(0)).unwrap()
    };
    let has = format!("SELECT count(*) FROM applications WHERE idempotency_key LIKE '%/{key}'");
    let version = |file, says| u64::try_from(one(file, says)).unwrap();
    (
        one("kanz.db", &has),
        version("kanz.db", "SELECT max(version) FROM applications"),
        version("queue.db", "SELECT version FROM machine"),
    )
}

/// R12, R14, R15: the power goes at the moment that somebody has the answer. A change that was saved is in
/// `kanz.db`, also when nothing says yet that its row is over. One that was queued is in `queue.db`. Both are
/// there without the main server, a retry gets the same answer, and each is made once.
#[test]
fn a_change_that_was_answered_is_there_after_a_power_cut() {
    let (main, mut copy, relay) = two();
    thread::sleep(Duration::from_millis(300));
    let power = Power::of(copy.folder.path());
    // Its row and the version before the budget. That it is over never gets there.
    let bad = Bad::fails_after(&copy.file("queue.db-wal"), 2);
    let saved = copy.ask("POST", ASSIGN, &with_key(1, "saved"));
    assert_eq!(saved.0, 200, "{}", saved.1);
    assert!(saved.1.get("queued").is_none(), "{}", saved.1);
    let folder = power.goes();
    drop((power, bad));
    assert_eq!(on_the_disk(folder.path(), "saved").0, 1);
    assert_eq!(in_the_file(folder.path()), ["sent"], "this is what it took");

    copy.stop();
    relay.close();
    let mut copy = Pc::on(folder);
    until("it is offline", || copy.state() == "offline");
    assert_eq!(copy.sync()["queued"], 0);
    assert_eq!(copy.ask("POST", ASSIGN, &with_key(1, "saved")), saved);

    thread::sleep(Duration::from_millis(300));
    let power = Power::of(copy.folder.path());
    let queued = queues(&copy, "POST", ASSIGN, &with_key(2, "queued"));
    let folder = power.goes();
    drop(power);
    assert_eq!(in_the_file(folder.path()), ["saved", "queued"]);

    copy.stop();
    let copy = Pc::on(folder);
    until("it is offline", || copy.state() == "offline");
    assert_eq!(copy.sync()["queued"], 1);
    let again = copy.ask("POST", ASSIGN, &with_key(2, "queued"));
    assert_eq!(again.1["change"], queued["change"], "{}", again.1);
    is_in_sync(&main, &copy, &relay);
    for key in ["saved", "queued"] {
        assert_eq!((times(&main, key), times(&copy, key)), (1, 1), "{key}");
    }
}

/// R10: the power goes at any moment while many changes of the log are written together. All that anybody
/// could read by then is there, and `queue.db` knows of as much as `kanz.db` has, or of one part more.
#[test]
fn what_was_seen_of_the_log_is_there_after_a_power_cut() {
    let (main, mut copy, _relay) = two();
    copy.stop();
    for _ in 0..5 * TOGETHER {
        main.assign(1);
    }
    let power = Power::of(copy.folder.path());
    copy.start();
    let last = main.version();
    let mut parts = Vec::new();
    until("it has everything", || {
        let seen = copy.version();
        let folder = power.goes();
        let (_, has, knows) = on_the_disk(folder.path(), "");
        assert!(has >= seen, "somebody saw {seen}, and {has} is there");
        let most = has + TOGETHER as u64;
        assert!((has..=most).contains(&knows), "{knows} with {has}");
        if parts.last() != Some(&has) {
            parts.push(has);
        }
        seen == last
    });
    println!("the power went with {parts:?}");
    let folder = power.goes();
    drop(power);
    copy.stop();
    let copy = Pc::on(folder);
    copy.gets_all_of(&main);
    copy.is_like(&main);
}
