//! The queue in `queue.db`. The rules are those of `docs/architecture/sync.md`.

#[path = "common/inputs.rs"]
mod inputs;

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use kanz_core::{Assignment, Category, Change, Entity, Money, Transaction};
use kanz_store::{
    Asks, Did, Does, MACHINE_FILE, Machine, QueueRow, Queued, Replacement, RowState, Store,
    Subject, Told, Touch, Waiting, Why, copy_file, new_file, open_here, open_to_replace,
};
use rusqlite::Connection;

use inputs::Plain;

const OF_0_2_0: &str = include_str!("files/budget-0.2.0.sql");
const WHEN: &str = "2026-12-15-1";
/// What a person wrote, and nobody else reads.
const PRIVATE: &str = "A present for Sam";

struct Folder(tempfile::TempDir);

impl Folder {
    fn new() -> Self {
        let folder = Self(tempfile::tempdir().unwrap());
        let old = Connection::open(folder.file("kanz.db")).unwrap();
        old.execute_batch(OF_0_2_0).unwrap();
        folder
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn open(&self) -> (Machine, Store) {
        let (machine, store) = open_here(&self.file("kanz.db"), WHEN).unwrap();
        (machine, store.unwrap())
    }
}

fn assigned(amount: i64) -> Change {
    Change::new(Assignment {
        category: 14,
        month: "2026-12".parse().unwrap(),
        amount: Money::units(amount),
    })
}

fn change(key: &str) -> Queued {
    Queued {
        key: key.into(),
        format: 1,
        operation: "assign".into(),
        input: format!(r#"{{"add":300,"category":14,"note":"{PRIVATE}"}}"#),
        request: format!("assign {PRIVATE}"),
        reason: Some("Why".into()),
        made_at: 1_797_325_918,
        made_on: "2026-12-15".parse().unwrap(),
        door: "mcp".into(),
        connection: Some(1),
        did: Did {
            based_on: 849,
            did: "Assigned 300.00 to Groceries".into(),
            effect: "{}".into(),
            touches: vec![Touch::of(&assigned(300), Does::Adds)],
        },
    }
}

fn state(machine: &Machine, key: &str) -> (RowState, Option<u64>, bool) {
    let row = machine.queued_as(key).unwrap().unwrap();
    (row.state, row.version, row.input.is_some())
}

/// R12, R16.
#[test]
fn what_waits_comes_back_in_its_order_after_a_start() {
    let folder = Folder::new();
    let (machine, store) = folder.open();
    assert_eq!(machine.how_many_wait().unwrap(), Waiting::default());
    let ids: Vec<_> = ["m/one", "m/two", "m/three"]
        .map(|key| machine.queue(&change(key)).unwrap())
        .into();
    machine.mark_sent(ids[0]).unwrap();
    assert!(
        machine.queue(&change("m/two")).is_err(),
        "a key is there once"
    );
    drop((machine, store));

    let (machine, _) = folder.open();
    let waiting = machine.waiting().unwrap();
    let found: Vec<_> = waiting.iter().map(|row| (row.id, row.state)).collect();
    let queued = RowState::Queued;
    assert_eq!(
        found,
        [(ids[0], RowState::Sent), (ids[1], queued), (ids[2], queued)]
    );
    let (row, sent) = (&waiting[1], change("m/two"));
    assert_eq!(row.input.as_deref(), Some(&*sent.input));
    assert_eq!((&row.request, &row.reason), (&sent.request, &sent.reason));
    assert_eq!((row.made_at, row.made_on), (sent.made_at, sent.made_on));
    assert_eq!(
        (&row.door, &row.did, row.format),
        (&sent.door, &sent.did, 1)
    );
    assert_eq!(machine.how_many_wait().unwrap().queued, 3);

    // The number of one that is gone is never used again (R31).
    machine.was_refused(ids[2]).unwrap();
    assert!(machine.queued(ids[2]).unwrap().is_none());
    assert!(machine.queue(&change("m/three")).unwrap() > ids[2]);
}

/// R14.
#[test]
fn a_row_is_over_when_the_budget_has_its_change() {
    let folder = Folder::new();
    let (machine, store) = folder.open();
    let is_over = |key, version, at| {
        let over = machine.is_over(store.connection(), key, version, at);
        over.unwrap().is_some()
    };
    let add = |key| machine.queue(&change(key)).unwrap();
    machine.mark_sent(add("m/sent")).unwrap();
    add("m/queued");
    let why = r#"{"code":"stale"}"#;
    machine
        .set_aside(add("m/aside"), Why::Changed, why, &|_| BTreeSet::new())
        .unwrap();
    machine.had_nothing_to_do(add("m/nothing"), 5).unwrap();
    assert_eq!(state(&machine, "m/nothing"), (RowState::Saved, None, false));
    assert_eq!(
        machine.how_many_wait().unwrap(),
        Waiting {
            queued: 2,
            conflicts: 1
        }
    );

    for (key, becomes) in [
        ("m/sent", RowState::Saved),
        ("m/queued", RowState::Dropped),
        ("m/aside", RowState::Dropped),
        ("m/nothing", RowState::Saved),
    ] {
        assert!(is_over(key, 850, 9));
        assert_eq!(state(&machine, key), (becomes, Some(850), false), "{key}");
        assert!(!is_over(key, 850, 10), "once is enough");
        let row = machine.queued_as(key).unwrap().unwrap();
        assert_eq!((row.why, row.problem), (None, None), "{key}");
    }
    assert!(!is_over("m/of somebody else", 851, 9));
    assert_eq!(
        machine.keys_without_a_version().unwrap(),
        Vec::<String>::new()
    );
}

/// R14: only a row that was sent and that nothing else needs is written later. Until then this machine says of
/// it what the file will say.
#[test]
fn a_row_that_nothing_needs_is_over_before_the_file_has_it() {
    let folder = Folder::new();
    let (machine, store) = folder.open();
    let add = |key| machine.queue(&change(key)).unwrap();
    machine.mark_sent(add("m/first")).unwrap();
    machine.queue_as_sent(&change("m/sent")).unwrap();
    add("m/queued");
    machine
        .set_aside(add("m/aside"), Why::Changed, r#"{"code":"stale"}"#, &|_| {
            BTreeSet::new()
        })
        .unwrap();
    machine.had_nothing_to_do(add("m/nothing"), 5).unwrap();
    let in_the_file = |key: &str| {
        let queue = Connection::open(folder.file(MACHINE_FILE)).unwrap();
        let state = "SELECT state FROM queue WHERE key = ?1";
        let state: String = queue.query_row(state, [key], |row| row.get(0)).unwrap();
        state
    };
    let queued = || machine.how_many_wait().unwrap().queued;
    assert_eq!(queued(), 3);
    for key in ["m/queued", "m/aside", "m/nothing", "m/of somebody else"] {
        assert!(!machine.is_over_soon(key, 852, 9).unwrap(), "{key}");
    }
    assert_eq!(queued(), 3);
    for (key, version) in [("m/first", 850), ("m/sent", 851)] {
        for _ in 0..2 {
            assert!(machine.is_over_soon(key, version, 9).unwrap());
        }
        assert_eq!(
            state(&machine, key),
            (RowState::Saved, Some(version), false)
        );
        assert_eq!(in_the_file(key), "sent");
    }
    assert_eq!(queued(), 1);
    machine.catch_up().unwrap();
    for key in ["m/first", "m/sent"] {
        assert_eq!((queued(), &*in_the_file(key)), (1, "saved"));
    }
    assert_eq!(
        state(&machine, "m/sent"),
        (RowState::Saved, Some(851), false)
    );
    // What is written at once has the others written before it.
    machine.queue_as_sent(&change("m/last")).unwrap();
    assert!(machine.is_over_soon("m/last", 852, 9).unwrap());
    let released = machine.is_over(store.connection(), "m/queued", 853, 9);
    assert_eq!(released.unwrap(), Some(Vec::new()));
    assert_eq!((queued(), &*in_the_file("m/last")), (0, "saved"));
    machine.catch_up().unwrap();
}

/// R14, R43: what the main server has is written before a copy takes its place, or a crash right after that
/// would make it once more.
#[test]
fn what_was_put_off_is_written_before_a_copy_is_the_main_server() {
    let folder = Folder::new();
    let (machine, mut store) = folder.open();
    machine.queue_as_sent(&change("m/sent")).unwrap();
    assert!(machine.is_over_soon("m/sent", 850, 9).unwrap());
    let in_the_file = || {
        let queue = Connection::open(folder.file(MACHINE_FILE)).unwrap();
        let state = "SELECT state FROM queue";
        queue.query_row(state, [], |row| row.get::<_, String>(0))
    };
    assert_eq!(in_the_file().unwrap(), "sent");
    machine
        .take_over(&mut store, 0, 11, "Became the main server")
        .unwrap();
    assert_eq!(in_the_file().unwrap(), "saved");
}

/// R23, R24.
#[test]
fn a_row_knows_what_it_touches() {
    let folder = Folder::new();
    let (machine, store) = folder.open();
    let categories = store.budget();
    let category: Category = categories.categories()[0].clone();
    let mut row = change("m/one");
    row.did.touches = vec![
        Touch::of(&assigned(300), Does::Adds),
        Touch::of(&Change::remove(category.clone()), Does::Replaces),
        Touch::of(&Change::new(category.clone()), Does::Makes),
        Touch {
            on: Subject::TransactionsOf(3),
            does: Does::Replaces,
        },
    ];
    let id = machine.queue(&row).unwrap();
    assert_eq!(machine.queued(id).unwrap().unwrap().did, row.did);
    let queue = Connection::open(folder.file(MACHINE_FILE)).unwrap();
    let text: String = queue
        .query_row("SELECT touches FROM queue", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        text,
        format!(
            r#"[["assignment",14,"2026-12","adds"],["category",{0},"replaces"],["category",{0},"makes"],["transactions",3,"replaces"]]"#,
            category.id
        )
    );

    let later = Did {
        based_on: 850,
        did: "Assigned 200.00 to Groceries".into(),
        effect: r#"{"month":"2026-12"}"#.into(),
        touches: vec![Touch::of(&assigned(200), Does::Replaces)],
    };
    machine.compared(id, &later).unwrap();
    assert_eq!(machine.queued(id).unwrap().unwrap().did, later);
}

/// R34.
#[test]
fn the_changes_of_an_app_are_counted_by_when_they_were_made() {
    let folder = Folder::new();
    let (machine, store) = folder.open();
    for (key, connection, at) in [("m/a", 1, 100), ("m/b", 1, 200), ("m/c", 2, 200)] {
        let one = Queued {
            connection: Some(connection),
            made_at: at,
            ..change(key)
        };
        machine.queue(&one).unwrap();
    }
    let budget = store.connection();
    machine.is_over(budget, "m/b", 850, 300).unwrap();
    let since = |connection, at| machine.queued_since(connection, at).unwrap();
    assert_eq!((since(1, 0), since(1, 100), since(1, 200)), (2, 1, 0));
    assert_eq!((since(2, 0), since(3, 0)), (1, 0));
}

/// A budget with the identity of `folder` or another one takes its place.
fn replaced(folder: &Folder, same_budget: bool, same_history: bool) {
    let (machine, here) = open_to_replace(&folder.file("kanz.db"), WHEN).unwrap();
    drop(here);
    let new = new_file(&folder.file("kanz.db"));
    copy_file(&folder.file("kanz.db"), &new).unwrap();
    let store = Store::open_copy(&new, None).unwrap();
    let identity = match same_budget {
        true => store.identity().to_owned(),
        false => "that of another budget".to_owned(),
    };
    store
        .connection()
        .execute("UPDATE budget SET identity = ?1", [&identity])
        .unwrap();
    store.close().unwrap();
    let by = Replacement {
        identity: &identity,
        replaced: 1,
        apart: (!same_history).then_some(&Plain as _),
        here: None,
        follows: None,
        queue: None,
        at: 1,
        did: "Restored",
    };
    machine.replace(&folder.file("kanz.db"), &by, WHEN).unwrap();
}

/// R44: a row belongs to the budget it was made in. What names nothing from after the last version that both
/// have goes on waiting.
#[test]
fn a_change_goes_to_another_history_only_as_what_it_was() {
    let with_rows = || {
        let folder = Folder::new();
        let (machine, store) = folder.open();
        for key in ["m/queued", "m/sent", "m/over", "m/later", "m/never"] {
            let mut one = change(key);
            if key == "m/never" {
                // Nobody ever gave this number.
                one.input = r#"{"transaction":3999}"#.to_owned();
            }
            let id = machine.queue(&one).unwrap();
            if key == "m/sent" || key == "m/over" {
                machine.mark_sent(id).unwrap();
            }
        }
        let budget = store.connection();
        let version = store.budget().version;
        machine.is_over(budget, "m/over", version, 9).unwrap();
        machine.is_over(budget, "m/later", 8500, 9).unwrap();
        (folder, version)
    };
    let (same, version) = with_rows();
    replaced(&same, true, true);
    assert_eq!(same.open().0.waiting().unwrap().len(), 3);

    let (other_history, _) = with_rows();
    replaced(&other_history, true, false);
    let (machine, _) = other_history.open();
    let waiting = machine.waiting().unwrap();
    let keys: Vec<_> = waiting.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["m/queued", "m/sent"]);
    assert!(waiting.iter().all(|row| row.did.based_on <= version));
    assert_eq!(state(&machine, "m/never"), (RowState::Conflict, None, true));
    assert_eq!(
        state(&machine, "m/over"),
        (RowState::Saved, Some(version), false)
    );
    // The backup does not have it, and nothing undoes a backup by itself (R45).
    assert_eq!(state(&machine, "m/later"), (RowState::Dropped, None, false));

    let (other_budget, _) = with_rows();
    replaced(&other_budget, false, false);
    let (machine, _) = other_budget.open();
    assert!(machine.queued_as("m/over").unwrap().is_none());
    assert_eq!(machine.how_many_wait().unwrap(), Waiting::default());
}

/// R38, R44: a later version can read its words, and its numbers still mean nothing.
#[test]
fn a_change_that_waited_for_a_later_version_is_not_for_another_history() {
    let folder = Folder::new();
    let (machine, _) = folder.open();
    let one = Queued {
        // Nobody ever gave this number.
        input: r#"{"transaction":3999}"#.to_owned(),
        ..change("m/one")
    };
    machine.queue(&one).unwrap();
    let told = Told {
        unreadable: "{}",
        readable_again: "{}",
    };
    let uses_none = |_: &QueueRow| BTreeSet::new();
    machine.bring_to(2, told, |_| None, &uses_none).unwrap();
    drop(machine);
    replaced(&folder, true, false);
    let (machine, _) = folder.open();
    let bring = |asks: &Asks| {
        Some(Asks {
            format: 3,
            ..asks.clone()
        })
    };
    machine.bring_to(3, told, bring, &uses_none).unwrap();
    let queue = Connection::open(folder.file(MACHINE_FILE)).unwrap();
    let why = |row: &rusqlite::Row<'_>| row.get::<_, String>(0);
    let why = queue.query_row("SELECT why FROM queue", [], why).unwrap();
    assert_eq!(why, "unreadable");
}

/// What was asked is private: it is in a file for its owner alone, and in nothing that is printed.
#[test]
fn what_was_asked_stays_in_the_file() {
    let folder = Folder::new();
    let (machine, _store) = folder.open();
    let one = change("m/one");
    let id = machine.queue(&one).unwrap();
    let row = machine.queued(id).unwrap().unwrap();
    assert!(!format!("{one:?} {row:?}").contains(PRIVATE));
    for name in [MACHINE_FILE, "queue.db-wal", "queue.db-shm"] {
        let mode = std::fs::metadata(folder.file(name))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{name}");
    }
    let queue = Connection::open(folder.file(MACHINE_FILE)).unwrap();
    queue.execute("UPDATE queue SET touches = 'x'", []).unwrap();
    let unreadable = machine.queued(id).unwrap_err();
    assert!(!format!("{unreadable} {unreadable:?}").contains(PRIVATE));
}

/// `queue.db` of a machine from before there was a queue.
#[test]
fn a_machine_without_a_queue_gets_one() {
    let folder = Folder::new();
    let (machine, store) = folder.open();
    let standing = machine.standing().unwrap();
    drop((machine, store));
    let queue = Connection::open(folder.file(MACHINE_FILE)).unwrap();
    queue
        .execute_batch(
            "DROP TABLE queue; DROP TABLE numbers;
             ALTER TABLE machine DROP COLUMN main_name;
             ALTER TABLE machine DROP COLUMN old_name;
             ALTER TABLE machine DROP COLUMN heard;
             PRAGMA user_version = 2;",
        )
        .unwrap();
    drop(queue);
    let (machine, _store) = folder.open();
    assert_eq!(machine.standing().unwrap(), standing);
    machine.queue(&change("m/one")).unwrap();
    // R3: a copy of it would have the token of the main server.
    assert!(!folder.file("queue.db.version-2").exists());
}

/// R24, R25.
#[test]
fn the_log_says_what_others_did_to_a_record() {
    let folder = Folder::new();
    let (_, store) = folder.open();
    let sql = store.connection();
    let (version, transaction): (u64, Transaction) = {
        let found = "SELECT version, after FROM application_rows
             WHERE entity = 'transaction' AND after IS NOT NULL ORDER BY version DESC LIMIT 1";
        sql.query_row(found, [], |row| {
            let after: String = row.get(1)?;
            let version: i64 = row.get(0)?;
            Ok((
                version.unsigned_abs(),
                serde_json::from_str(&after).unwrap(),
            ))
        })
        .unwrap()
    };
    let done_to = |on, after| kanz_store::log::done_to(sql, on, after).unwrap();
    let done = |after| done_to(Subject::Record(Entity::Transaction, transaction.id), after);
    assert_eq!(done(version - 1).len(), 1);
    assert_eq!(done(version - 1)[0].version, version);
    assert_eq!(done(version).len(), 0);
    let within = |account, after| done_to(Subject::TransactionsOf(account), after).len();
    assert_eq!(within(transaction.account, version - 1), 1);
    assert_eq!(within(transaction.account, version), 0);
    assert_eq!(within(999, 0), 0);
    let key = |key: Option<&str>, version: u64| {
        let set = "UPDATE applications SET idempotency_key = ?1 WHERE version = ?2";
        let version = i64::try_from(version).unwrap();
        sql.execute(set, rusqlite::params![key, version]).unwrap();
    };
    key(Some("m/one"), version);
    assert_eq!(done(version - 1)[0].key.as_deref(), Some("m/one"));
    // Several that were done at once have the key of the last one.
    key(None, version);
    let after = "INSERT INTO applications (version, change_id, kind, at, idempotency_key, stamp)
         SELECT version + 100, change_id, 'undo', at, 'm/later', 'x' FROM applications
         WHERE version = ?1";
    sql.execute(after, [i64::try_from(version).unwrap()])
        .unwrap();
    assert_eq!(done(version - 1)[0].key.as_deref(), Some("m/later"));
    // What the budget does by itself is in nobody's way.
    sql.execute("UPDATE changes SET automatic = 1", []).unwrap();
    assert_eq!(done(version - 1).len(), 0);
}
