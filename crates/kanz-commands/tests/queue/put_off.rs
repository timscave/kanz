//! What the budget has by now and `queue.db` learns a moment later (R14): nobody waits for the disk because
//! of it, and nobody sees a difference.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kanz_commands::conflicts::Keep;
use kanz_commands::queue::{Begun, Found, Next};
use kanz_commands::{Caller, Door, Who};
use kanz_core::Id;
use kanz_ops::Code;
use kanz_store::{Numbers, RowState};
use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::conflicts::{CHANGED, SAVED, title};
use crate::{LAPTOP, NOW, Two, log, open};

/// The rows as the file has them: the state, the version and whether the input is still there.
fn in_the_file(budget: &Path) -> Vec<(String, Option<i64>, bool)> {
    let sql = Connection::open(budget.with_file_name("queue.db")).unwrap();
    let says = "SELECT state, version, input IS NOT NULL FROM queue ORDER BY position";
    let mut read = sql.prepare(says).unwrap();
    let all = read.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)));
    all.unwrap().map(Result::unwrap).collect()
}

fn row(state: RowState, version: Option<u64>) -> (String, Option<i64>, bool) {
    let has_input = matches!(state, RowState::Sent | RowState::Queued);
    let version = version.map(|version| i64::try_from(version).unwrap());
    (state.word().to_owned(), version, has_input)
}

impl Two {
    /// Has a change begin, as `kanz-sync` does for one that has its turn.
    fn begins(&self, name: &str, input: Value) -> Id {
        let asks = self.asks(name, input);
        match self.here().begin(&asks, None).unwrap().unwrap() {
            Begun::Sends(id, change) => {
                assert_eq!(change.based_on, self.here().budget().version);
                id
            }
            Begun::Found(_) => panic!("it is there already"),
        }
    }

    /// The computer stops now, and starts again with what the files have.
    fn stops_here(&mut self) -> TempDir {
        let folder = tempfile::tempdir().unwrap();
        for name in ["kanz.db", "queue.db"] {
            for name in [name.to_owned(), format!("{name}-wal")] {
                let from = self.path.with_file_name(&name);
                if from.exists() {
                    std::fs::copy(from, folder.path().join(name)).unwrap();
                }
            }
        }
        self.path = folder.path().join("kanz.db");
        // This writes what was put off into the files of before.
        self.here = Some(Arc::new(open(&self.path, self.limits)));
        folder
    }

    fn file(&self) -> PathBuf {
        self.path.clone()
    }
}

fn once() -> Value {
    json!({"category": "Groceries", "add": 5, "idempotency_key": "once"})
}

/// R12: `begin` is the one wait before it goes.
#[test]
fn a_change_that_goes_at_once_is_sent_from_the_start() {
    let two = Two::new();
    let id = two.begins("assign", once());
    assert_eq!(in_the_file(&two.file()), [row(RowState::Sent, None)]);
    assert_eq!(two.row(id).state, RowState::Sent);
    // A retry finds it, and so does whoever begins it once more.
    let asks = two.asks("assign", once());
    assert!(matches!(two.here().find(&asks), Ok(Some(Found::Queued(same))) if same == id));
    let again = two.here().begin(&asks, None).unwrap();
    assert!(matches!(again, Some(Begun::Found(Found::Queued(same))) if same == id));
    // It goes as what `next` would send.
    let Next::Send(change) = two.here().next(id, None, None).unwrap() else {
        panic!("it does not go");
    };
    let mut other = two.asks("assign", once());
    other.input["idempotency_key"] = json!("twice");
    let Some(Begun::Sends(_, also)) = two.here().begin(&other, None).unwrap() else {
        panic!("it does not go");
    };
    let but_the_key = |body: &Value| {
        let mut body = body.clone();
        body["idempotency_key"] = json!(null);
        body
    };
    assert_eq!(but_the_key(&also.body), but_the_key(&change.body));
    assert_eq!((also.door, also.based_on), (change.door, change.based_on));

    // R54: nothing begins for a main server that is not followed any more.
    let before = two.main();
    two.join();
    let mut late = two.asks("assign", once());
    late.input["idempotency_key"] = json!("late");
    assert!(two.here().begin(&late, Some(&before)).unwrap().is_none());
    assert_eq!(in_the_file(&two.file()).len(), 2);
}

/// R13, R14.
#[test]
fn a_row_is_over_for_everybody_before_the_file_says_so() {
    let two = Two::new();
    let id = two.begins("assign", once());
    let there = two.send(id, None).unwrap().unwrap();
    two.bring();
    assert_eq!(in_the_file(&two.file()), [row(RowState::Sent, None)]);

    let version = there["version"].as_u64();
    let found = two.row(id);
    assert_eq!(
        (found.state, found.version, found.input),
        (RowState::Saved, version, None)
    );
    assert_eq!(two.waits().queued, 0);
    assert_eq!(two.here().waiting().unwrap(), Vec::<Id>::new());
    assert!(matches!(two.here().next(id, None, None), Ok(Next::Over)));
    let machine = two.here().machine();
    let key = &found.key;
    assert_eq!(
        machine.queued_as(key).unwrap().unwrap().state,
        RowState::Saved
    );
    assert_eq!(
        machine.keys_without_a_version().unwrap(),
        Vec::<String>::new()
    );
    drop(machine);
    let answer = two.here().answer(id, false, true).unwrap().unwrap();
    assert_eq!(answer.value["change"], there["change"]);
    let asks = two.asks("assign", once());
    let Ok(Some(Found::Answered(again))) = two.here().find(&asks) else {
        panic!("it is over");
    };
    assert_eq!(again.value, answer.value);
    assert_eq!(two.here().holds().unwrap().synced_at, Some(NOW));

    two.here().machine().catch_up().unwrap();
    assert_eq!(in_the_file(&two.file()), [row(RowState::Saved, version)]);
    assert_eq!(two.row(id).version, version);
    assert_eq!(two.here().holds().unwrap().synced_at, Some(NOW));
    two.are_the_same();
}

/// The file does not take it: it stays put off, and is written with what comes next.
#[test]
fn what_cannot_be_written_now_stays_put_off() {
    let two = Two::new();
    let id = two.begins("assign", once());
    two.send(id, None).unwrap().unwrap();
    two.bring();
    let sql = Connection::open(two.file().with_file_name("queue.db")).unwrap();
    let full = "CREATE TRIGGER full BEFORE UPDATE ON queue WHEN new.state = 'saved'
                BEGIN SELECT RAISE(ABORT, 'no room'); END";
    sql.execute_batch(full).unwrap();
    for _ in 0..2 {
        assert!(two.here().machine().catch_up().is_err());
        assert_eq!(two.waits().queued, 0);
        assert_eq!(two.row(id).state, RowState::Saved);
    }
    sql.execute_batch("DROP TRIGGER full").unwrap();
    let second = two.begins("assign", json!({"category": "Groceries", "add": 6}));
    two.send(second, None).unwrap().unwrap();
    two.bring();
    two.here().machine().catch_up().unwrap();
    let states: Vec<_> = in_the_file(&two.file())
        .into_iter()
        .map(|one| one.0)
        .collect();
    assert_eq!(states, ["saved", "saved"]);
}

/// "When something fails": several changes of the log are there together and one of them is its own. The
/// computer stops after each write of it, and the change is made once.
#[test]
fn a_computer_that_stops_while_several_come_has_its_own_change_once() {
    for stops_after in [
        "queue.db knows the version",
        "kanz.db has them",
        "the row is over",
    ] {
        let mut two = Two::new();
        let before = two.here().budget().version;
        // The main server gets it when it has some others, as when an answer was `stale` on its way.
        let id = two.begins("assign", once());
        for add in 1..=3 {
            two.there("assign", json!({"category": "Groceries", "add": add}));
            if add == 2 {
                let Next::Send(change) = two.here().next(id, None, None).unwrap() else {
                    panic!("it does not go");
                };
                let mut body = change.body;
                body["based_on"] = json!(two.there.budget().version);
                let device = Caller {
                    door: Door::App,
                    who: Who::Device(LAPTOP),
                };
                two.there.call("assign", body, device).unwrap();
            }
        }
        let all = log(&two.there, before);
        assert_eq!(all.len(), 4);
        let joined = two.here().holds().unwrap().joined.unwrap();
        let own = Some(before + 3);
        if stops_after == "queue.db knows the version" {
            let cut = "CREATE TEMP TRIGGER cut BEFORE INSERT ON applications
                       BEGIN SELECT RAISE(ROLLBACK, 'cut'); END";
            two.here().store().connection().execute_batch(cut).unwrap();
            assert!(two.here().accept(&joined, &all, Some(NOW)).is_err());
            assert_eq!(two.waits().queued, 1, "it is not here yet");
        } else {
            two.here().accept(&joined, &all, Some(NOW)).unwrap();
            assert_eq!(two.waits().queued, 0);
        }
        if stops_after == "the row is over" {
            two.here().machine().catch_up().unwrap();
        }
        let is_over = stops_after == "the row is over";
        let expected = if is_over {
            row(RowState::Saved, own)
        } else {
            row(RowState::Sent, None)
        };
        assert_eq!(in_the_file(&two.file()), [expected], "{stops_after}");

        let _folder = two.stops_here();
        let holds = two.here().holds().unwrap();
        let follows = holds.follows.unwrap().last.unwrap().version;
        assert_eq!(follows, before + 4, "{stops_after}: R10");
        let here = holds.last.unwrap().version;
        if stops_after == "queue.db knows the version" {
            assert_eq!(here, before);
            assert_eq!(two.waits().queued, 1);
        } else {
            // R14: the start looked for it.
            assert_eq!(here, before + 4);
            assert_eq!(in_the_file(&two.file()), [row(RowState::Saved, own)]);
        }
        assert_eq!(two.here().check().unwrap(), Vec::<String>::new());
        two.bring();
        let asks = two.asks("assign", once());
        let Ok(Some(Found::Answered(answer))) = two.here().find(&asks) else {
            panic!("{stops_after}: it is made once more");
        };
        assert_eq!(answer.value["version"].as_u64(), own);
        assert_eq!(two.waits().queued, 0);
        two.are_the_same();
    }
}

/// What a machine does before it is another one.
type Becomes = fn(&Two);

/// What needs the row to be right writes it first: a copy of `queue.db`, and a machine that stops to follow
/// or follows another one.
#[test]
fn what_was_put_off_is_written_before_the_machine_becomes_another() {
    let becomes: [(&str, Becomes); 3] = [
        ("it leaves", |two| {
            two.here().leave_main("Disconnected").unwrap();
        }),
        ("it follows another one", |two| two.join()),
        ("it stops", |_| {}),
    ];
    for (what, does) in becomes {
        let mut two = Two::new();
        let id = two.begins("assign", once());
        let version = two.send(id, None).unwrap().unwrap()["version"].as_u64();
        two.bring();
        does(&two);
        if what == "it stops" {
            drop(two.here.take());
        }
        assert_eq!(
            in_the_file(&two.file()),
            [row(RowState::Saved, version)],
            "{what}"
        );
        two.start_again();
        assert_eq!(two.times("Assigned 5.00 to Groceries"), 1, "{what}");
        assert_eq!(two.waits().queued, 0, "{what}");
        let times = log(two.here(), 0);
        let times = times
            .iter()
            .filter(|one| one.change.did == "Assigned 5.00 to Groceries");
        assert_eq!(times.count(), 1, "{what}");
    }
}

/// R21: what comes next may need the number that it got, so the row is written at once.
#[test]
fn a_row_that_something_may_need_is_written_at_once() {
    let mut two = Two::new();
    let offline = two.here.as_ref().unwrap().go_offline().unwrap();
    two.here = Some(Arc::new(offline));
    let add = json!({
        "action": "add", "what": "account", "kind": "cash", "name": "Holiday cash", "balance": 500,
    });
    let made = two
        .here()
        .call("manage_setup", add, Caller::OWNER)
        .unwrap_or_else(|problem| panic!("{problem}"));
    let temporary = made["record"].as_i64().unwrap();
    assert!(temporary >= Numbers::TEMPORARY.record);
    let id = two.here().waiting().unwrap()[0];
    let there = two.send(id, None).unwrap().unwrap();
    two.bring();
    let version = there["version"].as_u64();
    assert_eq!(in_the_file(&two.file()), [row(RowState::Saved, version)]);
}

/// R14, R29: a change is saved and its row does not say so yet. Others change the same record after it, and a
/// person comes back to an older change of it that they had left out. The one that is saved is no conflict.
#[test]
fn a_change_that_is_saved_is_no_conflict_whatever_comes_after_it() {
    let mut two = Two::new();
    two.away();
    let taxi = two.transaction("Taxi");
    let left_out = two.adds("edit_transaction", title(taxi, "Cab"));
    two.there("edit_transaction", title(taxi, "Minicab"));
    two.away_again();
    assert_eq!(two.is(left_out), CHANGED);
    two.keeps_theirs(left_out);
    two.back();
    let before = two.here().budget().version;

    let id = two.begins("edit_transaction", title(taxi, "Van"));
    two.send(id, None).unwrap().unwrap();
    two.bring();
    two.there("edit_transaction", title(taxi, "Bus"));
    two.bring();
    let is_put_off = |two: &Two| in_the_file(&two.file()).contains(&row(RowState::Sent, None));
    assert!(is_put_off(&two));
    assert_eq!((two.is(id), two.list()), (SAVED, Vec::new()));

    // They have the list from before in front of them, so they are asked again.
    let refused = two.settles(left_out, Keep::Mine, Some(before));
    assert_eq!(refused.unwrap_err().code, Code::Stale);
    assert!(!is_put_off(&two), "it is written first");
    for _ in 0..2 {
        assert_eq!((two.is(left_out), two.is(id)), (CHANGED, SAVED));
        assert_eq!(two.waits().conflicts, 1);
        let [only] = &two.list()[..] else {
            panic!("one is asked about")
        };
        assert_eq!(only.conflict, left_out);
        two.start_again();
    }
    two.are_the_same();
}
