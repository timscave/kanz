//! Both computers changed the same thing while they were apart. A person is asked on the copy, and what they
//! keep goes to the main server, whether that is there or not (R23 to R31).

use std::thread;

use kanz_commands::restore;
use kanz_relay::{Does, Relay, Rule};
use kanz_store::{Numbers, REAL_NUMBERS_END, copy_file, open_reader};
use serde_json::{Value, json};

use crate::alone::{assigned, goes_away, is_in_sync, queues};
use crate::joining::refusal;
use crate::pc::{Pc, TOKEN, agent, until};
use crate::writing::{ASSIGN, keys, rows, times, two, with_key};

const CONFLICTS: &str = "/v1/sync/conflicts";
const MOVE: &str = "/v1/move-money";

/// The last taxi of the sample.
fn found(pc: &Pc) -> Value {
    pc.get("/v1/transactions?text=Taxi&limit=1")["transactions"][0].take()
}

/// Where it is changed.
fn taxi(pc: &Pc) -> String {
    format!("/v1/transactions/{}", found(pc)["id"])
}

/// What it cost, in the budget that is served.
fn cost(pc: &Pc) -> i64 {
    -found(pc)["amount"]["milli"].as_i64().unwrap() / 1000
}

fn costs(pc: &Pc, amount: i64) {
    let (status, answer) = pc.ask("PATCH", &taxi(pc), &json!({"amount": amount}));
    assert_eq!(status, 200, "{answer}");
    assert!(answer.get("queued").is_none(), "{answer}");
}

fn conflicts(pc: &Pc) -> (Value, Vec<Value>) {
    let mut list = pc.get(CONFLICTS);
    let Value::Array(all) = list["conflicts"].take() else {
        panic!("{list}");
    };
    (list["version"].clone(), all)
}

fn settles(pc: &Pc, conflict: &Value, keep: &Value) -> (u16, Value) {
    pc.ask("POST", &format!("{CONFLICTS}/{conflict}"), keep)
}

/// The number of the change that comes of a choice. It is the only one.
fn made(answer: &Value) -> i64 {
    let [only] = answer["changes"].as_array().unwrap().as_slice() else {
        panic!("{answer}");
    };
    only.as_i64().unwrap()
}

/// The main server answers again, and all that can go there is there.
fn comes_back(copy: &Pc, relay: &Relay) {
    relay.open();
    copy.sync_now();
    until("it is up to date", || copy.state() == "connected");
}

/// The taxi cost 48 here and 45 there. With the number of that conflict.
fn changed_twice() -> (Pc, Pc, Relay, Value) {
    let (main, copy, relay) = two();
    goes_away(&copy, &relay);
    queues(&copy, "PATCH", &taxi(&copy), &json!({"amount": 48}));
    costs(&main, 45);
    comes_back(&copy, &relay);
    let (_, all) = conflicts(&copy);
    let [only] = &all[..] else { panic!("{all:?}") };
    let conflict = only["conflict"].clone();
    (main, copy, relay, conflict)
}

/// R23, R24, R29: the others are sent, and the person is told. What they keep is made with the main server
/// before they hear of it, and it can be taken back like any other change.
#[test]
fn a_person_is_asked_and_the_main_server_has_what_they_keep() {
    let (main, copy, relay) = two();
    goes_away(&copy, &relay);
    queues(&copy, "PATCH", &taxi(&copy), &json!({"amount": 48}));
    queues(&copy, "POST", ASSIGN, &with_key(7, "after"));
    costs(&main, 45);
    let mut events = copy.events();
    comes_back(&copy, &relay);
    assert_eq!(times(&main, "after"), 1, "it waits for nothing");
    assert_eq!(rows(&copy), ["conflict", "saved"]);
    assert_eq!(cost(&copy), 45, "the budget is what the main server has");
    assert!(!copy.file("offline.db").exists());
    let is_told = |(name, view): (String, Value)| name == "sync" && view["conflicts"] == 1;
    assert!(events.any(is_told));
    assert_eq!(copy.sync()["conflicts"], 1);

    let (first, all) = conflicts(&copy);
    assert_eq!(first, copy.version());
    let [only] = &all[..] else { panic!("{all:?}") };
    let did = "Changed −48.00 for Taxi in Outings, it was −50.00";
    assert_eq!(only["mine"]["did"], did);
    let theirs = "Changed −45.00 for Taxi in Outings, it was −50.00";
    assert_eq!(only["theirs"][0]["did"], theirs);
    assert_eq!(only["theirs"][0]["here"], false);
    assert_eq!(only["choices"], json!(["mine", "theirs"]));

    // Something was done since that this person has not seen.
    costs(&main, 44);
    copy.gets_all_of(&main);
    let mine = |version: &Value| json!({"keep": "mine", "based_on": version});
    let refused = settles(&copy, &only["conflict"], &mine(&first));
    assert_eq!((refused.0, refusal(&refused).0), (409, "stale"));
    assert_eq!(refused.1["changes"].as_array().unwrap().len(), 1);
    assert_eq!(rows(&copy), ["conflict", "saved"], "nothing is settled");

    let (version, all) = conflicts(&copy);
    assert_eq!(all[0]["theirs"].as_array().unwrap().len(), 2);
    let (status, answer) = settles(&copy, &all[0]["conflict"], &mine(&version));
    assert_eq!(status, 200, "{answer}");
    assert_eq!(
        answer["did"],
        "Changed −48.00 for Taxi in Outings, it was −44.00"
    );
    assert_eq!(
        (&answer["queued"], &answer["conflicts"]),
        (&json!(false), &json!(0))
    );
    let change = made(&answer);
    assert!(change <= REAL_NUMBERS_END, "{answer}");
    assert_eq!((cost(&main), cost(&copy)), (48, 48));
    assert_eq!(conflicts(&copy).1, Vec::<Value>::new());
    is_in_sync(&main, &copy, &relay);

    let (status, undone) = copy.ask("POST", "/v1/undo", &json!({"change": change}));
    assert_eq!(status, 200, "{undone}");
    assert_eq!(cost(&main), 44);
}

/// A choice is made while the main server is away. What was kept is in the budget here at once, and goes
/// there with the rest.
#[test]
fn a_choice_is_made_while_the_main_server_is_away() {
    let (main, mut copy, relay, conflict) = changed_twice();
    goes_away(&copy, &relay);
    queues(&copy, "POST", ASSIGN, &with_key(1, "before"));
    let (version, all) = conflicts(&copy);
    assert_eq!(all[0]["conflict"], conflict);
    assert_eq!(version, copy.version());
    let mine = json!({"keep": "mine", "based_on": version});
    let (status, answer) = settles(&copy, &conflict, &mine);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["queued"], true, "{answer}");
    let change = made(&answer);
    assert!(change >= Numbers::TEMPORARY.change, "{answer}");
    assert_eq!((cost(&main), cost(&copy)), (45, 48));
    let sync = copy.sync();
    assert_eq!(
        (&sync["queued"], &sync["conflicts"]),
        (&json!(2), &json!(0)),
        "{sync}"
    );
    queues(&copy, "POST", ASSIGN, &with_key(1, "after"));

    // It was chosen for good, whatever happens before it is sent.
    copy.stop();
    copy.start();
    assert_eq!((cost(&main), cost(&copy)), (45, 48));
    let again = settles(&copy, &conflict, &mine);
    assert_eq!((again.0, refusal(&again).0), (404, "not_found"));

    is_in_sync(&main, &copy, &relay);
    assert_eq!(cost(&main), 48);
    let made = main.get("/v1/changes?limit=3");
    let did = |place: usize| made["changes"][place]["did"].as_str().unwrap();
    assert_eq!(
        [did(2), did(1), did(0)],
        [
            "Assigned 1.00 to Groceries",
            "Changed −48.00 for Taxi in Outings, it was −45.00",
            "Assigned 1.00 to Groceries",
        ],
        "in the order they were made and kept in"
    );
    // Whoever still has the number from then means the same one (R22).
    let undone = copy.ask("POST", "/v1/undo", &json!({"change": change}));
    assert_eq!(undone.0, 200, "{}", undone.1);
    assert_eq!(cost(&main), 45);
}

/// It is still in the list after a restart. One that was left out is not, and can be kept all the same.
#[test]
fn a_restart_settles_nothing_and_forgets_nothing() {
    let (main, mut copy, relay, conflict) = changed_twice();
    let before = conflicts(&copy);
    copy.stop();
    copy.start();
    until("it is up to date", || copy.state() == "connected");
    assert_eq!(conflicts(&copy), before);

    let (status, answer) = settles(&copy, &conflict, &json!({"keep": "theirs"}));
    assert_eq!(status, 200, "{answer}");
    assert_eq!(
        answer,
        json!({
            "did": "Kept theirs. 1 change was left out.", "changes": [], "queued": false,
            "conflicts": 0,
        })
    );
    assert_eq!(copy.sync()["conflicts"], 0);
    assert_eq!(rows(&copy), ["dropped"]);
    assert_eq!((cost(&main), cost(&copy)), (45, 45));

    copy.stop();
    copy.start();
    assert_eq!(conflicts(&copy).1, Vec::<Value>::new());
    let mine = json!({"keep": "mine", "based_on": copy.version()});
    let (status, answer) = settles(&copy, &conflict, &mine);
    assert_eq!(status, 200, "{answer}");
    is_in_sync(&main, &copy, &relay);
    assert_eq!((cost(&main), cost(&copy)), (48, 48));
}

/// R16, R29, R31: the connection is lost while the queue is being sent. It is offline again, and what is not
/// there yet stays queued in its order, beside what was set aside. New changes go to the end of it.
#[test]
fn a_queue_that_is_cut_off_goes_on_in_its_order() {
    let (main, copy, relay) = two();
    goes_away(&copy, &relay);
    let before = assigned(&copy);
    queues(&copy, "POST", ASSIGN, &with_key(1, "one"));
    queues(&copy, "PATCH", &taxi(&copy), &json!({"amount": 48}));
    // It waits for the one before it.
    queues(&copy, "PATCH", &taxi(&copy), &json!({"amount": 47}));
    let moved = json!({
        "from": "Fuel", "to": "Groceries", "amount": 2, "idempotency_key": "two",
    });
    queues(&copy, "POST", MOVE, &moved);
    queues(&copy, "POST", ASSIGN, &with_key(4, "three"));
    queues(&copy, "POST", ASSIGN, &with_key(8, "four"));
    costs(&main, 45);

    relay.set([Rule::always(MOVE, Does::Loses)]);
    relay.open();
    thread::scope(|scope| {
        scope.spawn(|| copy.sync_now());
        // Two had their turn, and one of the six waits for one of these.
        let third = json!({"number": 3, "of": 5});
        until("it is cut off", || copy.sync()["sending"] == third);
        relay.close();
    });
    until("it is offline", || copy.state() == "offline");
    let cut = ["saved", "conflict", "conflict", "sent", "queued", "queued"];
    assert_eq!(rows(&copy), cut);
    let sync = copy.sync();
    assert_eq!(
        (&sync["queued"], &sync["conflicts"]),
        (&json!(3), &json!(1)),
        "{sync}"
    );
    assert_eq!(assigned(&copy), before + 15);
    assert_eq!(cost(&copy), 45, "what was set aside is not in it");
    queues(&copy, "POST", ASSIGN, &with_key(16, "five"));

    relay.set([]);
    comes_back(&copy, &relay);
    let all = keys(&main);
    let last = ["one", "two", "three", "four", "five"];
    assert_eq!(all[all.len() - last.len()..], last);
    assert_eq!(assigned(&main), before + 31);
    assert_eq!(rows(&copy)[..3], cut[..3]);
    copy.is_like(&main);

    // Both of them are made with that choice.
    let (version, all) = conflicts(&copy);
    let mine = json!({"keep": "mine", "based_on": version});
    let (status, answer) = settles(&copy, &all[0]["conflict"], &mine);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["changes"].as_array().unwrap().len(), 2, "{answer}");
    assert_eq!(cost(&main), 47);
    is_in_sync(&main, &copy, &relay);
}

/// The next that is said of conflicts, by those who are told what becomes of them.
fn hears(events: &mut impl Iterator<Item = (String, Value)>) -> Value {
    let (_, view) = events.find(|(name, _)| name == "sync").unwrap();
    view["conflicts"].clone()
}

/// The list is empty. What was said before can be said once more, since leaving a main server is looked at
/// twice. The stream ends after a minute.
fn hears_of_none(events: &mut impl Iterator<Item = (String, Value)>) {
    let heard = events.any(|(name, view)| name == "sync" && view["conflicts"] == 0);
    assert!(heard, "nobody said that the list is empty");
}

/// R43: a main server that was a copy before has its conflicts from then. A page hears of them when it opens,
/// and of each that is settled, whoever does that.
#[test]
fn a_main_server_tells_of_its_conflicts_too() {
    let (_main, mut copy, _relay, conflict) = changed_twice();
    let left = copy.ask("DELETE", "/v1/sync/main", &Value::Null);
    assert_eq!((left.0, &left.1["sync"]["conflicts"]), (200, &json!(1)));
    // Nobody was told anything since this start.
    copy.stop();
    copy.start();
    until("it looked", || copy.sync()["conflicts"] == 1);
    let mut events = copy.events();
    assert_eq!(hears(&mut events), 1);

    let (status, answer) = settles(&copy, &conflict, &json!({"keep": "mine"}));
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["queued"], false, "it is made here");
    hears_of_none(&mut events);
    assert_eq!(cost(&copy), 48);
    // There is nothing to say any more to one that opens now.
    let mut events = copy.events();
    copy.assign(1);
    assert_eq!(events.next().unwrap().0, "change");
}

/// R14: another machine had the same change, as when it was a copy of the main server from before. What it
/// sends is over in the list here.
#[test]
fn what_another_machine_sends_leaves_the_list_of_the_main_server() {
    let (_main, copy, _relay, _) = changed_twice();
    assert_eq!(copy.ask("DELETE", "/v1/sync/main", &Value::Null).0, 200);
    let mut events = copy.events();
    assert_eq!(hears(&mut events), 1);
    let queue = open_reader(&copy.file("queue.db")).unwrap();
    let key = "SELECT key FROM queue WHERE state = 'conflict'";
    let key: String = queue.query_row(key, [], |row| row.get(0)).unwrap();

    let laptop = std::fs::read(copy.device_for(copy.network())).unwrap();
    let laptop: Value = serde_json::from_slice(&laptop).unwrap();
    let token = laptop["token"].as_str().unwrap();
    // A copy says when a change was made. By that its key is one of that machine.
    let now = copy.clock.now();
    let edit = json!({
        "amount": 48, "idempotency_key": key, "based_on": copy.version(), "made_at": now.at,
        "made_on": now.today,
    });
    let mut sent = agent()
        .patch(format!("http://{}{}", copy.network(), taxi(&copy)))
        .header("authorization", format!("Bearer {token}"))
        .send(edit.to_string())
        .unwrap();
    let answer = sent.body_mut().read_to_string().unwrap();
    assert_eq!(sent.status(), 200, "{answer}");
    hears_of_none(&mut events);
    assert_eq!(conflicts(&copy).1, Vec::<Value>::new());
    assert_eq!(cost(&copy), 48);
}

/// R44: the main server went back to a day before, so a number may stand for something else there. Whoever
/// connects again hears what becomes of the changes that wait, and finds them in the list.
#[test]
fn what_waited_stays_in_the_list_when_the_history_is_replaced() {
    let (mut main, copy, relay) = two();
    let backup = main.file("before.db");
    copy_file(&main.budget(), &backup).unwrap();
    costs(&main, 45);
    copy.gets_all_of(&main);
    goes_away(&copy, &relay);
    queues(&copy, "PATCH", &taxi(&copy), &json!({"amount": 48}));
    queues(&copy, "POST", ASSIGN, &with_key(1, "other"));
    main.stop();
    restore(&main.budget(), &backup, main.clock.now()).unwrap();
    main.start();
    relay.leads_to(main.network());
    relay.open();
    until("it is replaced", || {
        copy.sync_now();
        copy.state() == "needs_attention replaced"
    });

    let file = main.device_for(relay.address());
    let refused = copy.connect_with(&file, false);
    let (code, message, next) = refusal(&refused);
    assert_eq!(code, "needs_choice");
    assert_eq!(
        message,
        "The budget here has changes that the main server does not have. 2 changes are queued. If you \
         replace the budget, they are set aside and never sent. They stay in the list of conflicts, so \
         that you can make them again yourself."
    );
    assert!(next.ends_with("is kept in `backups/`, without them."));
    assert_eq!(rows(&copy), ["queued", "queued"], "nothing is done yet");

    let (status, answer) = copy.connect_with(&file, true);
    assert_eq!(status, 200, "{answer}");
    let sync = &answer["sync"];
    assert_eq!(
        (&sync["queued"], &sync["conflicts"], &answer["kept_queue"]),
        (&json!(0), &json!(2), &Value::Null),
        "{answer}"
    );
    copy.is_like(&main);
    let (_, all) = conflicts(&copy);
    let did: Vec<_> = all.iter().map(|one| &one["mine"]["did"]).collect();
    assert_eq!(
        did,
        [
            "Assigned 1.00 to Groceries",
            "Changed −48.00 for Taxi in Outings, it was −45.00"
        ]
    );
    let lost = "What this change was about cannot be found any more.";
    for one in &all {
        assert_eq!(
            (&one["why"], &one["message"], &one["choices"]),
            (&json!("unreadable"), &json!(lost), &json!(["theirs"]))
        );
        let mine = settles(&copy, &one["conflict"], &json!({"keep": "mine"}));
        assert_eq!((mine.0, refusal(&mine).1), (409, lost));
        let (status, answer) = settles(&copy, &one["conflict"], &json!({"keep": "theirs"}));
        assert_eq!(status, 200, "{answer}");
    }
    assert_eq!(conflicts(&copy).1, Vec::<Value>::new());
    assert_eq!((cost(&main), cost(&copy)), (50, 50));
}

/// R49: a page that was opened before the history was replaced chooses about another budget. A script may
/// read the list and not settle, and another computer has its own.
#[test]
fn a_choice_is_made_by_who_has_this_budget_in_front_of_them() {
    let (_main, copy, _relay, conflict) = changed_twice();
    let (status, script) = copy.ask(
        "POST",
        "/v1/admin/connections",
        &json!({"name": "Quarterly sheet"}),
    );
    assert_eq!(status, 200, "{script}");
    let laptop = std::fs::read(copy.device_for(copy.network())).unwrap();
    let laptop: Value = serde_json::from_slice(&laptop).unwrap();
    let here = copy.here();
    let there = format!("http://{}", copy.network());
    let lists = |at: &str, token: &str| {
        let request = agent()
            .get(format!("{at}{CONFLICTS}"))
            .header("authorization", format!("Bearer {token}"));
        request.call().unwrap().status().as_u16()
    };
    let chooses = |at: &str, token: &str, opened: &str| {
        let request = agent()
            .post(format!("{at}{CONFLICTS}/{conflict}"))
            .header("authorization", format!("Bearer {token}"))
            .header("kanz-opened", opened);
        let mut answer = request.send(json!({"keep": "theirs"}).to_string()).unwrap();
        let text = answer.body_mut().read_to_string().unwrap();
        let problem: Value = serde_json::from_str(&text).unwrap();
        (answer.status().as_u16(), problem)
    };
    let opened = copy.opened();
    let script = script["token"].as_str().unwrap();
    assert_eq!(lists(&here, script), 200);
    assert_eq!(refusal(&chooses(&here, script, &opened)).0, "unauthorized");
    let laptop = laptop["token"].as_str().unwrap();
    assert_eq!(lists(&there, laptop), 403);
    assert_eq!(chooses(&there, laptop, &opened).0, 403);
    // The first part is the name of the history.
    let another = chooses(&here, TOKEN, &format!("0{opened}"));
    let (code, message, _) = refusal(&another);
    let replaced = "The budget was replaced by another one in the meantime.";
    assert_eq!((another.0, code, message), (409, "stale", replaced));
    assert_eq!(rows(&copy), ["conflict"]);

    assert_eq!(chooses(&here, TOKEN, &opened).0, 200);
    assert_eq!(rows(&copy), ["dropped"]);
}
