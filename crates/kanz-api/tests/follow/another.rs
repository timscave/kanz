//! A machine that joins another main server or leaves, and what is wrong in the middle of it (R54). Both
//! budgets have the same version, so what the one says next would fit the other.

use std::path::PathBuf;
use std::time::Duration;

use kanz_relay::Relay;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::cuts::asked_for;
use crate::pc::{Pc, until};

/// Has the budget of a machine not get into `backups/`, which is the first thing after the join is
/// decided. It lasts until what this answers is removed.
fn in_the_way(pc: &Pc) -> PathBuf {
    let name = format!("backups/replaced-{}", pc.clock.now().name());
    let others = (2..).map(|number| format!("{name}-{number}.db"));
    let place = std::iter::once(format!("{name}.db"))
        .chain(others)
        .find(|one| !pc.file(one).exists())
        .unwrap();
    let making = pc.file(&format!("{place}.making"));
    std::fs::create_dir_all(&making).unwrap();
    // Nor under its own name.
    std::os::unix::fs::symlink("nowhere", pc.file(&place)).unwrap();
    making
}

fn status_of(pc: &Pc) -> u16 {
    pc.ask("GET", "/v1/overview", &Value::Null).0
}

/// The machine is with the new main server alone, and nothing of the old one gets here.
fn is_with_the_new_one(copy: &Pc, old: Option<&Pc>, new: &Pc) {
    until("it is a copy of the new one", || {
        copy.state() == "connected"
    });
    let address = format!("http://{}", new.network());
    assert_eq!(copy.sync()["main"]["address"], address);
    copy.is_like(new);
    if let Some(old) = old {
        old.assign(2);
        std::thread::sleep(Duration::from_millis(300));
        copy.is_like(new);
    }
    new.assign(3);
    copy.gets_all_of(new);
    copy.is_like(new);
}

#[test]
fn a_join_that_is_decided_and_not_finished_is_with_the_new_main_server() {
    let (old, new, copy) = (Pc::with_another(), Pc::with_another(), Pc::empty());
    let relay = copy.follow(&old);
    assert_eq!(old.version(), new.version());
    let making = in_the_way(&copy);
    let (status, answer) = copy.connect_with(&new.device_for(new.network()), true);
    assert_eq!(status, 500, "{answer}");
    let asked = relay.passed().len();
    old.assign(1);
    let (status, _) = copy.ask("GET", "/v1/overview", &Value::Null);
    assert_eq!(
        status, 500,
        "nobody sees the old budget as if it was the new one"
    );

    std::fs::remove_dir(making).unwrap();
    let opened = until("it is opened", || status_of(&copy) == 200);
    assert!(opened < Duration::from_secs(4), "{opened:?}");
    is_with_the_new_one(&copy, Some(&old), &new);
    assert_eq!(relay.passed().len(), asked, "the old one is asked nothing");
}

/// It is a copy as soon as it can be, with no start of Kanz between.
#[test]
fn a_main_server_that_joins_and_cannot_finish_follows_once_it_can() {
    let (new, copy) = (Pc::with_another(), Pc::empty());
    let mut events = copy.events();
    let making = in_the_way(&copy);
    let (status, answer) = copy.connect_with(&new.device_for(new.network()), false);
    assert_eq!(status, 500, "{answer}");
    assert_eq!(status_of(&copy), 500);
    std::fs::remove_dir(making).unwrap();
    until("it is opened", || status_of(&copy) == 200);
    is_with_the_new_one(&copy, None, &new);
    // The page that was open hears that its budget is gone.
    assert!(events.any(|(name, _)| name == "restart"));
}

/// `queue.db` says that it is no copy, and the budget could not be given the count.
#[test]
fn a_disconnect_that_fails_at_its_end_leaves_a_main_server() {
    let (main, copy) = (Pc::with_another(), Pc::empty());
    let relay = copy.follow(&main);
    let mut events = copy.events();
    assert_eq!(events.next().unwrap().1["role"], "copy");
    let queue = Connection::open(copy.file("queue.db")).unwrap();
    let higher = "UPDATE machine SET replaced = 1, seen = 1";
    assert_eq!(queue.execute(higher, []).unwrap(), 1);
    drop(queue);
    let budget = Connection::open(copy.budget()).unwrap();
    budget.execute_batch("BEGIN IMMEDIATE").unwrap();
    let (status, answer) = copy.ask("DELETE", "/v1/sync/main", &Value::Null);
    assert!(status >= 400, "{answer}");
    budget.execute_batch("ROLLBACK").unwrap();

    let told = events.find(|(name, _)| name == "sync").unwrap().1;
    assert_eq!(told["role"], "main", "{told}");
    assert_eq!(copy.sync(), told);
    let (asked, before) = (relay.passed().len(), copy.log());
    main.assign(1);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(copy.log(), before);
    copy.assign(5);
    assert_eq!(copy.log().len(), before.len() + 1);
    copy.adds_up();
    assert_eq!(relay.passed().len(), asked);
}

/// Whoever tries another file and is refused has the main server from before, and saw nothing of it.
#[test]
fn a_connect_that_is_refused_changes_nothing_for_the_one_before() {
    let (main, other, copy) = (Pc::with_another(), Pc::with_the_sample(), Pc::empty());
    let relay = copy.follow(&main);
    let mut events = copy.events();
    assert_eq!(events.next().unwrap().0, "sync");
    let before = copy.sync();
    let (status, answer) = copy.connect_with(&other.device_for(other.network()), false);
    assert_eq!((status, &answer["code"]), (409, &json!("needs_choice")));
    let (status, _) = copy.connect_with("nowhere.kanz".as_ref(), false);
    assert_eq!(status, 409);
    assert_eq!(copy.sync(), before);
    main.assign(1);
    copy.gets_all_of(&main);
    // It may be told again how it is, and nobody is told that it is another way. That the copy has the change can
    // be told before the change itself.
    let mut after = before.clone();
    after["synced"]["version"] = json!(main.version());
    for (name, told) in events.by_ref().take_while(|(name, _)| name != "change") {
        let is_right = name == "sync" && [&before, &after].contains(&&told);
        assert!(is_right, "{name}: {told}\nbefore: {before}");
    }
    copy.is_like(&main);
    assert_eq!(asked_for(&relay, "/v1/copy/file"), 1, "only as it joined");
}

/// The copy puts the budget of `main` in the place of its own, which was replaced more often. It says
/// hello again after that, and `main` is still the main server.
fn a_higher_count_stays_with_the_budget_that_goes(copy: &Pc, main: &Pc) {
    let (gone, new) = (copy.counts(), main.counts());
    assert!(gone.0 > new.0, "{gone:?} {new:?}");
    let relay = Relay::start(main.network()).unwrap();
    let (status, answer) = copy.connect_with(&main.device_for(relay.address()), true);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(copy.counts(), new);

    let hellos = || asked_for(&relay, "/v1/copy/hello");
    let before = hellos();
    relay.cut();
    until("it says hello again", || hellos() > before);
    until("it is connected", || copy.state() == "connected");
    assert_eq!(copy.sync_now()["state"], "connected");
    assert_eq!(main.counts(), new, "it was told of no other count");
    main.assign(3);
    copy.gets_all_of(main);
    copy.is_like(main);
    assert_eq!(asked_for(&relay, "/v1/copy/file"), 1);
}

/// R41: a count is of one budget. Told of the count of another one, a main server that nobody replaced
/// would stop for good.
#[test]
fn a_restored_budget_that_goes_takes_its_count_with_it() {
    let (main, mut copy) = (Pc::with_another(), Pc::with_another());
    copy.restores_itself();
    assert_eq!(copy.counts(), (1, 1));
    a_higher_count_stays_with_the_budget_that_goes(&copy, &main);
}

/// R41, R42: the same for a count that came from the main server before.
#[test]
fn a_copy_that_joins_another_budget_brings_no_count_of_the_old_one() {
    let (mut old, mut new, copy) = (Pc::with_another(), Pc::with_another(), Pc::empty());
    for _ in 0..3 {
        old.restores_itself();
    }
    new.restores_itself();
    let _relay = copy.follow(&old);
    assert_eq!((copy.counts(), new.counts()), ((3, 3), (1, 1)));
    a_higher_count_stays_with_the_budget_that_goes(&copy, &new);
}
