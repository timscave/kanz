//! A change that waits when Kanz is updated is still sent, once (R38 in `docs/architecture/sync.md`).
//!
//! `files/queue-X.Y.Z.sql` is the queue of a release, with every kind of write in it. `scripts/release.sh`
//! writes it with this test, and it is never written again.

mod examples;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use jiff::tz::TimeZone;
use kanz_commands::conflicts::{Chosen, Keep, SettleConflictInput};
use kanz_commands::formats::{Step, Write, bring_the_queue_by, to_this_format};
use kanz_commands::queue::{Asked, Found, Next};
use kanz_commands::{
    ALL, Answered, Caller, Clock, Commands, DATA_FORMAT, Door, Limits, Who, operation, sample,
};
use kanz_core::Id;
use kanz_ops::{Code, Problem};
use kanz_store::{
    Follows, Logged, MACHINE_FILE, MainServer, QueueRow, RowState, Why, open_reader, whole_after,
};
use rusqlite::Connection;
use rusqlite::types::Value as Field;
use serde_json::{Value, json};
use tempfile::TempDir;

/// 15 December 2026, at 09:12.
const NOW: i64 = 1_797_325_920;
const FILES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/files");
const COMMAND: &str = "KANZ_WRITE=1 cargo test -p kanz-commands --test formats";
/// The last version that could not wait for a main server.
const WITHOUT_A_QUEUE: &str = "0.2.0";

/// The sample with what the examples need. It takes a while to make, so all share one.
fn seed() -> &'static Path {
    static MADE: OnceLock<(TempDir, PathBuf)> = OnceLock::new();
    let (_, path) = MADE.get_or_init(|| {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("kanz.db");
        drop(sample::seed(&path, TimeZone::UTC).unwrap());
        examples::prepare(&open(&path));
        (folder, path)
    });
    path
}

fn open(path: &Path) -> Commands {
    Commands::open(path, Clock::fixed(TimeZone::UTC, NOW), Limits::default()).unwrap()
}

/// A folder of its own with the budget of the sample.
fn copy_of_the_sample(folder: &TempDir, name: &str) -> PathBuf {
    let path = folder.path().join(name).join("kanz.db");
    std::fs::create_dir(path.parent().unwrap()).unwrap();
    kanz_store::copy_file(seed(), &path).unwrap();
    path
}

fn queue_of(path: &Path) -> Connection {
    Connection::open(path.with_file_name(MACHINE_FILE)).unwrap()
}

fn field(sql: &Connection, id: Id, name: &str) -> Option<String> {
    let says = format!("SELECT {name} FROM queue WHERE id = ?1");
    sql.query_row(&says, [id], |row| row.get(0)).unwrap()
}

fn log(of: &Commands, after: u64) -> Vec<Logged> {
    whole_after(&open_reader(of.path()).unwrap(), after).unwrap()
}

/// A copy and its main server.
struct Two {
    here: Commands,
    there: Commands,
    path: PathBuf,
    laptop: Caller,
    folder: TempDir,
}

impl Two {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = copy_of_the_sample(&folder, "here");
        let there = open(&copy_of_the_sample(&folder, "there"));
        let laptop = there.add_device("Laptop", &"0".repeat(64)).unwrap();
        let here = open(&path);
        let follows = Follows {
            main: MainServer {
                address: "http://100.64.0.10:4765".to_owned(),
                token: "the token of the device".to_owned(),
            },
            last: here.holds().unwrap().last,
        };
        assert!(here.follow_main(&follows, 0, "Connected").unwrap());
        Self {
            here,
            there,
            path,
            laptop: Caller {
                door: Door::App,
                who: Who::Device(laptop.device),
            },
            folder,
        }
    }

    fn queue(&self, name: &str, input: Value) -> Id {
        let asked = Asked {
            history: self.here.history().to_owned(),
            operation: operation(name).unwrap(),
            input,
            caller: Caller::OWNER,
        };
        let queued = self.here.queue(&asked, None);
        match queued.unwrap_or_else(|problem| panic!("{name} {}: {problem}", asked.input)) {
            Some(Found::Queued(id)) => id,
            _ => panic!("{name} is not queued"),
        }
    }

    /// Sends a change that nobody waits for any more, as `kanz-sync` does it. The answer may get lost.
    fn send(&self, id: Id) -> Result<Value, Problem> {
        match self.here.next(id, None, None).unwrap() {
            Next::Send(change) => {
                let name = change.operation.name();
                self.there.call(name, change.body, self.laptop)
            }
            Next::Over | Next::Another => panic!("it does not go"),
        }
    }

    fn bring(&self) {
        let joined = self.here.holds().unwrap().joined.unwrap();
        let after = self.here.budget().version;
        self.here
            .accept(&joined, &log(&self.there, after), Some(NOW))
            .unwrap();
    }

    fn row(&self, id: Id) -> QueueRow {
        self.here.machine().queued(id).unwrap().unwrap()
    }

    /// Its state and why it was set aside.
    fn state(&self, id: Id) -> (RowState, Option<String>) {
        (self.row(id).state, field(&queue_of(&self.path), id, "why"))
    }

    fn convert(&self) {
        bring_the_queue_by(&self.here.machine(), STEPS).unwrap();
    }

    /// Writes a change as the made-up format before this one has it, in place of what is there.
    fn as_before(&self, id: Id, input: &Value) {
        let sql = queue_of(&self.path);
        let row = "UPDATE queue SET format = ?2, input = ?3 WHERE id = ?1";
        sql.execute(row, (id, DATA_FORMAT - 1, input.to_string()))
            .unwrap();
    }
}

/// The step of a made-up format, in which a payment had `payee` and `memo` and no `title`.
fn to_a_title(mut write: Write) -> Option<Write> {
    if write.operation == "add_transaction" {
        let fields = write.input.as_object_mut()?;
        let payee = fields.remove("payee")?;
        let memo = fields.remove("memo");
        let title = match memo.as_ref().and_then(Value::as_str) {
            Some(memo) => format!("{} ({memo})", payee.as_str()?),
            None => payee.as_str()?.to_owned(),
        };
        fields.insert("title".to_owned(), json!(title));
    }
    Some(write)
}

const STEPS: &[Step] = &[to_a_title];

fn lunch(two: &Two) -> (Id, Value) {
    let cash = two.there.budget();
    let cash = cash
        .accounts()
        .iter()
        .find(|one| one.name == "Cash")
        .unwrap()
        .id;
    let exact = json!({"amount": 48, "direction": "spent", "account": cash, "category": null});
    let mut now = exact.clone();
    now["title"] = json!("Marjane");
    let id = two.queue("add_transaction", now);
    let mut before = exact;
    before["payee"] = json!("Marjane");
    before["memo"] = json!("Lunch");
    (id, before)
}

fn titles(of: &Commands) -> Vec<String> {
    let input = json!({"text": "Marjane", "limit": 10});
    let found = of.call("find_transactions", input, Caller::OWNER).unwrap();
    let found = found["transactions"].as_array().unwrap().iter();
    found
        .map(|one| one["title"].as_str().unwrap().to_owned())
        .collect()
}

/// R38: what was asked in words that are gone is saved in the words of now.
#[test]
fn a_change_of_an_older_format_is_converted_and_saved() {
    let two = Two::new();
    let (id, before) = lunch(&two);
    let same = two.queue("assign", json!({"category": "Fuel", "add": 1.5}));
    let exact = two.row(same).input;
    two.as_before(id, &before);
    two.as_before(
        same,
        &serde_json::from_str(&exact.clone().unwrap()).unwrap(),
    );
    two.convert();
    let kept = two.row(same);
    assert_eq!((kept.format, kept.input), (DATA_FORMAT, exact));

    for id in [id, same] {
        two.send(id).unwrap();
        two.bring();
        assert_eq!(two.state(id), (RowState::Saved, None));
    }
    for one in [&two.here, &two.there] {
        assert!(titles(one).contains(&"Marjane (Lunch)".to_owned()));
        assert_eq!(one.check().unwrap(), Vec::<String>::new());
    }
}

/// R2, R38: a copy that is alone shows it in the words of now.
#[test]
fn a_change_of_an_older_format_is_in_the_budget_that_is_shown() {
    let two = Two::new();
    let (id, before) = lunch(&two);
    two.as_before(id, &before);
    two.convert();
    let here = Arc::new(two.here);
    let shown = here.go_offline().unwrap();
    let lunch = "Marjane (Lunch)".to_owned();
    assert!(titles(&shown).contains(&lunch));
    assert!(!titles(&here).contains(&lunch), "it waits");
    assert_eq!(here.waiting().unwrap(), [id]);
}

/// R17, R38: the main server saved it and the answer got lost, and then Kanz was updated. It is asked
/// for in other words now, under the same key.
#[test]
fn a_change_that_was_saved_before_the_update_is_not_made_twice() {
    let two = Two::new();
    let (id, before) = lunch(&two);
    let version = two.there.budget().version;
    two.send(id).unwrap();
    two.as_before(id, &before);
    two.convert();
    assert_eq!(two.state(id), (RowState::Sent, None));

    let again = two.send(id).unwrap_err();
    assert_eq!(again.code, Code::KeyReused);
    assert_eq!(two.there.budget().version, version + 1);
    two.bring();
    assert_eq!(two.state(id), (RowState::Saved, None));
    assert_eq!(titles(&two.here), titles(&two.there));
}

/// R38: a person is told of it, and it is there for a version that can read it.
#[test]
fn a_change_that_cannot_be_converted_is_for_a_person() {
    let two = Two::new();
    let (id, mut before) = lunch(&two);
    let other = two.queue("assign", json!({"category": "Fuel", "add": 1.5}));
    before.as_object_mut().unwrap().remove("payee");
    two.as_before(id, &before);
    two.convert();
    let aside = (RowState::Conflict, Some("unreadable".to_owned()));
    assert_eq!(two.state(id), aside);
    let row = two.row(id);
    assert_eq!(row.input, Some(before.to_string()));
    let problem = field(&queue_of(&two.path), id, "problem").unwrap();
    let problem: Value = serde_json::from_str(&problem).unwrap();
    assert_eq!(
        problem["message"],
        "This version of Kanz cannot read this change."
    );
    assert_eq!(two.here.waiting().unwrap(), [other], "the others go on");
}

/// R30, R38: what was set aside before an update is in the list after it, with the same reason and in the words
/// of now. It can be kept.
#[test]
fn a_conflict_is_still_there_after_an_update() {
    let two = Two::new();
    let (refused, before) = lunch(&two);
    let (later, mut also) = lunch(&two);
    let why = Problem::refused("This account is closed.").next("Open it again first.");
    assert!(two.here.was_refused(refused, &why, false).unwrap());
    let list = || two.here.list_conflicts().unwrap();
    let before_it = list();
    assert_eq!(before_it.conflicts.len(), 1);
    two.as_before(refused, &before);
    also["memo"] = json!("Coffee");
    two.as_before(later, &also);
    two.convert();

    let aside = (RowState::Conflict, Some("refused".to_owned()));
    assert_eq!(two.state(refused), aside);
    let after = list();
    let [one] = &after.conflicts[..] else {
        panic!("{after:?}")
    };
    assert_eq!(one.choices, [Keep::Mine, Keep::Theirs]);
    assert_eq!(one.mine.did, before_it.conflicts[0].mine.did);
    let input = one.mine.input.as_ref().unwrap();
    assert_eq!(input["title"], "Marjane (Lunch)");
    let input = SettleConflictInput {
        conflict: one.conflict,
        keep: Keep::Mine,
        based_on: Some(after.version),
    };
    let chosen = two.here.settle(two.here.history(), &input, Who::Owner);
    assert!(matches!(chosen, Ok(Chosen::Kept(kept)) if kept == [refused]));
    let waiting = two.here.waiting().unwrap();
    assert_eq!(waiting, [later, refused], "it is what was decided last");
    for id in waiting {
        two.send(id).unwrap();
        two.bring();
    }
    assert_eq!(list().conflicts, []);
    assert_eq!(
        titles(&two.there),
        ["Marjane (Lunch)", "Marjane (Coffee)"],
        "the newest first"
    );
    assert_eq!(titles(&two.here), titles(&two.there));
}

/// The steps are taken whenever a budget is opened, before anything of the queue is looked at. No step
/// leads here from the format 0, and none from a later version that somebody went back from.
#[test]
fn the_queue_is_converted_when_the_budget_is_opened() {
    let Two {
        here, path, folder, ..
    } = {
        let two = Two::new();
        for format in [0, DATA_FORMAT + 1, DATA_FORMAT] {
            let id = two.queue("assign", json!({"category": "Fuel", "add": 1.5}));
            let sql = queue_of(&two.path);
            sql.execute("UPDATE queue SET format = ?2 WHERE id = ?1", (id, format))
                .unwrap();
        }
        two
    };
    drop(here);
    let here = open(&path);
    let count = here.machine().how_many_wait().unwrap();
    assert_eq!((count.queued, count.conflicts), (1, 2));
    assert!(folder.path().join("here/queue.db.format-0").exists());
}

/// R46: when a machine joins again, the inputs of its own changes are in `applications` with the format
/// of each. They go by the same steps.
#[test]
fn an_input_of_the_log_is_read_by_the_same_steps() {
    let write = Write {
        operation: "assign".to_owned(),
        input: json!({"category": 14, "add": 1.5}),
    };
    assert!(to_this_format(DATA_FORMAT, write.clone()) == Some(write.clone()));
    for format in [i64::MIN, -1, 0, DATA_FORMAT + 1, i64::MAX] {
        assert!(to_this_format(format, write.clone()).is_none(), "{format}");
    }
}

/// Every table of a file and all that is in it, as SQL.
fn dump(sql: &Connection) -> String {
    let version: i64 = sql
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    let application: i64 = sql
        .query_row("PRAGMA application_id", [], |row| row.get(0))
        .unwrap();
    let mut out = format!(
        "PRAGMA application_id = {application};\nPRAGMA user_version = {version};\nBEGIN;\n"
    );
    let mut made = sql
        .prepare(
            "SELECT type, name, sql FROM sqlite_schema
             WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite_%' ORDER BY type <> 'table', rowid",
        )
        .unwrap();
    let made = made.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)));
    for one in made.unwrap() {
        let (kind, name, how): (String, String, String) = one.unwrap();
        out += &format!("{how};\n");
        if kind != "table" {
            continue;
        }
        let mut rows = sql.prepare(&format!("SELECT * FROM {name}")).unwrap();
        let columns = rows.column_count();
        let mut rows = rows.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let fields = (0..columns).map(|at| match row.get(at).unwrap() {
                Field::Null => "NULL".to_owned(),
                Field::Integer(number) => number.to_string(),
                Field::Text(text) => format!("'{}'", text.replace('\'', "''")),
                Field::Real(_) | Field::Blob(_) => panic!("{name} has something new"),
            });
            let fields: Vec<_> = fields.collect();
            out += &format!("INSERT INTO {name} VALUES ({});\n", fields.join(", "));
        }
    }
    out + "COMMIT;\n"
}

/// The queue of this version: every example, and one row of each state.
fn queue_of_now() -> String {
    let two = Two::new();
    let all = examples::inputs(&two.there);
    let mut ids = Vec::new();
    for (name, input) in all {
        ids.push(two.queue(name, input));
    }
    let of = |name: &str| two.queue("set_note", json!({"text": name}));
    let sent = of("Sent");
    two.here.machine().mark_sent(sent).unwrap();
    let aside = of("Set aside");
    let problem = r#"{"code":"stale","message":"It was changed."}"#;
    two.here
        .machine()
        .set_aside(aside, Why::Changed, problem, &|_| BTreeSet::new())
        .unwrap();
    let saved = of("Saved");
    two.send(saved).unwrap();
    two.bring();
    assert_eq!(two.state(saved), (RowState::Saved, None));
    // What is over is written a moment later, and the file is read here.
    two.here.machine().catch_up().unwrap();
    let dropped = of("Dropped");
    let sql = queue_of(&two.path);
    sql.execute(
        "UPDATE queue SET state = 'dropped' WHERE id = ?1",
        [dropped],
    )
    .unwrap();
    dump(&sql)
}

/// Opens the queue of a version with this one. Every change of it can be read, and is planned as it is
/// in the queue. Answers with the operations in it, and what was refused.
fn open_queue(dump: &str) -> (BTreeSet<String>, Vec<String>) {
    let folder = tempfile::tempdir().unwrap();
    let path = copy_of_the_sample(&folder, "here");
    let there = open(&copy_of_the_sample(&folder, "there"));
    queue_of(&path).execute_batch(dump).unwrap();
    let here = open(&path);
    let mut rows = Vec::new();
    let sql = queue_of(&path);
    let mut read = sql
        .prepare("SELECT id, state FROM queue ORDER BY position")
        .unwrap();
    let read = read.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
    let mut states = BTreeSet::new();
    for row in read.unwrap() {
        let (id, state): (Id, String) = row.unwrap();
        states.insert(state);
        let row = here.machine().queued(id).unwrap().unwrap();
        // One of a kind that this version does not know is left out without a word.
        let touches: Vec<Value> =
            serde_json::from_str(&field(&sql, id, "touches").unwrap()).unwrap();
        assert_eq!(
            row.did.touches.len(),
            touches.len(),
            "a kind of record is not known any more: {touches:?}"
        );
        rows.push(row);
    }
    let every = ["conflict", "dropped", "queued", "saved", "sent"];
    assert_eq!(states, every.map(str::to_owned).into());
    let mut operations = BTreeSet::new();
    let mut refused = Vec::new();
    for row in rows {
        let about = format!("{} {:?}", row.operation, row.input);
        assert_ne!(
            field(&sql, row.id, "why").as_deref(),
            Some("unreadable"),
            "{about}"
        );
        let Some(input) = row.input else {
            // It is over. A caller who asks again with its key is answered from the row.
            let Answered { value, .. } = here.is_queued(row.id, false).unwrap();
            assert_eq!(value["did"], json!(row.did.did), "{about}");
            continue;
        };
        assert_eq!(row.format, DATA_FORMAT, "{about}");
        let mut input: Value = serde_json::from_str(&input).unwrap();
        input["dry_run"] = json!(true);
        if let Err(problem) = there.call(&row.operation, input, Caller::OWNER) {
            assert_ne!(problem.code, Code::InvalidInput, "{about}: {problem}");
            refused.push(format!("{about}: {problem}"));
        }
        operations.insert(row.operation);
    }
    (operations, refused)
}

fn numbers(version: &str) -> Vec<u64> {
    let version = version.split('-').next().unwrap();
    version.split('.').map(|one| one.parse().unwrap()).collect()
}

/// R38: the queue of each release is read by this version, and so is the one that this version writes.
#[test]
fn the_queue_of_every_release_is_read() {
    let now = queue_of_now();
    let (operations, refused) = open_queue(&now);
    let writes = ALL.iter().filter(|one| one.writes()).map(|one| one.name());
    let writes = writes.filter(|name| *name != "start_budget");
    assert_eq!(operations, writes.map(str::to_owned).collect());
    assert!(refused.is_empty(), "{refused:?}");

    let version = env!("CARGO_PKG_VERSION");
    let mine = Path::new(FILES).join(format!("queue-{version}.sql"));
    let has_a_queue = numbers(version) > numbers(WITHOUT_A_QUEUE);
    // What a release wrote stays as it was. The next one gets a file of its own.
    if has_a_queue && !mine.exists() && std::env::var_os("KANZ_WRITE").is_some() {
        std::fs::create_dir_all(FILES).unwrap();
        std::fs::write(&mine, &now).unwrap();
    }
    assert!(
        !has_a_queue || mine.exists(),
        "the queue of {version} is not in {FILES}: run {COMMAND}"
    );
    for file in std::fs::read_dir(FILES).into_iter().flatten() {
        let path = file.unwrap().path();
        let (operations, _) = open_queue(&std::fs::read_to_string(&path).unwrap());
        assert!(!operations.is_empty(), "{}", path.display());
    }
}
