//! How often a copy waits for the disk, and what is so before it did (R10). Each wait is a write
//! that is whole and on the disk.

use std::thread;
use std::time::Duration;

use crate::disk::Waits;
use crate::pc::{Pc, until};
use crate::writing::two;

const QUEUE: &str = "copy/queue.db-wal";
const BUDGET: &str = "copy/kanz.db-wal";
const MAIN: &str = "main/kanz.db-wal";

fn waits_of(main: &Pc, copy: &Pc) -> Waits {
    Waits::of(&[("main", main.folder.path()), ("copy", copy.folder.path())])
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
