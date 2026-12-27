//! `kanz promote`, as programs: what it asks, a program that ends at any step of it, and what the other
//! computers do then. The rules are those of `docs/architecture/sync.md`, "Making a copy the main server".

mod common;

use std::collections::BTreeSet;
use std::sync::Mutex;

use common::copying::{Main, beside, cut, times, with_a_copy};
use common::{Kanz, Serving, again, port, wait};
use kanz_relay::{Does, Rule};
use kanz_store::{STEPS, STEPS_OF_A_CHANGE, STEPS_OF_A_COPY, STEPS_OF_A_PROMOTION, open_reader};
use serde_json::{Value, json};

fn assign<'a>(how: &'a str, amount: &'a str, key: &'a str) -> [&'a str; 7] {
    [
        "assign",
        "--category",
        "Groceries",
        how,
        amount,
        "--idempotency-key",
        key,
    ]
}

/// The replacement count, the highest one that was heard of, and whether an old main server is noted.
fn counts(kanz: &Kanz) -> (i64, i64, bool) {
    let sql = open_reader(&kanz.file("queue.db")).unwrap();
    let says = "SELECT replaced, seen, old_address IS NOT NULL FROM machine";
    sql.query_row(says, [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
}

/// How many changes of this computer are in each state. One that is `dropped` counts as sent by somebody else.
fn states(kanz: &Kanz) -> Vec<(String, i64)> {
    let sql = open_reader(&kanz.file("queue.db")).unwrap();
    let says = "SELECT state, count(*) FROM queue GROUP BY state";
    let mut says = sql.prepare(says).unwrap();
    let rows = says.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
    rows.unwrap().map(Result::unwrap).collect()
}

fn refusal(kanz: &Kanz, args: &[&str]) -> Value {
    let mut args = args.to_vec();
    args.push("--json");
    let said = kanz.run(&args);
    assert_eq!((said.code, &*said.out), (1, ""), "{said:?}");
    serde_json::from_str(&said.err).unwrap()
}

fn set_aside(kanz: &Kanz) -> usize {
    let list = kanz.ask(&["conflicts", "list"]);
    list["conflicts"].as_array().unwrap().len()
}

/// Serves it at an address for other computers.
fn on_the_network(kanz: &Kanz) -> Serving {
    let port = port().to_string();
    kanz.serve_with(&["--host", "127.0.0.1", "--allow-remote", "--port", &port])
}

/// The file for another computer.
fn device(main: &Kanz, name: &str) -> String {
    let file = format!("{name}.kanz");
    let added = main.ask(&["devices", "add", name, "--to", &file]);
    added["file"].as_str().unwrap().to_owned()
}

/// It changes nothing before a person said yes, and says what they have to know.
#[test]
fn it_says_what_is_lost_and_waits_for_a_yes() {
    let (main, copy, relay) = with_a_copy();
    main.assign();
    main.assign();
    let there = main.kanz.ask(&["status"])["file"].clone();
    // It looked nowhere since.
    let asked = refusal(&copy, &["promote"]);
    assert_eq!(asked["code"], "needs_choice", "{asked}");
    let about = &asked["about"];
    let address = format!("http://{}", relay.address());
    assert_eq!(
        about["main"],
        json!({"address": address, "answers": true, "not_here": 2}),
        "{asked}"
    );
    assert_eq!(
        (&about["queued"], &about["conflicts"]),
        (&json!(0), &json!(0))
    );
    let message = asked["message"].as_str().unwrap();
    assert!(
        message
            .contains(" answers, and has 2 changes that are not here. `kanz sync now` gets them."),
        "{message}"
    );
    // One yes is not the other.
    for args in [
        &["promote", "--yes"][..],
        &["promote", "--even-if-it-answers"],
    ] {
        assert_eq!(refusal(&copy, args), asked, "{args:?}");
    }

    relay.close();
    assert_eq!(copy.ask(&assign("--add", "5", "once"))["queued"], true);
    let asked = refusal(&copy, &["promote"]);
    let about = &asked["about"];
    assert_eq!(about["main"]["answers"], false, "{asked}");
    assert_eq!(about["main"]["not_here"], Value::Null, "{asked}");
    assert_eq!(about["queued"], 1, "{asked}");
    let said = copy.run(&["promote"]);
    assert_eq!(said.code, 1, "{said:?}");
    let when = about["synced"]["when"]["text"].as_str().unwrap();
    assert_eq!(
        said.err,
        format!(
            "This copy was last synced {when}. The main server at {address} does not answer. What was \
             changed there since is not here. 1 change is queued, and is made here.\nTo make this computer \
             the main server, run `kanz promote --yes`. The old one stops once this one reaches it.\n"
        )
    );
    assert_eq!(copy.ask(&["sync", "status"])["role"], "copy");
    assert_eq!(counts(&copy), (0, 0, false));
    assert_eq!(main.kanz.ask(&["status"])["file"], there);

    // A server has the budget.
    let serving = copy.serve();
    assert_eq!(copy.run(&["promote", "--yes"]).code, 3);
    drop(serving);

    let said = copy.run(&["promote", "--yes"]);
    assert_eq!(said.code, 0, "{said:?}");
    assert!(
        said.out.starts_with(
            "This computer is the main server now. 1 change that was queued is in the budget.\n\
             The budget from right before is in "
        ),
        "{said:?}"
    );
    assert!(
        said.out
            .contains("\n2. For each other computer, make a file here with `kanz devices add")
    );
    assert_eq!(copy.ask(&["sync", "status"])["role"], "main");

    // Nothing is left, and the count stays.
    let before = counts(&copy);
    let said = copy.ask(&["promote", "--yes"]);
    assert_eq!(said["did"], "This computer is the main server already.");
    assert_eq!(said["old"], "not_told_yet");
    assert_eq!(counts(&copy), before);
    assert_eq!(before, (1, 1, true));
}

/// Whatever answers is no lost main server, also when it is busy or does not take the token any more. One yes is
/// not enough then.
#[test]
fn it_says_when_it_answers_and_is_of_no_use() {
    let (main, copy, relay) = with_a_copy();
    let asks = |what: &str| {
        let asked = refusal(&copy, &["promote", "--yes"]);
        assert_eq!(asked["about"]["main"]["answers"], true, "{asked}");
        let message = asked["message"].as_str().unwrap();
        assert!(message.contains(what), "{message}");
        let next = asked["next"].as_str().unwrap();
        assert!(next.contains("--even-if-it-answers"), "{next}");
    };
    for status in ["HTTP/1.1 503 No", "HTTP/1.1 500 No"] {
        let fails = Does::Says("HTTP/1.1 200 OK", status);
        relay.set([Rule::always("/v1/copy/hello", fails)]);
        asks(
            " answers, and not as a main server does, so nobody knows what it has that is not here.",
        );
    }
    relay.set([]);
    let devices = main.kanz.ask(&["devices", "list"]);
    let device = devices[0]["id"].to_string();
    main.kanz.ask(&["devices", "revoke", &device]);
    asks(
        " answers, and does not take this computer any more. So nobody knows what it has that is not here, and \
         it cannot be told. It may go on as a main server until you connect it to this one or turn it off.",
    );
    assert_eq!(counts(&copy), (0, 0, false));
    let did = copy.ask(&["promote", "--yes", "--even-if-it-answers"]);
    assert_eq!(did["old"], "refuses", "{did}");
}

/// R10: `queue.db` knows of what came before `kanz.db` has it on the disk. After a power cut in between this
/// computer was synced, and does not have it all.
#[test]
fn it_says_what_a_power_cut_took() {
    let (main, copy, relay) = with_a_copy();
    let before = std::fs::read(copy.file("kanz.db")).unwrap();
    main.assign();
    main.assign();
    assert_eq!(copy.ask(&["sync", "now"])["state"], "connected");
    let asked = refusal(&copy, &["promote"]);
    assert_eq!(asked["about"]["missing"], 0, "{asked}");

    relay.close();
    assert!(!copy.file("kanz.db-wal").exists());
    std::fs::write(copy.file("kanz.db"), &before).unwrap();
    let took = " What was changed there since is not here. 2 changes that came from it before are not in the \
                budget here, as after a power cut.";
    let asked = refusal(&copy, &["promote"]);
    assert_eq!(asked["about"]["missing"], 2, "{asked}");
    let message = asked["message"].as_str().unwrap();
    assert!(message.ends_with(took), "{message}");

    // The main server still has them.
    relay.open();
    let asked = refusal(&copy, &["promote"]);
    assert_eq!(asked["about"]["main"]["not_here"], 2, "{asked}");
    let message = asked["message"].as_str().unwrap();
    assert!(!message.contains("power cut"), "{message}");
}

/// What was queued and what was on its way when the main server was lost is in History once, wherever the
/// program is killed. The last two change the same thing: the one that is saved right before the kill is no
/// change of somebody else (R14, R43).
#[test]
fn a_copy_that_is_killed_while_it_is_promoted_finishes_and_makes_what_waits_once() {
    let main = Main::new();
    let copy = Kanz::empty();
    copy.ask(&["connect", main.file()]);
    let sent = assign("--add", "5", "sent");
    assert!(cut(&copy, &sent, "the change is marked as sent"));
    let there = again(&main.kanz);
    drop(main);
    let queued = [
        assign("--add", "3", "first"),
        assign("--amount", "700", "second"),
        assign("--amount", "650", "third"),
    ];
    for one in &queued {
        assert_eq!(copy.ask(one)["queued"], true, "{one:?}");
    }
    assert_eq!(times(&there, "sent"), 0, "it never arrived");

    let all: Vec<_> = STEPS_OF_A_PROMOTION
        .into_iter()
        .chain(STEPS_OF_A_COPY)
        .chain(STEPS)
        .chain(STEPS_OF_A_CHANGE)
        .collect();
    let reached = Mutex::new(BTreeSet::new());
    beside(&all, |step| {
        let kanz = again(&copy);
        let promote = ["promote", "--yes"];
        if cut(&kanz, &promote, step) {
            reached.lock().unwrap().insert(*step);
        }
        // It is one of the two, and a copy tells nobody of a higher count.
        let (count, seen, has_an_old_one) = counts(&kanz);
        assert_eq!(count, i64::from(has_an_old_one), "{step}");
        assert_eq!(seen, count, "{step}");
        // The start of a server finishes it as well as the same command does.
        let other = again(&kanz);
        if has_an_old_one {
            assert_eq!(other.ask(&["sync", "status"])["role"], "main", "{step}");
            is_whole(&other, step);
        }
        let did = kanz.ask(&promote);
        assert_eq!(did["old"], "not_told_yet", "{step}: {did}");
        assert_eq!(did["steps"].as_array().unwrap().len(), 3, "{step}: {did}");
        is_whole(&kanz, step);
    });
    let expected = [
        "the copy is backed up",
        "the machine is the main server",
        "the count is in queue.db",
        "the change is marked as sent",
        "the change that waited is saved",
        "the row is saved",
    ];
    assert_eq!(reached.into_inner().unwrap(), BTreeSet::from(expected));
}

/// Everything that waited was made once, and what comes after it is no conflict.
fn is_whole(kanz: &Kanz, step: &str) {
    assert_eq!(counts(kanz), (1, 1, true), "{step}");
    let sync = kanz.ask(&["sync", "status"]);
    assert_eq!(sync["role"], "main", "{step}: {sync}");
    assert_eq!(
        (&sync["queued"], &sync["conflicts"]),
        (&json!(0), &json!(0)),
        "{step}"
    );
    assert_eq!(states(kanz), [("saved".to_owned(), 4)], "{step}");
    for key in ["sent", "first", "second", "third"] {
        assert_eq!(times(kanz, key), 1, "{step}: {key}");
    }
    let now = kanz.ask(&["get-category", "Groceries"]);
    assert_eq!(now["category"]["assigned"]["milli"], 650_000, "{step}");
    let next = kanz.ask(&assign("--amount", "640", "after it"));
    assert!(next["change"].is_i64(), "{step}: {next}");
    assert_eq!(set_aside(kanz), 0, "{step}");
    assert_eq!(kanz.ask(&["check"])["fine"], true, "{step}");
}

/// R14, R45: the program is killed right after a change that waited was made, before its row says so. A backup takes
/// that change away, and nobody makes it again.
#[test]
fn a_backup_after_a_promotion_that_was_killed_brings_nothing_back() {
    let main = Main::new();
    main.kanz.ask(&["backups", "make"]);
    let backup = main.kanz.file("backups/kanz-2026-12-15.db");
    let copy = Kanz::empty();
    copy.ask(&["connect", main.file()]);
    let kept = copy.file("of-the-main-server.db");
    std::fs::copy(backup, &kept).unwrap();
    drop(main);
    assert_eq!(copy.ask(&assign("--add", "7", "waits"))["queued"], true);
    let step = "the change that waited is saved";
    assert!(cut(&copy, &["promote", "--yes"], step));
    assert_eq!(
        (times(&copy, "waits"), states(&copy)),
        (1, vec![("sent".to_owned(), 1)])
    );

    copy.ask(&["backups", "restore", kept.to_str().unwrap()]);
    assert_eq!(states(&copy), [("dropped".to_owned(), 1)]);
    let before = copy.ask(&["log", "--limit", "1"]);
    assert_eq!(times(&copy, "waits"), 0, "{before}");
    assert_eq!(set_aside(&copy), 0);
    assert_eq!(copy.ask(&["sync", "status"])["queued"], 0);
    assert_eq!(copy.ask(&["check"])["fine"], true);
}

/// A second copy goes on with the new main server, and what waits on it is sent there. The old one stops
/// once it is back, and can be a copy too.
#[test]
fn the_other_computers_go_on_with_the_new_main_server() {
    let mut main = Main::new();
    let (first, second) = (Kanz::empty(), Kanz::empty());
    first.ask(&["connect", main.file()]);
    second.ask(&["connect", &device(&main.kanz, "second")]);
    main.stop();
    assert_eq!(
        first.ask(&assign("--add", "5", "of the first"))["queued"],
        true
    );
    assert_eq!(
        second.ask(&assign("--add", "7", "of the second"))["queued"],
        true
    );
    first.ask(&["promote", "--yes"]);
    let serving = on_the_network(&first);

    let did = second.ask(&["connect", &device(&first, "second")]);
    assert_eq!(did["kept"], Value::Null, "{did}");
    wait(|| second.ask(&["sync", "now"])["state"] == "connected");
    for (kanz, who) in [(&first, "the new one"), (&second, "the copy")] {
        for key in ["of the first", "of the second"] {
            assert_eq!(times(kanz, key), 1, "{who}: {key}");
        }
        assert_eq!(kanz.ask(&["sync", "status"])["conflicts"], 0, "{who}");
        assert_eq!(kanz.ask(&["check"])["fine"], true, "{who}");
    }

    // The old one comes back. Its own computer has not heard of anything.
    let old = main.kanz;
    let file: Value = serde_json::from_slice(&std::fs::read(&main.file).unwrap()).unwrap();
    let at = file["address"].as_str().unwrap();
    let port = at.rsplit(':').next().unwrap();
    let back = old.serve_with(&["--host", "127.0.0.1", "--allow-remote", "--port", port]);
    // It is told at the start, and every five minutes after that.
    drop(serving);
    let serving = on_the_network(&first);
    wait(|| old.ask(&["sync", "status"])["reason"] == "replaced");
    let refused = refusal(&old, &assign("--add", "1", "too late"));
    assert_eq!(refused["code"], "replaced", "{refused}");
    wait(|| !counts(&first).2);

    old.ask(&["connect", &device(&first, "old")]);
    assert_eq!(old.ask(&["sync", "status"])["role"], "copy");
    assert_eq!(times(&old, "of the second"), 1);
    drop((serving, back));
}

/// The History of the old main server cannot be read. What the refusal says to do leads out of it, whether that
/// one was told already that it was replaced or not.
#[test]
fn an_old_main_server_whose_history_cannot_be_read_comes_back() {
    for is_told in [false, true] {
        let mut main = Main::new();
        let copy = Kanz::empty();
        copy.ask(&["connect", main.file()]);
        main.stop();
        let old = &main.kanz;
        old.ask(&assign("--add", "5", "only here"));
        copy.ask(&["promote", "--yes"]);
        let serving = on_the_network(&copy);
        let file = device(&copy, "old");
        let writes = |file: &str, says: &str| {
            let sql = rusqlite::Connection::open(old.file(file)).unwrap();
            sql.execute(says, []).unwrap();
        };
        writes(
            "kanz.db",
            "UPDATE applications SET kind = 'x' WHERE version = (SELECT max(version) FROM applications)",
        );
        if is_told {
            writes("queue.db", "UPDATE machine SET seen = replaced + 1");
        }

        let refused = refusal(old, &["connect", &file]);
        let message = refused["message"].as_str().unwrap();
        assert!(
            message.starts_with("The History on this computer cannot be read"),
            "{refused}"
        );
        let next = refused["next"].as_str().unwrap();
        assert!(next.starts_with("Stop Kanz. Move `kanz.db`"), "{refused}");
        assert_ne!(old.ask(&["sync", "status"])["role"], "copy");

        let kept = old.data().with_file_name("kept");
        std::fs::create_dir(&kept).unwrap();
        for one in std::fs::read_dir(old.data()).unwrap() {
            let one = one.unwrap();
            if one.file_name().to_string_lossy().starts_with("kanz.db") {
                std::fs::rename(one.path(), kept.join(one.file_name())).unwrap();
            }
        }
        let back = old.serve();
        old.ask(&["connect", &file]);
        wait(|| old.ask(&["sync", "now"])["state"] == "connected");
        let status = old.ask(&["sync", "status"]);
        assert_eq!(status["role"], "copy", "{status}");
        assert_eq!(old.ask(&["check"])["fine"], true);
        // It is only in the file that was moved.
        assert_eq!((times(old, "only here"), set_aside(old)), (0, 0));
        assert!(kept.join("kanz.db").exists());
        drop((back, serving));
    }
}

/// With both yeses it stops the main server that answers, before anybody can change something there.
#[test]
fn a_main_server_that_answers_stops_at_once() {
    let (main, copy, _relay) = with_a_copy();
    let did = copy.ask(&["promote", "--yes", "--even-if-it-answers"]);
    assert_eq!(did["old"], "stopped", "{did}");
    assert_eq!(counts(&copy), (1, 1, false));
    let refused = refusal(&main.kanz, &assign("--add", "1", "too late"));
    assert_eq!(refused["code"], "replaced", "{refused}");

    // The one that was stopped takes its place back. It says what is lost with that.
    let old = again(&main.kanz);
    let asked = refusal(&old, &["promote"]);
    assert_eq!(asked["about"]["main"], Value::Null, "{asked}");
    assert!(
        (asked["message"].as_str().unwrap()).starts_with("This computer was the main server until"),
        "{asked}"
    );
    let did = old.ask(&["promote", "--yes"]);
    assert_eq!(did["old"], Value::Null, "{did}");
    assert_eq!(counts(&old), (2, 2, false));
    old.ask(&assign("--add", "1", "not too late"));
}

/// There is nothing to be the main server of.
#[test]
fn a_copy_without_its_budget_stays_one() {
    let (main, copy, relay) = with_a_copy();
    relay.close();
    let budget = copy.file("kanz.db");
    for damage in ["missing", "damaged"] {
        match damage {
            "missing" => std::fs::rename(&budget, copy.file("elsewhere.db")).unwrap(),
            _ => std::fs::write(&budget, "no budget".repeat(1000)).unwrap(),
        }
        let refused = refusal(&copy, &["promote", "--yes", "--even-if-it-answers"]);
        assert_eq!(refused["code"], "no_budget", "{damage}: {refused}");
        assert_eq!(counts(&copy), (0, 0, false), "{damage}");
        let next = refused["next"].as_str().unwrap();
        let is = if damage == "missing" {
            "gone"
        } else {
            "damaged"
        };
        assert!(next.contains(&format!("this computer is {is}. ")), "{next}");
        assert!(next.contains("promote another copy"), "{next}");
    }
    relay.open();
    wait(|| copy.ask(&["sync", "now"])["state"] == "connected");
    drop(main);

    let nobody = Kanz::empty();
    assert_eq!(
        refusal(&nobody, &["promote", "--yes"])["code"],
        "not_set_up"
    );
    let alone = Kanz::with_the_sample();
    let did = alone.ask(&["promote", "--yes"]);
    assert_eq!(did["did"], "This computer is the main server already.");
    assert_eq!(did["steps"], json!([]));
    assert_eq!(counts(&alone), (0, 0, false));
}
