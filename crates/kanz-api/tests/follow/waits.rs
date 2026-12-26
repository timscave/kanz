//! How often a copy waits for the disk, and what is so before it did (R10, R12, R14). Each wait is a write
//! that is whole and on the disk.

use std::path::Path;
use std::thread;
use std::time::Duration;

use rusqlite::Connection;
use serde_json::json;

use crate::disk::{Bad, Waits};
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
        let waited = waits.so_far();
        assert_eq!(waited[..before.len()], *before, "{waited:?}");
        until("the rest is written", || waits.so_far().len() >= all.len());
        thread::sleep(Duration::from_millis(300));
        assert_eq!(waits.so_far(), all);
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
