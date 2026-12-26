//! `kanz.db` of a machine is damaged while Kanz has it open (R4). A copy gets it again from its main
//! server, and says nothing wrong of that one.

use std::io::Write;
use std::path::Path;
use std::thread;
use std::time::Duration;

use kanz_relay::{Does, Rule};
use kanz_store::can_be_read;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::cuts::asked_for;
use crate::pc::{Pc, until};
use crate::trouble::revoke_all;
use crate::writing::{ASSIGN, has_a_late_log, rows, times, two, with_key};

const FILE: &str = "/v1/copy/file";

/// What the disk made of it.
const SPOILT: u8 = 0x55;

/// Nothing of the file can be read any more. It stays as long as it was, under its name.
pub fn spoil(path: &Path) {
    let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    let length = usize::try_from(file.metadata().unwrap().len()).unwrap();
    file.write_all(&vec![SPOILT; length]).unwrap();
}

/// The same for all that there is of one of the files of a computer: also what was written to it last, and what
/// SQLite has in its memory. It reads a file again when another program wrote to it.
pub fn spoil_all(pc: &Pc, name: &str) {
    let another = Connection::open(pc.file(name)).unwrap();
    let writes = "CREATE TABLE another (one); DROP TABLE another";
    another.execute_batch(writes).unwrap();
    for name in [name.to_owned(), format!("{name}-wal")] {
        let path = pc.file(&name);
        if path.exists() {
            spoil(&path);
        }
    }
}

/// Waits until the copy has its budget again. `/v1/sync` answers the whole time, and never says that
/// anything needs a person.
fn comes_again(copy: &Pc, main: &Pc) {
    let version = main.version();
    until("the budget is here again", || {
        let sync = copy.sync();
        assert_ne!(sync["state"], "needs_attention", "{sync}");
        sync["state"] == "connected"
            && copy.version() == version
            && can_be_read(&copy.budget()).unwrap()
    });
    copy.is_like(main);
}

/// Has it sync now, and waits for the end of that. The answer comes after 10 seconds at most, and on a busy
/// computer the budget may still be on its way then.
fn syncs_now(copy: &Pc) -> Value {
    let mut sync = copy.sync_now();
    until("it has synced", || {
        let is_done = sync["state"] != "syncing";
        if !is_done {
            sync = copy.sync();
        }
        is_done
    });
    sync
}

/// Also when no change comes. The changes that the log brought before are in `kanz.db-wal`, which is
/// whole, so what is asked of the file most may still be read.
#[test]
fn a_budget_that_is_damaged_while_it_is_served_comes_again() {
    for changes in [0, 3] {
        let (main, copy) = (Pc::with_another(), Pc::empty());
        let relay = copy.follow(&main);
        for add in 1..=changes {
            main.assign(add);
        }
        copy.gets_all_of(&main);
        spoil(&copy.budget());
        comes_again(&copy, &main);
        assert_eq!(asked_for(&relay, FILE), 2, "{changes}");

        // The damaged one is kept, as at a start.
        let kept = copy.names("backups");
        let is_spoilt = |name: &String| {
            let kept = std::fs::read(copy.file(&format!("backups/{name}"))).unwrap();
            name.ends_with(".db") && kept.iter().filter(|byte| **byte == SPOILT).count() > 10_000
        };
        assert!(kept.iter().any(is_spoilt), "{kept:?}");
        main.assign(9);
        copy.gets_all_of(&main);
        copy.is_like(&main);
        assert_eq!(asked_for(&relay, FILE), 2, "{changes}");
    }
}

/// The change comes before anybody looked at the file. The main server has nothing to do with it, also
/// when the file came from there a moment ago.
#[test]
fn a_change_that_a_damaged_file_cannot_take_is_no_fault_of_the_main_server() {
    // It can be read, and has something else than what the log brought.
    fn change(path: &Path) {
        let file = Connection::open(path).unwrap();
        let change = "UPDATE transactions SET title = 'Marché' WHERE title = 'Market'";
        assert_eq!(file.execute(change, []).unwrap(), 1);
    }
    let ways = [("spoilt", spoil as fn(&Path)), ("changed", change)];
    for (name, damages) in ways {
        for is_fresh in [true, false] {
            let (main, copy) = (Pc::with_another(), Pc::empty());
            let bought = json!({
                "amount": 1, "title": "Market", "category": "Groceries", "account": "Cash"
            });
            assert_eq!(main.ask("POST", "/v1/transactions", &bought).0, 200);
            let relay = copy.follow(&main);
            if !is_fresh {
                main.assign(1);
                copy.gets_all_of(&main);
            }
            let events = copy.events();
            damages(&copy.budget());
            let found = main.get("/v1/transactions?text=Market");
            let path = format!("/v1/transactions/{}", found["transactions"][0]["id"]);
            let (status, answer) = main.ask("DELETE", &path, &Value::Null);
            assert_eq!(status, 200, "{answer}");
            comes_again(&copy, &main);
            assert_eq!(asked_for(&relay, FILE), 2, "{name}, {is_fresh}");
            // The stream ends when the file is replaced.
            for (event, told) in events {
                assert_ne!(told["state"], "needs_attention", "{event}: {told}");
            }
        }
    }
}

/// A bad disk. The main server makes the whole budget for each one that asks.
#[test]
fn a_file_that_is_damaged_again_and_again_waits_for_a_person() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    spoil(&copy.budget());
    comes_again(&copy, &main);
    let mut files = 2;
    for add in 1..=3 {
        // It could be written meanwhile.
        main.assign(add);
        copy.gets_all_of(&main);
        spoil(&copy.budget());
        until("it is unable", || copy.state() == "needs_attention unable");
        let sync = copy.sync();
        assert_eq!(sync["text"], "This computer cannot write the budget");
        let next = sync["next"].as_str().unwrap();
        assert!(
            next.contains("that the disk works. Then sync now."),
            "{next}"
        );
        main.assign(add + 10);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(asked_for(&relay, FILE), files);

        // One for each time that somebody asks.
        assert_eq!(syncs_now(&copy)["state"], "connected");
        files += 1;
        assert_eq!(asked_for(&relay, FILE), files);
        copy.is_like(&main);
    }
}

/// What was before the join counts for nothing. It may be with another main server.
#[test]
fn a_budget_that_is_damaged_after_a_new_join_comes_again() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let _before = copy.follow(&main);
    spoil(&copy.budget());
    comes_again(&copy, &main);
    let (status, answer) = copy.ask("DELETE", "/v1/sync/main", &Value::Null);
    assert_eq!(status, 200, "{answer}");
    let relay = copy.follow(&main);
    let files = asked_for(&relay, FILE);
    spoil(&copy.budget());
    comes_again(&copy, &main);
    assert_eq!(asked_for(&relay, FILE), files + 1);
}

/// Somebody asks before the copy looked by itself. It is answered once the budget is here again.
#[test]
fn sync_now_gets_a_budget_that_was_damaged_just_now() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    for files in 2..=4 {
        spoil(&copy.budget());
        let sync = syncs_now(&copy);
        assert_eq!(sync["state"], "connected", "{sync}");
        assert!(can_be_read(&copy.budget()).unwrap());
        assert_eq!(asked_for(&relay, FILE), files);
        copy.is_like(&main);
    }
}

/// Nobody answers, so the copy says that, and gets the budget with the next hello.
#[test]
fn a_budget_that_is_damaged_while_it_is_offline_comes_once_the_main_server_answers() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    relay.close();
    until("it is offline", || copy.state() == "offline");
    spoil(&copy.budget());
    assert_eq!(copy.state(), "offline");
    // It would be a main server without a budget.
    let (status, answer) = copy.ask("DELETE", "/v1/sync/main", &Value::Null);
    assert_eq!((status, &answer["code"]), (503, &json!("no_budget")));
    main.assign(5);
    relay.open();
    comes_again(&copy, &main);
    assert_eq!(asked_for(&relay, FILE), 2);

    // That was the one of today.
    spoil(&copy.budget());
    until("it is unable", || copy.state() == "needs_attention unable");
    assert_eq!(asked_for(&relay, FILE), 2);
}

/// Somebody removed it. What is written to it would be gone with the next start.
#[test]
fn a_budget_that_is_gone_while_it_is_served_comes_again() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    std::fs::remove_file(copy.budget()).unwrap();
    until("there is one again", || copy.budget().exists());
    comes_again(&copy, &main);
    assert_eq!(asked_for(&relay, FILE), 2);
}

/// The other way round: the file here is what came, and what the main server says next does not fit it.
#[test]
fn a_change_that_does_not_fit_what_came_is_the_fault_of_the_main_server() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    relay.close();
    main.assign(5);
    let file = Connection::open(main.budget()).unwrap();
    let moved = "UPDATE application_rows SET before = after
         WHERE version = (SELECT max(version) FROM applications)";
    assert!(file.execute(moved, []).unwrap() > 0);
    drop(file);
    relay.open();
    until("it is damaged", || copy.sync_now()["reason"] == "damaged");
    assert_eq!(asked_for(&relay, FILE), 1);
    copy.adds_up();
}

/// There is no other one to get. It says what is wrong, and keeps what it has. The disk does not say
/// that anybody wrote there.
#[test]
fn a_main_server_with_a_damaged_file_says_so() {
    let damaged = |wait| {
        let main = Pc::with_the_sample();
        std::thread::sleep(Duration::from_millis(wait));
        let written = std::fs::metadata(main.budget()).unwrap();
        spoil(&main.budget());
        let file = std::fs::File::options().write(true).open(main.budget());
        file.unwrap()
            .set_modified(written.modified().unwrap())
            .unwrap();
        let answer = main.ask("GET", "/v1/sync", &Value::Null);
        (main, answer)
    };
    // Kanz looks at the disk as it starts and every 2 seconds. When that comes in between, it is somebody who
    // wrote there. So each try is at another time.
    let (main, (status, answer)) = (1..=5)
        .map(|tries| damaged(500 + 200 * tries))
        .find(|(_, (status, _))| *status != 503)
        .unwrap();
    assert_eq!((status, &answer["code"]), (500, &json!("internal")));
    let message = answer["message"].as_str().unwrap();
    assert!(message.contains("malformed"), "{message}");
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(main.ask("GET", "/v1/sync", &Value::Null).0, 500);
    let kept = main.names("backups");
    assert!(
        !kept.iter().any(|name| name.starts_with("replaced-")),
        "{kept:?}"
    );
}

/// Somebody makes a change before anybody noticed. With a key it waits, and its caller gets the answer once
/// the budget is here again. Without one it may be refused, since nobody could tell it from a second one.
#[test]
fn a_change_that_meets_a_damaged_file_waits_for_the_budget() {
    for has_key in [true, false] {
        let (main, mut copy) = (Pc::with_another(), Pc::empty());
        let relay = copy.follow(&main);
        // What SQLite read before stays in its memory. A start begins without.
        copy.stop();
        copy.start();
        copy.gets_all_of(&main);
        let version = main.version();
        let mut add = json!({"category": "Groceries", "add": 5});
        if has_key {
            add["idempotency_key"] = json!("meets");
        }
        spoil(&copy.budget());
        let (status, answer) = copy.ask("POST", "/v1/assign", &add);
        let is_made = answer["change"].is_i64();
        assert_eq!(status == 200, is_made, "{answer}");
        assert!(is_made || !has_key, "{answer}");
        comes_again(&copy, &main);
        assert_eq!(main.version(), version + u64::from(is_made));
        assert_eq!(asked_for(&relay, FILE), 2);
    }
}

/// R48: a change is on its way as the budget here is damaged and the connection is cut. The copy stays
/// `connected` with that, and the budget that comes is shown as an `offline.db`, since the change waits. It
/// goes once the change is sent, with what was made on it meanwhile, and the next one is not left in the queue.
#[test]
fn a_file_that_shows_what_waits_goes_also_when_the_budget_came_again() {
    let (main, copy, relay) = two();
    // The main server makes the file before it has the change.
    relay.set([Rule::once(ASSIGN, Does::ComesLate(Duration::from_secs(2)))]);
    let answer = thread::scope(|scope| {
        let first = scope.spawn(|| copy.ask("POST", ASSIGN, &with_key(1, "first")));
        until("it is on its way", || rows(&copy) == ["sent"]);
        spoil_all(&copy, "kanz.db");
        relay.cut();
        // On a slow computer the change can be there before the file is made. Then nothing waits.
        until("it is shown, or it is saved", || {
            copy.file("offline.db").exists() || first.is_finished()
        });
        let (status, answer) = copy.ask("POST", ASSIGN, &with_key(3, "meanwhile"));
        assert_eq!(status, 200, "{answer}");
        first.join().unwrap()
    });
    assert_eq!(answer.0, 200, "{}", answer.1);
    until("the main server has both", || {
        times(&main, "first") == 1 && times(&main, "meanwhile") == 1
    });
    comes_again(&copy, &main);
    until("nothing is shown but the budget", || {
        !copy.file("offline.db").exists()
    });
    let (status, answer) = copy.ask("POST", ASSIGN, &with_key(2, "next"));
    assert_eq!(status, 200, "{answer}");
    assert!(answer["change"].is_i64(), "{answer}");
    assert_eq!(rows(&copy), ["saved"; 3]);
    assert_eq!(asked_for(&relay, FILE), 2);
    copy.gets_all_of(&main);
    copy.is_like(&main);
}

/// R12: the main server has a change when the budget here is lost, and no new one comes by itself. The queue
/// knows the change, so its caller hears that it is queued. So does whoever asks again, also for a change
/// that was saved before.
#[test]
fn a_change_that_is_sent_is_queued_while_the_budget_here_is_lost() {
    for is_revoked in [false, true] {
        let (main, copy, relay) = two();
        if !is_revoked {
            // That was the one of today.
            spoil(&copy.budget());
            comes_again(&copy, &main);
        }
        assert_eq!(copy.ask("POST", ASSIGN, &with_key(1, "saved")).0, 200);
        has_a_late_log(&copy, &relay);
        let told = thread::scope(|scope| {
            let first = scope.spawn(|| copy.ask("POST", ASSIGN, &with_key(2, "sent")));
            until("the main server has it", || times(&main, "sent") == 1);
            if is_revoked {
                revoke_all(&main);
            }
            spoil_all(&copy, "kanz.db");
            first.join().unwrap()
        });
        let is_queued = |(status, answer): (u16, Value), add: i64| {
            assert_eq!(status, 200, "{answer}");
            let did = format!("Assigned {add}.00 to Groceries");
            assert_eq!(answer["did"], did, "{answer}");
            let (queued, change) = (&answer["queued"], &answer["change"]);
            assert_eq!((queued, change), (&json!(true), &Value::Null), "{answer}");
        };
        is_queued(told, 2);
        // Only the main server has a whole one, so what it says comes first.
        let reason = if is_revoked { "revoked" } else { "unable" };
        until(reason, || copy.sync()["reason"] == reason);
        for (add, key) in [(2, "sent"), (1, "saved")] {
            is_queued(copy.ask("POST", ASSIGN, &with_key(add, key)), add);
        }
        assert_eq!(copy.state(), format!("needs_attention {reason}"));
        relay.set([]);
        if is_revoked {
            let file = main.device_for(relay.address());
            let (status, answer) = copy.connect_with(&file, false);
            assert_eq!(status, 200, "{answer}");
        }
        assert_eq!(copy.sync_now()["state"], "connected");
        copy.is_like(&main);
        for (add, key) in [(2, "sent"), (1, "saved")] {
            let (status, answer) = copy.ask("POST", ASSIGN, &with_key(add, key));
            assert_eq!(status, 200, "{answer}");
            assert!(answer["change"].is_i64(), "{answer}");
            assert!(answer.get("queued").is_none(), "{answer}");
            assert_eq!(times(&main, key), 1);
        }
    }
}
