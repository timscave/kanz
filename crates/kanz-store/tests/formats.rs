//! What waits in the queue is brought to the data format of this version (R38 in
//! `docs/architecture/sync.md`). The formats here are made up.

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use kanz_core::{Category, Change, Entity};
use kanz_store::{
    Asks, Did, Does, Follows, Last, MACHINE_FILE, Machine, MainServer, QueueRow, Queued, RowState,
    Subject, Told, Touch, Why, copy_before_format, file_version, open_here, open_reader,
};
use rusqlite::Connection;

const WHEN: &str = "2026-12-15-1";
const TOKEN: &str = "kanz_device_of_the_main_server";
const HASH: &str = "the hash of the token of a script";
const TOLD: Told<'_> = Told {
    unreadable: r#"{"message":"unreadable"}"#,
    readable_again: r#"{"message":"again"}"#,
};
const OLD: &str = r#"{"payee":"Marjane"}"#;
const NEW: &str = r#"{"title":"Marjane"}"#;

struct Folder(tempfile::TempDir);

impl Folder {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn open(&self) -> Machine {
        open_here(&self.file("kanz.db"), WHEN).unwrap().0
    }

    fn budget(&self) -> Connection {
        open_reader(&self.file("kanz.db")).unwrap()
    }

    fn sql(&self) -> Connection {
        Connection::open(self.file(MACHINE_FILE)).unwrap()
    }

    fn copy(&self, format: i64) -> PathBuf {
        copy_before_format(&self.file(MACHINE_FILE), format)
    }

    /// The names of the copies that were made, and of anything that is left of making them.
    fn copies(&self) -> Vec<String> {
        let all = std::fs::read_dir(self.0.path()).unwrap();
        let all = all.map(|one| one.unwrap().file_name().into_string().unwrap());
        let mut all: Vec<_> = all.filter(|name| name.contains("format")).collect();
        all.sort();
        all
    }

    /// The key and the input of each row of a copy.
    fn asked(&self, copy: &str) -> Vec<(String, String)> {
        let sql = Connection::open(self.file(copy)).unwrap();
        let mut read = sql
            .prepare("SELECT key, input FROM queue ORDER BY position")
            .unwrap();
        let all = read.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
        all.unwrap().map(Result::unwrap).collect()
    }

    /// The state, the format, the operation, the input, the reason and the refusal of each row.
    fn rows(&self) -> Vec<[String; 6]> {
        rows(&self.sql())
    }
}

fn rows(sql: &Connection) -> Vec<[String; 6]> {
    let says = "SELECT state, format, operation, coalesce(input, ''), coalesce(why, ''),
         coalesce(problem, '') FROM queue ORDER BY position";
    let mut read = sql.prepare(says).unwrap();
    let all = read.query_map([], |row| {
        let format: i64 = row.get(1)?;
        Ok([
            row.get(0)?,
            format.to_string(),
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
            row.get(5)?,
        ])
    });
    all.unwrap().map(Result::unwrap).collect()
}

fn queue(machine: &Machine, key: &str, format: i64, input: &str) -> i64 {
    let groceries = Change::new(Category {
        id: 14,
        group: 1,
        name: "Groceries".into(),
        position: 0,
        hidden: false,
        pinned: None,
        note: String::new(),
    });
    machine
        .queue(&Queued {
            key: key.into(),
            format,
            operation: "add_transaction".into(),
            input: input.into(),
            request: "add_transaction as it was asked".into(),
            reason: None,
            made_at: 1_797_325_918,
            made_on: "2026-12-15".parse().unwrap(),
            door: "app".into(),
            connection: None,
            did: Did {
                based_on: 849,
                did: "Spent 5.00 at Marjane".into(),
                effect: "{}".into(),
                touches: vec![Touch::of(&groceries, Does::Adds)],
            },
        })
        .unwrap()
}

/// No input here has a temporary number.
fn uses_none(_: &QueueRow) -> BTreeSet<i64> {
    BTreeSet::new()
}

/// From format 1 to 2: `payee` is `title`. Anything else means nothing there.
fn bring(asks: &Asks) -> Option<Asks> {
    (asks.format == 1 && asks.input.contains("payee")).then(|| Asks {
        format: 2,
        operation: "add_one".into(),
        input: asks.input.replace("payee", "title"),
    })
}

fn row<'a>(state: &'a str, format: &'a str, operation: &'a str, input: &'a str) -> [&'a str; 4] {
    [state, format, operation, input]
}

/// R3, R38: whatever became of a change, as long as it has its input.
#[test]
fn every_change_that_has_its_input_is_brought_along() {
    let folder = Folder::new();
    let machine = folder.open();
    let add = |key| queue(&machine, key, 1, OLD);
    add("m/queued");
    machine.mark_sent(add("m/sent")).unwrap();
    machine
        .set_aside(
            add("m/aside"),
            Why::Changed,
            r#"{"code":"stale"}"#,
            &uses_none,
        )
        .unwrap();
    add("m/dropped");
    machine.mark_sent(add("m/saved")).unwrap();
    let budget = folder.budget();
    machine.is_over(&budget, "m/saved", 850, 9).unwrap();
    queue(&machine, "m/now", 2, NEW);
    let follows = Follows {
        main: MainServer {
            address: "http://100.64.0.10:4765".into(),
            token: TOKEN.into(),
        },
        last: Some(Last {
            version: 849,
            stamp: "s".into(),
        }),
    };
    machine.follow(&follows, 0, 1, "Connected").unwrap();
    machine.add_connection("Sheet", "token", HASH, 1).unwrap();
    let sql = folder.sql();
    sql.execute(
        "UPDATE queue SET state = 'dropped' WHERE key = 'm/dropped'",
        [],
    )
    .unwrap();
    let before = folder.rows();
    machine.bring_to(2, TOLD, bring, &uses_none).unwrap();

    let after = folder.rows();
    let short: Vec<_> = after
        .iter()
        .map(|[state, format, operation, input, ..]| row(state, format, operation, input))
        .collect();
    assert_eq!(
        short,
        [
            row("queued", "2", "add_one", NEW),
            row("sent", "2", "add_one", NEW),
            row("conflict", "2", "add_one", NEW),
            row("dropped", "2", "add_one", NEW),
            row("saved", "1", "add_transaction", ""),
            row("queued", "2", "add_transaction", NEW),
        ]
    );
    // A conflict keeps its own reason, and nothing else about a row is another one.
    assert_eq!(after[2][4..], before[2][4..]);
    let kept = machine.queued_as("m/sent").unwrap().unwrap();
    assert_eq!(kept.request, "add_transaction as it was asked");
    assert_eq!(kept.did.did, "Spent 5.00 at Marjane");

    // The copy has what was there, for its owner alone, and lets nobody in anywhere.
    let copy = folder.copy(1);
    let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let bytes = std::fs::read(&copy).unwrap();
    for secret in [TOKEN, HASH] {
        let is_there = |bytes: &[u8]| {
            let mut all = bytes.windows(secret.len());
            all.any(|part| part == secret.as_bytes())
        };
        assert!(!is_there(&bytes), "{secret}");
    }
    let copied = Connection::open(&copy).unwrap();
    assert_eq!(rows(&copied), before);
    assert_eq!(
        file_version(&copied).unwrap(),
        file_version(&folder.sql()).unwrap()
    );
    let names: Vec<_> = std::fs::read_dir(folder.0.path())
        .unwrap()
        .map(|one| one.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.contains("making"))
        .collect();
    assert_eq!(names, Vec::<String>::new());
    assert!(machine.follows().unwrap().is_some());

    // There is nothing left to do, so nothing is copied again.
    drop(copied);
    std::fs::remove_file(&copy).unwrap();
    machine.bring_to(2, TOLD, bring, &uses_none).unwrap();
    assert!(!copy.exists());
    assert_eq!(folder.rows(), after);
}

/// R38: it is set aside for a person, with its input as it was, and is never dropped.
#[test]
fn a_change_that_cannot_be_brought_along_is_kept_for_a_person() {
    let folder = Folder::new();
    let machine = folder.open();
    queue(&machine, "m/fine", 1, OLD);
    queue(&machine, "m/lost", 1, "{}");
    let sent = queue(&machine, "m/sent", 1, "{}");
    machine.mark_sent(sent).unwrap();
    queue(&machine, "m/later", 3, NEW);
    queue(&machine, "m/dropped", 1, "{}");
    let sql = folder.sql();
    sql.execute(
        "UPDATE queue SET state = 'dropped' WHERE key = 'm/dropped'",
        [],
    )
    .unwrap();
    machine.bring_to(2, TOLD, bring, &uses_none).unwrap();
    let aside = |state: &str, format: &str, input: &str| {
        let all = [
            state,
            format,
            "add_transaction",
            input,
            "unreadable",
            TOLD.unreadable,
        ];
        all.map(str::to_owned)
    };
    let after = folder.rows();
    assert_eq!(after[0][..2], ["queued", "2"]);
    assert_eq!(
        after[1..],
        [
            aside("conflict", "1", "{}"),
            aside("conflict", "1", "{}"),
            aside("conflict", "3", NEW),
            aside("dropped", "1", "{}"),
        ]
    );
    assert_eq!(machine.waiting().unwrap().len(), 1);
    assert_eq!(machine.how_many_wait().unwrap().conflicts, 3);

    // The next start knows it, and copies nothing.
    std::fs::remove_file(folder.copy(1)).unwrap();
    machine.bring_to(2, TOLD, bring, &uses_none).unwrap();
    assert!(!folder.copy(1).exists());
    assert_eq!(folder.rows(), after);

    let budget = folder.budget();
    // The log takes it out of the list when the main server had it all the same (R14). It is saved,
    // since this machine sent it.
    machine.is_over(&budget, "m/sent", 850, 9).unwrap();
    let row = machine.queued_as("m/sent").unwrap().unwrap();
    assert_eq!((row.state, row.version), (RowState::Saved, Some(850)));
    // Another machine sent this one.
    machine.is_over(&budget, "m/lost", 851, 9).unwrap();
    let row = machine.queued_as("m/lost").unwrap().unwrap();
    assert_eq!((row.state, row.version), (RowState::Dropped, Some(851)));
}

fn state(machine: &Machine, key: &str) -> RowState {
    machine.queued_as(key).unwrap().unwrap().state
}

/// Somebody went back to an earlier version with a change that it could not read, and updated again. The
/// budget went on without that change, so it is for a person to say whether it is still wanted.
#[test]
fn a_change_that_can_be_read_again_can_be_kept_again() {
    let folder = Folder::new();
    let machine = folder.open();
    let new = queue(&machine, "m/new", 2, NEW);
    let lost = queue(&machine, "m/numbers", 1, OLD);
    // R44: it names records that are others by now, and no format changes that.
    machine
        .set_aside(
            lost,
            Why::Unreadable,
            r#"{"message":"the numbers"}"#,
            &uses_none,
        )
        .unwrap();
    machine
        .mark_sent(queue(&machine, "m/sent", 2, NEW))
        .unwrap();
    let nothing = |_: &Asks| None;
    machine.bring_to(1, TOLD, nothing, &uses_none).unwrap();
    assert_eq!(folder.rows()[0][4..], ["unreadable", TOLD.unreadable]);

    // The version that reads it has other words for both refusals.
    let told = Told {
        unreadable: r#"{"message":"other words"}"#,
        readable_again: r#"{"message":"and again"}"#,
    };
    let bring = |asks: &Asks| {
        Some(Asks {
            format: 3,
            ..asks.clone()
        })
    };
    machine.bring_to(3, told, bring, &uses_none).unwrap();
    let rows = folder.rows();
    assert_eq!(rows[0][..2], ["conflict", "3"]);
    assert_eq!(rows[0][4..], ["refused", told.readable_again]);
    assert_eq!(rows[1][..2], ["conflict", "3"]);
    assert_eq!(rows[1][4..], ["unreadable", r#"{"message":"the numbers"}"#]);
    assert_eq!(rows[2][4..], rows[0][4..]);

    // The log brings the one that was sent before all of this.
    let budget = folder.budget();
    machine.is_over(&budget, "m/sent", 850, 9).unwrap();
    assert_eq!(state(&machine, "m/sent"), RowState::Saved);

    // A number in the other one stands for nothing by now. That has nothing to do with its format.
    let numbers = r#"{"message":"the numbers"}"#;
    machine
        .set_aside(new, Why::Unreadable, numbers, &uses_none)
        .unwrap();
    machine.bring_to(3, told, bring, &uses_none).unwrap();
    assert_eq!(folder.rows()[0][4..], ["unreadable", numbers]);

    // It is kept and sent, and then it cannot be read a second time.
    machine.keep(new, 850).unwrap();
    machine.mark_sent(new).unwrap();
    machine.bring_to(4, told, nothing, &uses_none).unwrap();
    // It is the last of the queue since it was kept.
    let last = folder.rows().pop().unwrap();
    assert_eq!(last[4..], ["unreadable", told.unreadable]);
    machine.is_over(&budget, "m/new", 851, 9).unwrap();
    assert_eq!(state(&machine, "m/new"), RowState::Saved);
}

/// What a version with the format 1 does: no step leads back to it.
fn bring_back(asks: &Asks) -> Option<Asks> {
    (asks.format == 1).then(|| asks.clone())
}

fn bring_on(asks: &Asks) -> Option<Asks> {
    match asks.format {
        2 => Some(asks.clone()),
        _ => bring(asks),
    }
}

/// Somebody goes back to the version before and updates again, more than once. What was asked first is
/// in a copy that nothing writes over, and each change can be kept in the end.
#[test]
fn going_back_and_forth_loses_nothing_that_was_asked() {
    let folder = Folder::new();
    let machine = folder.open();
    let (first, second) = (r#"{"payee":"Marjane"}"#, r#"{"payee":"Atlas"}"#);
    let asked = |key: &str, input: &str| (key.to_owned(), input.to_owned());
    queue(&machine, "m/first", 1, first);
    machine.bring_to(2, TOLD, bring_on, &uses_none).unwrap();
    assert_eq!(folder.copies(), ["queue.db.format-1"]);

    machine.bring_to(1, TOLD, bring_back, &uses_none).unwrap();
    assert_eq!(folder.rows()[0][..2], ["conflict", "2"]);
    // It is named by what is in it.
    assert_eq!(folder.copies(), ["queue.db.format-1", "queue.db.format-2"]);
    queue(&machine, "m/second", 1, second);

    machine.bring_to(2, TOLD, bring_on, &uses_none).unwrap();
    let rows = folder.rows();
    assert_eq!(rows[0][..4], ["conflict", "2", "add_one", NEW]);
    assert_eq!(rows[0][4..], ["refused", TOLD.readable_again]);
    assert_eq!(rows[1][..2], ["queued", "2"]);
    let key = machine.queued_as("m/first").unwrap().unwrap().key;
    assert_eq!(key, "m/first");
    assert_eq!(folder.asked("queue.db.format-1"), [asked("m/first", first)]);
    assert_eq!(
        folder.asked("queue.db.format-1-2"),
        [asked("m/first", NEW), asked("m/second", second)]
    );

    // From here on every copy that is needed is there.
    let once_more = || {
        machine.bring_to(1, TOLD, bring_back, &uses_none).unwrap();
        machine.bring_to(2, TOLD, bring_on, &uses_none).unwrap();
        folder.copies()
    };
    let copies = once_more();
    assert_eq!(
        copies,
        [
            "queue.db.format-1",
            "queue.db.format-1-2",
            "queue.db.format-2",
            "queue.db.format-2-2",
        ]
    );
    assert_eq!(once_more(), copies);
    let rows = folder.rows();
    let second = r#"{"title":"Atlas"}"#;
    for (row, input) in rows.iter().zip([NEW, second]) {
        assert_eq!(row[..4], ["conflict", "2", "add_one", input]);
        assert_eq!(row[4], "refused");
    }
    assert_eq!(folder.asked("queue.db.format-1"), [asked("m/first", first)]);
}

/// All of them or none: a start that fails in the middle leaves the queue as it was, and the next one
/// does all of it.
#[test]
fn a_queue_is_never_in_two_formats_after_a_failure() {
    let folder = Folder::new();
    let machine = folder.open();
    for key in ["m/one", "m/two", "m/three"] {
        queue(&machine, key, 1, OLD);
    }
    let before = folder.rows();
    folder
        .sql()
        .execute_batch(
            "CREATE TRIGGER fails BEFORE UPDATE ON queue WHEN old.key = 'm/two'
             BEGIN SELECT raise(ABORT, 'no'); END",
        )
        .unwrap();
    // One that cannot be read is no copy, and is left alone.
    std::fs::write(folder.copy(1), "damaged").unwrap();
    for _ in 0..3 {
        assert!(machine.bring_to(2, TOLD, bring, &uses_none).is_err());
        assert_eq!(folder.rows(), before);
        // Each start uses the copy of the first one.
        assert_eq!(
            folder.copies(),
            ["queue.db.format-1", "queue.db.format-1-2"]
        );
    }
    assert_eq!(std::fs::read(folder.copy(1)).unwrap(), b"damaged");
    folder.sql().execute_batch("DROP TRIGGER fails").unwrap();
    machine.bring_to(2, TOLD, bring, &uses_none).unwrap();
    assert!(folder.rows().iter().all(|row| row[1] == "2"));
}

/// A kind of record that went away, as the payees of 0.1.0 did, does not make a row unreadable.
#[test]
fn a_record_of_a_kind_that_is_gone_is_no_matter() {
    let folder = Folder::new();
    let machine = folder.open();
    let id = queue(&machine, "m/one", 1, OLD);
    let touches = |touches: &str| {
        let sql = folder.sql();
        sql.execute("UPDATE queue SET touches = ?1", [touches])
            .unwrap();
        machine.queued(id)
    };
    let row = touches(r#"[["payee", 3, "replaces"], ["category", 14, "adds"]]"#);
    let left = Touch {
        on: Subject::Record(Entity::Category, 14),
        does: Does::Adds,
    };
    assert_eq!(row.unwrap().unwrap().did.touches, [left]);
    for damaged in [
        "x",
        r#"[["category", 14]]"#,
        r#"[[14, "category", "adds"]]"#,
    ] {
        assert!(touches(damaged).is_err(), "{damaged}");
    }
}
