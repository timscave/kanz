//! The server changes to another file while a write of the page has no answer. The rules are those of
//! `docs/architecture/sync.md`.

use std::path::Path;

use jiff::tz::TimeZone;
use kanz_commands::{Caller, Clock, Commands, Limits};
use kanz_core::{Change, Snapshot};
use kanz_ops::{Code, Problem};
use kanz_wasm::{Answer, Call, Page, Start};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

fn over_the_wire<T: DeserializeOwned>(sent: &impl serde::Serialize) -> T {
    serde_json::from_str(&serde_json::to_string(sent).unwrap()).unwrap()
}

fn open(path: &Path) -> Commands {
    Commands::open(path, Clock::fixed(TimeZone::UTC, 0), Limits::default()).unwrap()
}

fn done(commands: &Commands, name: &str, input: Value) -> Value {
    commands.call(name, input, Caller::OWNER).unwrap()
}

/// A budget with two categories, which get their numbers in this order.
fn budget(path: &Path, categories: [&str; 2]) -> Commands {
    let commands = open(path);
    let account = json!({"name": "Current", "balance": 500});
    done(
        &commands,
        "start_budget",
        json!({"currency": "MAD", "account": account}),
    );
    let group = json!({"action": "add", "what": "group", "name": "Daily"});
    done(&commands, "manage_setup", group);
    for name in categories {
        let add = json!({"action": "add", "what": "category", "name": name, "group": "Daily"});
        done(&commands, "manage_setup", add);
    }
    commands
}

fn start(commands: &Commands) -> Start {
    over_the_wire(&commands.start().unwrap())
}

fn call(name: &str, input: Value) -> Call {
    Call {
        name: name.to_owned(),
        input,
    }
}

/// The budget that is shown is the whole of what a file holds.
fn shows(page: &Page, commands: &Commands) {
    assert_eq!(page.budget().snapshot(), commands.budget().snapshot());
}

fn add(category: Value, amount: i64) -> Value {
    json!({"category": category, "add": amount})
}

/// How the version of the answer stands to the one of the budget that was loaded meanwhile.
const BEHIND: [i64; 3] = [2, 0, -2];

/// A write that is sent and has no answer, on the first of two files.
struct Crossing {
    folder: tempfile::TempDir,
    one: Commands,
    page: Page,
    answer: Value,
}

impl Crossing {
    fn new(opened: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let one = budget(&folder.path().join("kanz.db"), ["Food", "Rent"]);
        for amount in 1..5 {
            done(&one, "assign", add(json!("Food"), amount));
        }
        let mut page = Page::new(start(&one), opened.to_owned());
        assert!(
            page.write(
                "key".to_owned(),
                call("assign", add(json!("Food"), 70)),
                None
            )
            .is_some()
        );
        let mut input = page.send("key").unwrap();
        input["patch"] = json!(true);
        let answer = done(&one, "assign", input);
        Self {
            folder,
            one,
            page,
            answer,
        }
    }

    fn version(&self) -> u64 {
        self.answer["version"].as_u64().unwrap()
    }

    fn answered(&mut self, opened: &str) {
        let patch: Option<Vec<Change>> = over_the_wire(&self.answer["patch"]);
        assert!(patch.is_some());
        self.page.answered("key", opened, self.version(), patch);
    }
}

/// R51, between two histories: nothing of the old budget is left, before and after the answer.
#[test]
fn an_answer_of_another_budget_changes_nothing() {
    for behind in BEHIND {
        let mut crossing = Crossing::new("a-1");
        let other = budget(&crossing.folder.path().join("two.db"), ["Garden", "Bikes"]);
        let wanted = crossing.version().checked_add_signed(-behind).unwrap();
        while other.budget().version < wanted {
            done(&other, "assign", add(json!("Garden"), 1));
        }
        assert_eq!(other.budget().version, wanted);

        crossing.page.load(start(&other), "b-2".to_owned());
        shows(&crossing.page, &other);
        crossing.answered("a-1");
        shows(&crossing.page, &other);
        let status = crossing.page.status();
        assert_eq!((status.opened, status.history), ("b-2", "b"));
        assert_eq!((status.version, status.lost), (wanted, false));

        // No write waits any more: what comes next is taken in at once.
        done(&other, "assign", add(json!("Bikes"), 3));
        let missed = other.missed(wanted).unwrap().unwrap();
        crossing.page.event(over_the_wire(&missed[0]));
        shows(&crossing.page, &other);
        assert!(crossing.page.send("key").is_err());
    }
}

/// R49, R51, between two files of one history: the write is in the budget that was loaded, once.
#[test]
fn an_answer_of_the_file_before_is_not_taken_twice() {
    for more in [0, 1, 3] {
        let mut crossing = Crossing::new("a-1");
        for _ in 0..more {
            done(&crossing.one, "assign", add(json!("Rent"), 1));
        }
        crossing.page.load(start(&crossing.one), "a-2".to_owned());
        crossing.answered("a-1");
        shows(&crossing.page, &crossing.one);
        let version = crossing.one.budget().version;
        assert_eq!(crossing.page.status().version, version);

        done(&crossing.one, "assign", add(json!("Rent"), 1));
        let missed = crossing.one.missed(version).unwrap().unwrap();
        crossing.page.event(over_the_wire(&missed[0]));
        shows(&crossing.page, &crossing.one);
    }
}

/// The answer may be the first that is heard of the next file (R51). The page keeps one file until the
/// other one is loaded.
#[test]
fn an_answer_of_a_file_that_is_not_loaded_yet_is_left_out() {
    let mut crossing = Crossing::new("a-1");
    let before: Snapshot = {
        let page = Page::new(
            {
                let copy = crossing.folder.path().join("copy.db");
                kanz_store::copy_file(crossing.one.path(), &copy).unwrap();
                let copy = open(&copy);
                done(&copy, "undo", json!({}));
                start(&copy)
            },
            "a-3".to_owned(),
        );
        page.budget().snapshot()
    };
    crossing.answered("a-2");
    let shown = crossing.page.budget().snapshot();
    assert_eq!(shown.category_months, before.category_months);
    crossing.page.load(start(&crossing.one), "a-2".to_owned());
    shows(&crossing.page, &crossing.one);
}

/// R52: a write of a form that was opened on another budget is neither shown nor sent.
#[test]
fn a_write_for_another_budget_is_not_shown_and_not_sent() {
    let folder = tempfile::tempdir().unwrap();
    let one = budget(&folder.path().join("kanz.db"), ["Food", "Rent"]);
    let other = budget(&folder.path().join("two.db"), ["Garden", "Bikes"]);
    let mut page = Page::new(start(&one), "a-1".to_owned());
    // This one waits behind another, and was never sent.
    let new = call(
        "manage_setup",
        json!({"action": "add", "what": "category", "name": "Fun", "group": "Daily"}),
    );
    let predicted = page.write("new".to_owned(), new, None).unwrap();
    let on_it = add(json!(predicted.record), 5);
    page.write("on it".to_owned(), call("assign", on_it.clone()), None);

    page.load(start(&other), "b-2".to_owned());
    shows(&page, &other);
    let first = other.budget().categories()[0].id;
    let late = call("assign", add(json!(first), 9));
    assert!(page.write("late".to_owned(), late, Some("a-1")).is_none());
    shows(&page, &other);
    for key in ["new", "on it", "late"] {
        let problem = page.send(key).unwrap_err();
        assert_eq!((problem.code, problem), (Code::Stale, replaced()));
        page.refused(key);
    }
    shows(&page, &other);
    // A number that the page made up for the old budget is none here.
    assert!(page.real(on_it).is_err());

    let now = call("assign", add(json!(first), 9));
    assert!(page.write("now".to_owned(), now, Some("b-1")).is_some());
    assert!(page.send("now").is_ok());
}

fn replaced() -> Problem {
    kanz_ops::replaced()
}

/// A record that was made on the file before keeps its number, also for the form that is open on it.
#[test]
fn what_was_made_on_the_file_before_is_found_on_the_next() {
    let folder = tempfile::tempdir().unwrap();
    let one = budget(&folder.path().join("kanz.db"), ["Food", "Rent"]);
    let mut page = Page::new(start(&one), "a-1".to_owned());
    let new = call(
        "manage_setup",
        json!({"action": "add", "what": "category", "name": "Fun", "group": "Daily"}),
    );
    let predicted = page.write("new".to_owned(), new, None).unwrap();
    let mut input = page.send("new").unwrap();
    input["patch"] = json!(true);
    let answer = done(&one, "manage_setup", input);
    page.load(start(&one), "a-2".to_owned());
    let version = answer["version"].as_u64().unwrap();
    page.answered("new", "a-1", version, over_the_wire(&answer["patch"]));

    let on_it = add(json!(predicted.record), 5);
    assert_eq!(
        page.real(on_it.clone()).unwrap()["category"],
        answer["record"]
    );
    let asked = page.read(call("get_category", json!({"category": predicted.record})));
    let Answer::Ok(found) = asked else {
        panic!("{asked:?}")
    };
    assert_eq!(found["category"]["name"], "Fun");
}

/// R20, R52: the versions of two files of one history are in two ranges, so the next file may have a
/// lower one. It has the record all the same, and the page finds it by the number it made up.
#[test]
fn what_was_made_is_found_on_a_file_with_a_lower_version() {
    let folder = tempfile::tempdir().unwrap();
    let one = budget(&folder.path().join("kanz.db"), ["Food", "Rent"]);
    let mut page = Page::new(start(&one), "a-1".to_owned());
    let new = call(
        "manage_setup",
        json!({"action": "add", "what": "category", "name": "Fun", "group": "Daily"}),
    );
    let predicted = page.write("new".to_owned(), new, None).unwrap();
    let mut input = page.send("new").unwrap();
    input["patch"] = json!(true);
    let answer = done(&one, "manage_setup", input);
    let version = answer["version"].as_u64().unwrap();
    page.answered("new", "a-1", version, over_the_wire(&answer["patch"]));

    let mut next = start(&one);
    next.version = version - 2;
    page.load(next, "a-2".to_owned());
    assert_eq!(page.status().version, version - 2);
    let asked = page.read(call("get_category", json!({"category": predicted.record})));
    let Answer::Ok(found) = asked else {
        panic!("{asked:?}")
    };
    assert_eq!(found["category"]["name"], "Fun");
    let on_it = page.preview(&call("assign", add(json!(predicted.record), 5)));
    assert!(matches!(on_it, Answer::Ok(_)), "{on_it:?}");
}
