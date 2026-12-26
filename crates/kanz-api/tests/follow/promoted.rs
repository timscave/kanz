//! A copy took the place of its main server, and that one comes back (R40, R41). Which of the two stops, and
//! which other machine is left alone.

use std::time::Duration;

use kanz_commands::token_hash;
use kanz_relay::Relay;
use kanz_store::open_reader;
use kanz_sync::promote::Old;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::pc::{Pc, until};

/// Where the old main server is, as far as this one still has to tell it.
fn old_of(pc: &Pc) -> Option<String> {
    let queue = open_reader(&pc.file("queue.db")).unwrap();
    let says = "SELECT old_address FROM machine";
    queue.query_row(says, [], |row| row.get(0)).unwrap()
}

/// A main server that was lost, and its copy, which is the main server now.
fn lost() -> (Pc, Pc, Relay) {
    let (mut main, mut copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    main.stop();
    let promoted = copy.is_promoted();
    assert_eq!(promoted.old, Some(Old::NotToldYet));
    assert_eq!(copy.counts(), (1, 1));
    (main, copy, relay)
}

/// It is started again, at the address where the other one looks for it.
fn comes_back(main: &mut Pc, relay: &Relay) {
    main.start();
    relay.leads_to(main.network());
}

/// Whether a change can be made there.
fn takes_changes(pc: &Pc) -> bool {
    let assign = json!({"category": "Groceries", "add": 1});
    match pc.ask("POST", "/v1/assign", &assign) {
        (200, _) => true,
        (_, refused) => {
            assert_eq!(refused["code"], "replaced", "{refused}");
            false
        }
    }
}

/// R41: it is told for as long as it takes, whenever it comes, and stops.
#[test]
fn an_old_main_server_that_comes_back_stops() {
    let (mut main, copy, relay) = lost();
    let asked = |relay: &Relay| relay.passed().len();
    let before = asked(&relay);
    until("it was looked for again and again", || {
        asked(&relay) > before + 2
    });
    comes_back(&mut main, &relay);
    until("it stopped", || main.sync()["reason"] == "replaced");
    assert!(!takes_changes(&main));
    until("it is told nothing more", || old_of(&copy).is_none());
    assert_eq!((main.counts(), copy.counts()), ((0, 1), (1, 1)));
    assert!(takes_changes(&copy));
    assert_eq!(copy.sync()["reason"], Value::Null);
    let now = asked(&relay);
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(asked(&relay), now);
}

/// R40: it went back to a backup before it was lost, so both count the same. It is the very machine whose
/// place was taken, so the count goes up here.
#[test]
fn an_old_main_server_with_the_same_count_stops_too() {
    let (mut main, copy, relay) = lost();
    let third = Pc::empty();
    let _way = third.follow(&copy);
    main.start();
    main.restores_itself();
    assert_eq!((main.counts(), copy.counts()), ((1, 1), (1, 1)));
    relay.leads_to(main.network());
    until("it stopped", || main.sync()["reason"] == "replaced");
    until("it is told nothing more", || old_of(&copy).is_none());
    assert_eq!((main.counts(), copy.counts()), ((1, 2), (2, 2)));
    assert!(!takes_changes(&main) && takes_changes(&copy));
    // The other copies go on.
    until("the copy has the count too", || third.counts() == (2, 2));
    third.gets_all_of(&copy);
    assert_eq!(third.state(), "connected");
}

/// The address has another machine by now, which is a main server of the same budget and as new. Nobody but a
/// person can say which one stays, so neither stops, and they hear of it.
#[test]
fn another_machine_with_the_same_count_is_left_alone() {
    let (mut main, mut first, mut second) = (Pc::with_another(), Pc::empty(), Pc::empty());
    let relay = first.follow(&main);
    let _other = second.follow(&main);
    main.stop();
    first.is_promoted();
    second.is_promoted();
    // It lets the first one in, as after somebody made the devices of the lost one there again.
    let queue = open_reader(&first.file("queue.db")).unwrap();
    let token = "SELECT old_token FROM machine";
    let token: String = queue.query_row(token, [], |row| row.get(0)).unwrap();
    let device = json!({"name": "Laptop", "token_hash": token_hash(&token)});
    assert_eq!(second.ask("POST", "/v1/admin/devices", &device).0, 200);
    relay.leads_to(second.network());

    until("it is told", || {
        first.sync()["reason"] == "two_main_servers"
    });
    let sync = first.sync();
    assert_eq!(sync["role"], "main", "{sync}");
    assert_eq!(
        sync["text"],
        "Another computer is a main server of this budget too"
    );
    let next = sync["next"].as_str().unwrap();
    assert!(next.contains(&relay.address().to_string()), "{next}");
    // A stream that begins now has it too.
    assert_eq!(first.events().next(), Some(("sync".to_owned(), sync)));
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!((first.counts(), second.counts()), ((1, 1), (1, 1)));
    assert!(takes_changes(&first) && takes_changes(&second));

    // The person chooses, and it is over.
    let file = second.device_for(second.network());
    assert_eq!(first.connect_with(&file, true).0, 200);
    until("it follows", || first.state() == "connected");
    first.is_like(&second);
}

/// A copy from before names were noted cannot know whether it is the same machine.
#[test]
fn an_old_main_server_without_a_name_is_left_alone_when_it_counts_the_same() {
    let (mut main, mut copy, relay) = lost();
    copy.stop();
    let queue = Connection::open(copy.file("queue.db")).unwrap();
    queue
        .execute("UPDATE machine SET old_name = NULL", [])
        .unwrap();
    drop(queue);
    copy.start();
    let queue = Connection::open(main.file("queue.db")).unwrap();
    queue
        .execute("UPDATE machine SET replaced = 1, seen = 1", [])
        .unwrap();
    drop(queue);
    comes_back(&mut main, &relay);
    until("it is told", || copy.sync()["reason"] == "two_main_servers");
    assert_eq!((main.counts(), copy.counts()), ((1, 1), (1, 1)));
}

/// A to B and back to A: the last one that was promoted stays. Neither goes on with the address of the other.
#[test]
fn the_last_one_that_was_promoted_stays_the_main_server() {
    for joins_first in [true, false] {
        let (mut first, second, relay) = lost();
        comes_back(&mut first, &relay);
        until("it stopped", || first.sync()["reason"] == "replaced");
        let back = if joins_first {
            let back = first.follow(&second);
            assert_eq!(first.is_promoted().old, Some(Old::Stopped));
            Some(back)
        } else {
            assert_eq!(first.is_promoted().old, None);
            None
        };
        relay.leads_to(first.network());
        if let Some(back) = &back {
            back.leads_to(second.network());
        }
        let count = first.counts().0;
        assert_eq!(count, 2, "{joins_first}");
        assert!(takes_changes(&first), "{joins_first}");
        assert_eq!(old_of(&second), None, "{joins_first}");
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(first.counts(), (2, 2), "{joins_first}");
        assert!(takes_changes(&first), "{joins_first}");
        // The second one hears of it when it has to do with the first one again.
        let file = first.device_for(first.network());
        let (status, answer) = second.connect_with(&file, true);
        assert_eq!(status, 200, "{answer}");
        second.gets_all_of(&first);
        first.is_like(&second);
        assert_eq!((old_of(&first), old_of(&second)), (None, None));
    }
}

/// A machine that joined the one that took its place, and left again, goes on by itself. That one has nothing
/// to do with it any more, also when it never reached it while it was a copy.
#[test]
fn an_old_main_server_that_joined_and_left_again_goes_on() {
    let (mut main, copy, relay) = lost();
    relay.close();
    main.start();
    let _way = main.follow(&copy);
    until("it is told nothing more", || old_of(&copy).is_none());
    let left = main.ask("DELETE", "/v1/sync/main", &Value::Null);
    assert_eq!(left.0, 200, "{left:?}");
    relay.leads_to(main.network());
    relay.open();
    assert_eq!((main.counts(), copy.counts()), ((1, 1), (1, 1)));
    std::thread::sleep(Duration::from_millis(700));
    assert!(takes_changes(&main) && takes_changes(&copy));
}
