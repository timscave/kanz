//! A copy took the place of its main server, and that one comes back (R40, R41). Which of the two stops, and
//! which other machine is left alone.

use std::time::Duration;

use kanz_commands::token_hash;
use kanz_relay::{Does, Relay, Rule};
use kanz_store::open_reader;
use kanz_sync::promote::Old;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::pc::{Pc, agent, until};
use crate::trouble::revoke_all;
use crate::writing::{lose, times, with_key};

/// Where the old main server is, as far as this one still has to tell it.
fn old_of(pc: &Pc) -> Option<String> {
    let queue = open_reader(&pc.file("queue.db")).unwrap();
    let says = "SELECT old_address FROM machine";
    queue.query_row(says, [], |row| row.get(0)).unwrap()
}

/// Stops it. Its port is free then, and the server of another test may get it, so its relays lead to one
/// that none of them can have.
fn stops(main: &mut Pc, relays: &[&Relay]) {
    for relay in relays {
        relay.leads_to(([127, 0, 0, 1], 1).into());
    }
    main.stop();
}

/// A main server that was lost, and its copy, which is the main server now.
fn lost() -> (Pc, Pc, Relay) {
    let (mut main, mut copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    stops(&mut main, &[&relay]);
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

/// The main server is lost, a copy takes its place, and the old one is repaired. It becomes a copy, and each
/// change that never got away from it is in its list. What it had from the copy, whose answer was lost with
/// it, is in the budget once.
#[test]
fn what_only_the_old_main_server_had_is_in_its_list() {
    let (mut main, mut copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    // It is saved there, and nobody here hears of it.
    let key = "of the copy";
    lose(&main, &copy, &relay, &with_key(30, key), true);
    main.assign(3);
    let own = json!({"action": "add", "what": "category", "name": "Sports", "group": "Daily"});
    let (status, answer) = main.ask("POST", "/v1/setup", &own);
    assert_eq!(status, 200, "{answer}");
    let (status, answer) = main.ask(
        "POST",
        "/v1/assign",
        &json!({"category": "Sports", "add": 4}),
    );
    assert_eq!(status, 200, "{answer}");
    stops(&mut main, &[&relay]);
    copy.is_promoted();
    copy.assign(5);
    let promoted = copy.version();

    main.start();
    let file = copy.device_for(copy.network());
    let (status, answer) = main.connect_with(&file, false);
    assert_eq!(status, 200, "{answer}");
    assert!(answer["kept"].is_string(), "{answer}");
    assert_eq!(answer["sync"]["conflicts"], 2, "{answer}");
    main.is_like(&copy);
    let list = main.get("/v1/sync/conflicts");
    let all = list["conflicts"].as_array().unwrap();
    assert!(all.iter().all(|one| one["why"] == "only_here"), "{list}");
    let of = |did: &str| {
        let has = |one: &&Value| one["mine"]["did"].as_str().unwrap().contains(did);
        all.iter()
            .find(has)
            .unwrap_or_else(|| panic!("no {did}: {list}"))
    };
    let settles = |one: &Value, keep: &str| {
        let path = format!("/v1/sync/conflicts/{}", one["conflict"]);
        let (status, answer) = main.ask("POST", &path, &json!({"keep": keep}));
        assert_eq!(status, 200, "{answer}");
    };
    settles(of("Assigned 3.00"), "theirs");
    let sports = of("Sports");
    settles(sports, "mine");
    settles(&json!({"conflict": sports["with"][0]["conflict"]}), "mine");
    assert_eq!(main.sync()["conflicts"], 0);
    assert_eq!(copy.version(), promoted + 2);
    main.gets_all_of(&copy);
    main.is_like(&copy);
    assert_eq!((times(&main, key), times(&copy, key)), (1, 1));
}

/// Somebody put another file in the place of its budget before it connects. Nothing of that is taken for what only
/// this one had, and the file is as it was put there.
#[test]
fn an_old_main_server_with_another_file_does_not_connect() {
    let (mut main, mut copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    let another = main.file("another.db");
    kanz_store::copy_file(&main.file("kanz.db"), &another).unwrap();
    main.assign(3);
    stops(&mut main, &[&relay]);
    copy.is_promoted();
    copy.assign(5);

    main.start();
    let there = std::fs::read(&another).unwrap();
    std::fs::rename(&another, main.file("kanz.db")).unwrap();
    let file = copy.device_for(copy.network());
    for replace in [false, true] {
        let (status, answer) = main.connect_with(&file, replace);
        assert_eq!(
            (status, &answer["code"]),
            (503, &json!("no_budget")),
            "{answer}"
        );
    }
    assert!(std::fs::read(main.file("kanz.db")).unwrap() == there);
    main.stop();
    main.start();
    let sync = main.sync();
    assert_eq!(
        (&sync["role"], &sync["conflicts"]),
        (&json!("main"), &json!(0)),
        "{sync}"
    );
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

/// R40, R41: somebody tried two backups on the broken one, before they promoted the other one or after that. It
/// counts more, and never heard of the one that took its place. So that one goes above it, and stays.
#[test]
fn an_old_main_server_that_counts_more_stops_when_it_never_heard_of_this_one() {
    for restores_first in [true, false] {
        let (mut main, mut copy) = (Pc::with_another(), Pc::empty());
        let relay = copy.follow(&main);
        relay.close();
        let restores = |main: &mut Pc| {
            main.restores_itself();
            main.restores_itself();
        };
        if restores_first {
            restores(&mut main);
        }
        assert_eq!(copy.is_promoted().old, Some(Old::NotToldYet));
        if !restores_first {
            restores(&mut main);
        }
        assert_eq!((main.counts(), copy.counts()), ((2, 2), (1, 1)));
        assert!(takes_changes(&main) && takes_changes(&copy));
        relay.leads_to(main.network());
        relay.open();
        until("it stopped", || main.sync()["reason"] == "replaced");
        until("it is told nothing more", || old_of(&copy).is_none());
        assert_eq!((main.counts(), copy.counts()), ((2, 3), (3, 3)));
        assert!(!takes_changes(&main) && takes_changes(&copy));
        assert_eq!(copy.sync()["reason"], Value::Null);
    }
}

/// The old main server heard of the one that took its place, and stopped. After that a person made it the main
/// server again. The other one does not know it yet, since the relay is closed.
fn is_taken_back() -> (Pc, Pc, Relay) {
    let (mut main, copy, relay) = lost();
    relay.close();
    main.start();
    // It hears it from the copy, which never gets the answer.
    let queue = open_reader(&copy.file("queue.db")).unwrap();
    let says = "SELECT old_token, budget FROM machine";
    let (token, budget): (String, String) = queue
        .query_row(says, [], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap();
    let hello = agent()
        .get(format!("http://{}/v1/copy/hello", main.network()))
        .header("authorization", format!("Bearer {token}"))
        .header("kanz-budget", budget)
        .header("kanz-replaced", "1")
        .call();
    assert_eq!(hello.unwrap().status(), 200);
    assert_eq!(main.sync()["reason"], "replaced");
    assert_eq!(main.is_promoted().old, None);
    assert_eq!((main.counts(), copy.counts()), ((2, 2), (1, 1)));
    relay.leads_to(main.network());
    (main, copy, relay)
}

/// R41: a person who makes it the main server after it heard means it, so the other one stops.
#[test]
fn an_old_main_server_that_is_promoted_after_it_heard_stays() {
    let (main, copy, relay) = is_taken_back();
    relay.open();
    until("the other one stopped", || {
        copy.sync()["reason"] == "replaced"
    });
    assert_eq!((main.counts(), copy.counts()), ((2, 2), (1, 2)));
    assert!(takes_changes(&main) && !takes_changes(&copy));
}

/// The same, and `kanz promote` is the one that hears it. It says that this one stopped, and not that it goes
/// on. Whoever means it does it once more.
#[test]
fn a_promotion_that_was_taken_back_is_said() {
    let (main, mut copy, relay) = is_taken_back();
    copy.stop();
    relay.open();
    let promoted = copy.is_promoted();
    assert_eq!(promoted.old, Some(Old::TookItBack));
    let is_none = "This computer is not the main server any more.";
    assert!(promoted.did.starts_with(is_none), "{}", promoted.did);
    let [step] = &promoted.steps[..] else {
        panic!("{:?}", promoted.steps)
    };
    assert!(step.contains(&relay.address().to_string()), "{step}");
    assert_eq!((main.counts(), copy.counts()), ((2, 2), (1, 2)));
    assert!(takes_changes(&main) && !takes_changes(&copy));

    let again = copy.is_promoted();
    let is_one = "This computer is the main server now.";
    assert!(again.did.starts_with(is_one), "{}", again.did);
    assert_eq!(copy.counts(), (3, 3));
    assert!(takes_changes(&copy));
}

/// Which way a person goes out of two main servers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chooses {
    /// `kanz promote` once more, on the one that says so.
    ThisOne,
    /// This one is made a copy of the other one.
    TheOther,
    /// The other one is made a copy of this one.
    ThisOneAndConnects,
}

/// The address has another machine by now, which is a main server of the same budget. Nobody but a person can say
/// which one stays, so neither stops, and they hear of it. Then each way that they are told of works, also when
/// the other one counts more.
#[test]
fn another_machine_that_is_a_main_server_is_left_alone_until_a_person_chooses() {
    for (chooses, restores) in [
        (Chooses::ThisOne, 0),
        (Chooses::ThisOne, 1),
        (Chooses::TheOther, 0),
        (Chooses::TheOther, 1),
        (Chooses::ThisOneAndConnects, 0),
        (Chooses::ThisOneAndConnects, 1),
    ] {
        let about = format!("{chooses:?} {restores}");
        let (mut main, mut first, mut second) = (Pc::with_another(), Pc::empty(), Pc::empty());
        let relay = first.follow(&main);
        let other = second.follow(&main);
        stops(&mut main, &[&relay, &other]);
        first.is_promoted();
        second.is_promoted();
        for _ in 0..restores {
            second.restores_itself();
        }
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
        std::thread::sleep(Duration::from_millis(500));
        let counts = (1 + restores, 1 + restores);
        assert_eq!(
            (first.counts(), second.counts()),
            ((1, 1), counts),
            "{about}"
        );
        assert!(takes_changes(&first) && takes_changes(&second), "{about}");

        let (stays, goes) = match chooses {
            Chooses::ThisOne => {
                assert_eq!(first.is_promoted().old, Some(Old::Stopped), "{about}");
                assert_eq!(second.sync()["reason"], "replaced", "{about}");
                (&first, &second)
            }
            Chooses::TheOther => (&second, &first),
            Chooses::ThisOneAndConnects => (&first, &second),
        };
        let file = stays.device_for(stays.network());
        // Whoever connects one of them has chosen. What only that one has is in its list.
        let (status, answer) = goes.connect_with(&file, false);
        assert_eq!(status, 200, "{about}: {answer}");
        assert_eq!(answer["sync"]["conflicts"], 1, "{about}: {answer}");
        until("it follows", || goes.state() == "connected");
        assert!(takes_changes(stays), "{about}");
        goes.gets_all_of(stays);
        goes.is_like(stays);
        until("nobody has to choose any more", || {
            stays.sync()["reason"].is_null()
        });
    }
}

/// A version that does not say what it heard of. Nobody can know who was promoted last.
#[test]
fn an_old_main_server_that_does_not_say_what_it_heard_is_left_alone() {
    let (mut main, mut copy, relay) = lost();
    main.start();
    main.restores_itself();
    main.restores_itself();
    let hides = Does::Says("\"heard\"", "\"hears\"");
    relay.set([Rule::always("/v1/copy/hello", hides)]);
    relay.leads_to(main.network());
    until("it is told", || copy.sync()["reason"] == "two_main_servers");
    assert_eq!((main.counts(), copy.counts()), ((2, 2), (1, 1)));
    assert!(takes_changes(&main) && takes_changes(&copy));
    assert_eq!(copy.is_promoted().old, Some(Old::Stopped));
    assert_eq!((main.counts(), copy.counts()), ((2, 3), (3, 3)));
}

/// It does not take the token any more. So it cannot be told, and the person hears that for as long as it
/// answers.
#[test]
fn an_old_main_server_that_refuses_the_token_is_told_of() {
    let (mut main, mut copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    revoke_all(&main);
    let promoted = copy.is_promoted();
    assert_eq!(promoted.old, Some(Old::Refuses));
    let step = &promoted.steps[2];
    assert!(step.contains("So it cannot be told"), "{step}");
    let refuses = |copy: &Pc| copy.sync()["reason"] == "old_main_server_refuses";
    until("the person hears of it", || refuses(&copy));
    let sync = copy.sync();
    assert_eq!(sync["role"], "main", "{sync}");
    let next = sync["next"].as_str().unwrap();
    assert!(next.contains(&relay.address().to_string()), "{next}");
    assert!(takes_changes(&main) && takes_changes(&copy));
    // Off, and on again.
    stops(&mut main, &[&relay]);
    until("nothing is to be done now", || !refuses(&copy));
    comes_back(&mut main, &relay);
    until("the person hears of it again", || refuses(&copy));
    let file = copy.device_for(copy.network());
    assert_eq!(main.connect_with(&file, true).0, 200);
    until("it is over", || !refuses(&copy));
    main.gets_all_of(&copy);
    assert_eq!(old_of(&copy), None);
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
