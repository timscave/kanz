//! A change of a copy on its way to its main server. The rules are those of
//! `docs/architecture/sync.md`. What `kanz-sync` does between the two is done here by hand, one step at
//! a time.

mod apart;
mod conflicts;
mod gone;
mod offline;
mod put_off;
mod settle;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use jiff::tz::TimeZone;
use kanz_commands::queue::{Asked, Found, Main, Next, ThatDay};
use kanz_commands::{Caller, Clock, Commands, Door, Limit, Limits, Who, operation, sample};
use kanz_core::{Id, Money};
use kanz_ops::{Code, Problem};
use kanz_store::{
    Follows, Logged, MainServer, QueueRow, RowState, Waiting, open_reader, whole_after,
};
use serde_json::{Value, json};
use tempfile::TempDir;

/// 15 December 2026, at 09:12.
const NOW: i64 = 1_797_325_920;
const LAPTOP: Id = 1_000_001;

fn open(path: &Path, limits: Limits) -> Commands {
    Commands::open(path, Clock::fixed(TimeZone::UTC, NOW), limits).unwrap()
}

/// A copy and its main server.
struct Two {
    here: Option<Arc<Commands>>,
    there: Commands,
    limits: Limits,
    path: PathBuf,
    _folder: TempDir,
    _seed: Arc<TempDir>,
}

fn asked(here: &Commands, name: &str, input: Value, caller: Caller) -> Asked {
    Asked {
        history: here.history().to_owned(),
        operation: operation(name).unwrap(),
        input,
        caller,
    }
}

/// Everything after a version. It is read in parts.
fn log(commands: &Commands, after: u64) -> Vec<Logged> {
    let file = open_reader(commands.path()).unwrap();
    let mut all: Vec<Logged> = Vec::new();
    loop {
        let after = all.last().map_or(after, |last| last.version);
        let part = whole_after(&file, after).unwrap();
        if part.is_empty() {
            return all;
        }
        all.extend(part);
    }
}

/// The sample takes a while to make, so the tests that run at the same time share one.
fn seed() -> Arc<TempDir> {
    static MADE: Mutex<Weak<TempDir>> = Mutex::new(Weak::new());
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    made.upgrade().unwrap_or_else(|| {
        let folder = Arc::new(tempfile::tempdir().unwrap());
        drop(sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap());
        *made = Arc::downgrade(&folder);
        folder
    })
}

impl Two {
    fn new() -> Self {
        Self::with(Limits::default())
    }

    fn with(limits: Limits) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let [here, there] = ["here", "there"].map(|name| folder.path().join(name).join("kanz.db"));
        for path in [&here, &there] {
            std::fs::create_dir(path.parent().unwrap()).unwrap();
        }
        let seed = seed();
        for path in [&here, &there] {
            kanz_store::copy_file(&seed.path().join("kanz.db"), path).unwrap();
        }
        let two = Self {
            here: Some(Arc::new(open(&here, limits))),
            there: open(&there, Limits::default()),
            limits,
            path: here,
            _folder: folder,
            _seed: seed,
        };
        two.there.add_device("Laptop", &"0".repeat(64)).unwrap();
        two.join();
        two
    }

    /// Makes this one a copy, with a join of its own each time.
    fn join(&self) {
        let follows = Follows {
            main: MainServer {
                address: "http://100.64.0.10:4765".to_owned(),
                token: "the token of the device".to_owned(),
            },
            last: self.here().holds().unwrap().last,
        };
        assert!(self.here().follow_main(&follows, 0, "Connected").unwrap());
    }

    /// The main server as hello says it now.
    fn main(&self) -> Main {
        Main {
            joined: self.here().holds().unwrap().joined.unwrap(),
            day: ThatDay {
                at: NOW,
                today: "2026-12-15".parse().unwrap(),
            },
        }
    }

    fn here(&self) -> &Commands {
        self.here.as_ref().unwrap()
    }

    /// The program of the copy is started again.
    fn start_again(&mut self) {
        drop(self.here.take());
        self.here = Some(Arc::new(open(&self.path, self.limits)));
    }

    /// The queue begins empty, as after another budget was here. The log has what was made.
    fn forget(&mut self) {
        drop(self.here.take());
        let sql = rusqlite::Connection::open(self.path.with_file_name("queue.db")).unwrap();
        sql.execute("DELETE FROM queue", []).unwrap();
        drop(sql);
        self.start_again();
    }

    fn asks(&self, name: &str, input: Value) -> Asked {
        asked(self.here(), name, input, Caller::OWNER)
    }

    fn queued(&self, asked: &Asked) -> Id {
        match self.here().queue(asked, None).unwrap().unwrap() {
            Found::Queued(id) => id,
            Found::Answered(answer) => panic!("it is answered: {}", answer.value),
        }
    }

    fn row(&self, id: Id) -> QueueRow {
        self.here().machine().queued(id).unwrap().unwrap()
    }

    fn waits(&self) -> Waiting {
        self.here().machine().how_many_wait().unwrap()
    }

    /// Sends a change. Nothing when it was over before.
    fn send(&self, id: Id, asked: Option<&Asked>) -> Option<Result<Value, Problem>> {
        match self.here().confirmed().next(id, asked, None).unwrap() {
            Next::Over => None,
            Next::Another => panic!("it follows another one"),
            Next::Send(change) => {
                assert_eq!(
                    self.row(id).state,
                    RowState::Sent,
                    "before a byte of it goes"
                );
                let device = Caller {
                    door: Door::read(&change.door).unwrap(),
                    who: Who::Device(LAPTOP),
                };
                let name = change.operation.name();
                Some(self.there.call(name, change.body, device))
            }
        }
    }

    /// The log brings everything.
    fn bring(&self) {
        let here = self.here().confirmed();
        let after = here.budget().version;
        let joined = here.holds().unwrap().joined.unwrap();
        here.accept(&joined, &log(&self.there, after), Some(NOW))
            .unwrap();
    }

    /// All of it, as `kanz-sync` does it for a caller who waits.
    fn write(&self, asked: &Asked) -> Result<Value, Problem> {
        let id = match self.here().queue(asked, None)?.unwrap() {
            Found::Answered(answer) => return Ok(answer.value),
            Found::Queued(id) => id,
        };
        loop {
            let refused = match self.here().next(id, Some(asked), None) {
                Ok(Next::Over) => break,
                Ok(Next::Another) => panic!("it follows another one"),
                Ok(Next::Send(_)) => match self.send(id, Some(asked)).unwrap() {
                    Ok(_) => {
                        self.bring();
                        break;
                    }
                    Err(refused) if refused.code == Code::Stale => {
                        self.bring();
                        continue;
                    }
                    Err(refused) => refused,
                },
                Err(refused) => refused,
            };
            self.here().was_refused(id, &refused, true).unwrap();
            return Err(refused);
        }
        let patch = asked.input["patch"] == json!(true);
        let answer = self.here().answer(id, patch, true)?;
        Ok(answer.expect("the log has brought it").value)
    }

    fn done(&self, name: &str, input: Value) -> Value {
        let asked = self.asks(name, input);
        self.write(&asked)
            .unwrap_or_else(|problem| panic!("{name}: {problem}"))
    }

    /// Something that was changed on the main server.
    fn there(&self, name: &str, input: Value) -> Value {
        self.there
            .call(name, input, Caller::OWNER)
            .unwrap_or_else(|problem| panic!("{name}: {problem}"))
    }

    /// Both have the same budget and the same History, and nothing is wrong with it.
    fn are_the_same(&self) {
        self.bring();
        let whole = |of: &Commands| json!(log(of, 0));
        assert_eq!(whole(self.here()), whole(&self.there));
        for one in [self.here(), &self.there] {
            assert_eq!(one.check().unwrap(), Vec::<String>::new());
        }
    }

    /// How often a sentence is in History.
    fn times(&self, did: &str) -> usize {
        let all = log(&self.there, 0);
        all.iter().filter(|one| one.change.did == did).count()
    }

    fn assigned(&self, category: &str) -> Value {
        let found = self.there("get_category", json!({"category": category}));
        found["category"]["assigned"]["milli"].clone()
    }

    fn transaction(&self, title: &str) -> Id {
        let found = json!({"text": title, "limit": 1});
        let found = self.there("find_transactions", found);
        found["transactions"][0]["id"].as_i64().unwrap()
    }
}

/// R7, R12, R15.
#[test]
fn a_change_is_queued_and_sent_and_answered_from_the_log() {
    let two = Two::new();
    let caller = Caller {
        door: Door::Cli,
        who: Who::Owner,
    };
    let input = json!({
        "category": "Groceries", "add": "1,50", "idempotency_key": "mine", "reason": "A treat",
        "patch": true
    });
    let asked = asked(two.here(), "assign", input, caller);
    let before = two.here().budget().version;
    let id = two.queued(&asked);
    let row = two.row(id);
    let name = two.here().holds().unwrap().standing.name;
    assert_eq!(row.key, format!("{name}/mine"));
    assert_eq!((row.state, row.did.based_on), (RowState::Queued, before));
    let exact: Value = serde_json::from_str(row.input.as_deref().unwrap()).unwrap();
    assert_eq!(exact["add"], json!(1.5));
    assert!(exact["category"].is_i64());
    assert_eq!(
        two.here().budget().version,
        before,
        "the log alone changes it"
    );
    assert_eq!(two.waits().queued, 1);

    let there = two.send(id, Some(&asked)).unwrap().unwrap();
    assert!(
        two.here().answer(id, true, true).unwrap().is_none(),
        "it is not here"
    );
    two.bring();
    let row = two.row(id);
    assert_eq!(
        (row.state, row.version),
        (RowState::Saved, Some(before + 1))
    );
    assert_eq!(row.input, None);
    let answer = two.here().answer(id, true, true).unwrap().unwrap();
    assert!(answer.of_this_file);
    assert_eq!(answer.value["change"], there["change"]);
    assert_eq!(answer.value["patch"].as_array().unwrap().len(), 1);
    assert_eq!(answer.value["effect"], there["effect"]);

    let logged = log(&two.there, before).pop().unwrap();
    assert_eq!(logged.key.as_deref(), Some(&*row.key));
    assert_eq!(logged.change.door, "cli");
    assert_eq!(logged.change.reason.as_deref(), Some("A treat"));
    assert_eq!(logged.made_at, Some(NOW));
    two.are_the_same();
}

/// R7: also a change of the main server itself, and one without a key of its own.
#[test]
fn every_change_has_a_key_with_the_name_of_its_machine() {
    let two = Two::new();
    let name = |of: &Commands| of.holds().unwrap().standing.name;
    let (here, there) = (name(two.here()), name(&two.there));
    let last = || {
        log(&two.there, two.there.budget().version - 1)
            .pop()
            .unwrap()
    };
    let key = || last().key.unwrap();
    two.there("assign", json!({"category": "Fuel", "add": 1}));
    let random = key();
    assert_eq!(random.strip_prefix(&format!("{there}/")).unwrap().len(), 32);
    two.there(
        "assign",
        json!({"category": "Fuel", "add": 1, "idempotency_key": "x"}),
    );
    assert_eq!(key(), format!("{there}/x"));
    two.bring();
    two.done("assign", json!({"category": "Fuel", "add": 1}));
    assert!(key().starts_with(&format!("{here}/")));
    // The same key on two machines is of two changes.
    two.done(
        "assign",
        json!({"category": "Fuel", "add": 1, "idempotency_key": "x"}),
    );
    assert_eq!(key(), format!("{here}/x"));
    two.there("undo", json!({}));
    assert!(key().starts_with(&format!("{there}/")));
    two.are_the_same();
}

/// Undo and Redo bring back what has its number from the main server, so a queued one tells it, and so does
/// a change of what is there.
#[test]
fn a_queued_answer_tells_the_numbers_that_are_known() {
    let two = Two::new();
    let account = json!({"action": "add", "what": "account", "kind": "cash", "name": "Holiday cash", "balance": 500});
    let made = two.write(&two.asks("manage_setup", account)).unwrap();
    let id = &made["record"];
    assert_eq!(&made["effect"]["accounts"][0]["id"], id);
    for name in ["undo", "redo"] {
        let asks = two.asks(name, json!({}));
        let queued = two
            .here()
            .is_queued(two.queued(&asks), false)
            .unwrap()
            .value;
        assert_eq!(
            &queued["effect"]["accounts"][0]["id"], id,
            "{name}: {queued}"
        );
        two.write(&asks).unwrap();
    }
    let add = two.asks("assign", json!({"category": "Groceries", "add": 1}));
    let queued = two.here().is_queued(two.queued(&add), false).unwrap().value;
    assert!(queued["effect"]["categories"][0]["id"].is_i64(), "{queued}");
}

/// R13: an hour later, after a start, and on the main server too.
#[test]
fn a_retry_gets_the_first_answer() {
    let mut two = Two::new();
    let input = json!({"category": "Groceries", "add": 1, "idempotency_key": "once"});
    let asks = two.asks("assign", input.clone());
    let id = two.queued(&asks);
    for _ in 0..2 {
        // It waits: whoever asks again waits with the first one.
        assert!(matches!(two.here().find(&asks), Ok(Some(Found::Queued(same))) if same == id));
        two.start_again();
    }
    let queued = two.here().is_queued(id, false).unwrap().value;
    assert_eq!(queued["queued"], json!(true));
    assert_eq!(
        (&queued["change"], &queued["undo"]),
        (&json!(null), &json!(null))
    );
    let first = two.write(&asks).unwrap();
    assert_eq!(first["did"], queued["did"]);
    assert!(first.get("queued").is_none());

    // The budget goes on meanwhile.
    two.there("assign", json!({"category": "Groceries", "amount": 5}));
    two.bring();
    two.start_again();
    two.here()
        .clock()
        .set("2026-12-15".parse().unwrap(), 10, 30);
    let again = two.asks("assign", input);
    let Ok(Some(Found::Answered(answer))) = two.here().queue(&again, None) else {
        panic!("it was made once more");
    };
    assert_eq!(answer.value, first);
    let mut other = again.clone();
    other.input["add"] = json!(2);
    let refused = two.here().queue(&other, None).unwrap_err();
    assert_eq!(refused.code, Code::KeyReused);
    // The key is found before it is asked whether the write is for this budget at all.
    let mut late = again;
    late.history = "another".into();
    assert!(matches!(
        two.here().queue(&late, None),
        Ok(Some(Found::Answered(_)))
    ));
    late.input["idempotency_key"] = json!("new");
    assert_eq!(two.here().queue(&late, None).unwrap_err().code, Code::Stale);
    assert_eq!(two.times(first["did"].as_str().unwrap()), 1);
}

/// R13: the log has a change in the words of the main server, where nothing is left to look up (R18). The
/// one who asked says it in their own.
#[test]
fn a_retry_is_known_from_the_log_alone() {
    let mut two = Two::new();
    let asks = [
        (
            "assign",
            json!({"category": "Groceries", "add": "120+35.50"}),
        ),
        // The budget has all of these already when they are asked again.
        (
            "assign",
            json!({"category": "Groceries", "amount": "1,200"}),
        ),
        (
            "pin_category",
            json!({"category": "Groceries", "pinned": false}),
        ),
        (
            "add_transaction",
            json!({"amount": "25.50", "title": "Bakery", "account": "Cash"}),
        ),
        // The category is looked up by the title.
        (
            "add_transaction",
            json!({"amount": 5, "title": "Café du coin", "account": "Cash"}),
        ),
    ];
    let asks = asks.into_iter().enumerate().map(|(at, (name, mut input))| {
        input["idempotency_key"] = json!(format!("key {at}"));
        (name, input)
    });
    let asks: Vec<_> = asks.collect();
    // The queue alone kept the note of what was looked up here.
    let without_the_note = |mut answer: Value| {
        answer["effect"]["notes"] = json!([]);
        answer
    };
    let made = |two: &Two, (name, input): &(&str, Value)| {
        let asks = two.asks(name, input.clone());
        two.write(&asks)
            .unwrap_or_else(|problem| panic!("{name} {input}: {problem}"))
    };
    let first: Vec<_> = asks.iter().map(|one| made(&two, one)).collect();
    let version = two.there.budget().version;
    two.forget();
    for (one, first) in asks.iter().zip(&first) {
        let asks = two.asks(one.0, one.1.clone());
        let Ok(Some(Found::Answered(answer))) = two.here().find(&asks) else {
            panic!("{one:?} is not known");
        };
        assert_eq!(answer.value["change"], first["change"]);
        let again = without_the_note(made(&two, one));
        assert_eq!(again, without_the_note(first.clone()));
    }
    assert_eq!(two.there.budget().version, version);

    let mut other = two.asks("assign", asks[0].1.clone());
    other.input["add"] = json!("120+35.51");
    let refused = two.here().queue(&other, None).unwrap_err();
    assert_eq!(refused.code, Code::KeyReused);
    assert_eq!(
        refused.message,
        "This key was used before, and this was done with it: Assigned 155.50 to Groceries."
    );
}

/// Nobody can tell any more what a name stood for. What was done is said, so that nobody does it again.
#[test]
fn a_retry_with_a_name_that_is_another_one_by_now_is_told_what_was_done() {
    let mut two = Two::new();
    let input = json!({"category": "Groceries", "add": 1, "idempotency_key": "once"});
    let first = two.done("assign", input.clone());
    let rename = |name: &str, new: &str| {
        let input = json!({"action": "rename", "what": "category", "target": name, "name": new});
        two.there("manage_setup", input);
    };
    rename("Groceries", "Food at home");
    two.bring();
    let is_told = |two: &Two| {
        let refused = two.here().queue(&two.asks("assign", input.clone()), None);
        let refused = refused.unwrap_err();
        assert_eq!(refused.code, Code::KeyReused);
        assert_eq!(
            refused.message,
            "This key was used before, and this was done with it: Assigned 1.00 to Groceries."
        );
        assert_eq!(
            refused.next.as_deref(),
            Some("If that is what you meant, it is done. For another write, choose a new key.")
        );
    };
    // While the queue has it, the words are the same.
    let asks = two.asks("assign", input.clone());
    let Ok(Some(Found::Answered(answer))) = two.here().find(&asks) else {
        panic!("it is in the queue");
    };
    assert_eq!(answer.value, first);
    two.forget();
    is_told(&two);
    // Another one has the name now.
    let rename = |name: &str, new: &str| {
        let input = json!({"action": "rename", "what": "category", "target": name, "name": new});
        two.there("manage_setup", input);
    };
    rename("Eating out", "Groceries");
    two.bring();
    is_told(&two);
    assert_eq!(two.times("Assigned 1.00 to Groceries"), 1);
}

/// R13: somebody put an older `kanz.db` on the copy. The log brings the change again, so nobody is told to
/// make it with another key. Only a copy that has everything knows that a backup took it away.
#[test]
fn a_change_that_an_older_file_lacks_is_waited_for() {
    let mut two = Two::new();
    let older = two.path.with_file_name("older.db");
    kanz_store::copy_file(&two.path, &older).unwrap();
    let asks = two.asks(
        "assign",
        json!({"category": "Groceries", "add": 1, "idempotency_key": "once"}),
    );
    two.there("assign", json!({"category": "Groceries", "amount": 5}));
    let first = two.write(&asks).unwrap();
    drop(two.here.take());
    std::fs::remove_file(&two.path).unwrap();
    std::fs::rename(&older, &two.path).unwrap();
    two.start_again();

    let after = two.here().budget().version;
    let all = log(&two.there, after);
    assert_eq!(all.len(), 2);
    for one in &all {
        let Ok(Some(Found::Queued(id))) = two.here().find(&asks) else {
            panic!("the log has not brought it yet");
        };
        assert!(two.here().answer(id, false, false).unwrap().is_none());
        let queued = two.here().is_queued(id, false).unwrap().value;
        assert_eq!(
            (&queued["queued"], &queued["did"]),
            (&json!(true), &first["did"])
        );
        let gone = two.here().answer(id, false, true).unwrap_err();
        assert_eq!(
            gone.message,
            "This change was made, and the budget that is here now does not have it."
        );
        let joined = two.here().holds().unwrap().joined.unwrap();
        let brings = std::slice::from_ref(one);
        two.here().accept(&joined, brings, Some(NOW)).unwrap();
    }
    let Ok(Some(Found::Answered(answer))) = two.here().find(&asks) else {
        panic!("the log has brought it");
    };
    assert_eq!(answer.value, first);
    assert_eq!(two.times(first["did"].as_str().unwrap()), 1);
}

/// "When something fails": the program of the copy ends after each step.
#[test]
fn a_change_is_made_once_wherever_the_program_ends() {
    for ends_after in ["queued", "sent", "saved there", "in the log", "over"] {
        let mut two = Two::new();
        let input = json!({"category": "Groceries", "amount": 77, "idempotency_key": "once"});
        let asks = two.asks("assign", input);
        let id = two.queued(&asks);
        let steps: [&dyn Fn(&Two); 4] = [
            &|two| drop(two.here().next(id, Some(&asks), None).unwrap()),
            &|two| drop(two.send(id, Some(&asks))),
            &|two| {
                // The log is in the budget, and the row does not know it.
                let sql = rusqlite::Connection::open(two.path.with_file_name("queue.db")).unwrap();
                two.bring();
                let undo = "UPDATE queue SET state = 'sent', version = NULL, input = '{}'";
                sql.execute(undo, []).unwrap();
            },
            &|two| two.bring(),
        ];
        let many = match ends_after {
            "queued" => 0,
            "sent" => 1,
            "saved there" => 2,
            "in the log" => 3,
            _ => 4,
        };
        for step in &steps[..many] {
            step(&two);
        }
        two.start_again();
        for id in two.here().waiting().unwrap() {
            assert!(
                two.send(id, None).is_none_or(|sent| sent.is_ok()),
                "{ends_after}"
            );
        }
        two.bring();
        let row = two.row(id);
        assert_eq!(
            (row.state, row.input),
            (RowState::Saved, None),
            "{ends_after}"
        );
        let answer = two.write(&two.asks("assign", asks.input.clone())).unwrap();
        assert_eq!(
            two.times(answer["did"].as_str().unwrap()),
            1,
            "{ends_after}"
        );
        assert_eq!(two.assigned("Groceries"), json!(77_000), "{ends_after}");
        two.are_the_same();
    }
}

/// R26: the main server compares one number, and looks for the key first.
#[test]
fn the_main_server_refuses_what_was_compared_with_another_version() {
    let two = Two::new();
    let asks = two.asks("assign", json!({"category": "Groceries", "add": 1}));
    let id = two.queued(&asks);
    // It has nothing to do with it.
    two.there("assign", json!({"category": "Fuel", "add": 1}));
    let refused = two.send(id, Some(&asks)).unwrap().unwrap_err();
    assert_eq!((refused.code, refused.changes.len()), (Code::Stale, 0));
    two.bring();
    assert!(two.send(id, Some(&asks)).unwrap().is_ok());
    // It is sent again, since the answer was lost. The version is another one by now.
    two.there("assign", json!({"category": "Fuel", "add": 1}));
    assert!(two.send(id, Some(&asks)).unwrap().is_ok());
    two.are_the_same();
    // Whoever is no device is only refused for what it touches.
    let old =
        json!({"category": "Groceries", "add": 1, "based_on": two.there.budget().version - 1});
    two.there("assign", old);
}

/// The table of the states: `stale` for a caller who waits is a check from the start.
#[test]
fn a_new_change_is_checked_from_the_start_when_the_budget_moved_on() {
    let two = Two::new();
    let moved = |two: &Two, input: &Value| {
        let asks = two.asks("assign", input.clone());
        let id = two.queued(&asks);
        two.there("assign", json!({"category": "Groceries", "amount": 50}));
        two.there(
            "manage_setup",
            json!({
                "action": "rename", "what": "category", "target": "Groceries", "name": "Food"
            }),
        );
        two.there(
            "manage_setup",
            json!({
                "action": "rename", "what": "category", "target": "Food", "name": "Groceries"
            }),
        );
        assert_eq!(
            two.send(id, Some(&asks)).unwrap().unwrap_err().code,
            Code::Stale
        );
        two.bring();
        (id, asks)
    };
    // Whoever names no version replaces what there is, as on the main server.
    let set = json!({"category": "Groceries", "amount": 80});
    let (id, asks) = moved(&two, &set);
    assert!(two.send(id, Some(&asks)).unwrap().is_ok());
    assert_eq!(
        two.row(id).did.did,
        "Changed what is assigned to Groceries to 80.00"
    );
    two.bring();
    assert_eq!(two.assigned("Groceries"), json!(80_000));

    // Whoever does is asked.
    let mut seen = set;
    seen["amount"] = json!(90);
    seen["based_on"] = json!(two.here().budget().version);
    let (id, asks) = moved(&two, &seen);
    let Err(refused) = two.here().next(id, Some(&asks), None) else {
        panic!("it replaced what nobody had seen");
    };
    assert_eq!(refused.code, Code::Stale);
    assert!(!refused.changes.is_empty());
    two.here().was_refused(id, &refused, true).unwrap();
    assert!(two.here().machine().queued(id).unwrap().is_none());
    assert_eq!(two.assigned("Groceries"), json!(50_000));
}

/// R27, R31.
#[test]
fn a_new_change_that_is_refused_leaves_nothing() {
    let two = Two::new();
    let version = two.there.budget().version;
    for (input, code) in [
        (json!({"category": "Fuel", "like": "last_month"}), None),
        (
            json!({"category": "Fuel", "like": "last_month"}),
            Some(Code::NothingToDo),
        ),
        (
            json!({"category": "Nowhere", "add": 1}),
            Some(Code::NotFound),
        ),
        (
            json!({"category": "Groceries", "add": 1, "based_on": 99_999}),
            Some(Code::InvalidInput),
        ),
    ] {
        let refused = two.write(&two.asks("assign", input));
        assert_eq!(
            refused.as_ref().err().map(|refused| refused.code),
            code,
            "{refused:?}"
        );
    }
    assert_eq!(two.there.budget().version, version + 1);
    assert_eq!(two.waits(), Waiting::default());

    // The main server says no to something the copy had let through.
    let gone = two.transaction("Parking");
    let asks = two.asks("delete_transaction", json!({"transaction": gone}));
    let id = two.queued(&asks);
    two.there("delete_transaction", json!({"transaction": gone}));
    assert_eq!(
        two.send(id, Some(&asks)).unwrap().unwrap_err().code,
        Code::Stale
    );
    two.bring();
    let refused = two.here().next(id, Some(&asks), None).err().unwrap();
    assert_eq!(refused.code, Code::NothingToDo);
    two.here().was_refused(id, &refused, true).unwrap();
    assert_eq!(two.waits(), Waiting::default());
}

/// What nobody waits for any more is compared by what it rests on: R23, R24, R25.
#[test]
fn a_change_that_waited_never_replaces_what_its_maker_did_not_see() {
    let outcome = |name: &str, input: Value, others: &[(&str, Value)]| {
        let two = Two::new();
        let id = two.queued(&two.asks(name, input.clone()));
        for (name, input) in others {
            two.there(name, input.clone());
        }
        two.bring();
        let sent = two.send(id, None);
        assert!(sent.is_none_or(|sent| sent.is_ok()));
        two.are_the_same();
        let row = two.row(id);
        (
            row.state,
            row.problem.map(|text| {
                let problem: Problem = serde_json::from_str(&text).unwrap();
                (problem.code, problem.changes.len())
            }),
        )
    };
    let saved = (RowState::Saved, None);
    let conflict = |code, changes| (RowState::Conflict, Some((code, changes)));
    let assign = |what: &str, amount: i64| json!({"category": "Groceries", (what): amount});

    // An amount that is added to, and one that is set.
    let by_other = [("assign", assign("amount", 900))];
    assert_eq!(outcome("assign", assign("add", 5), &by_other), saved);
    assert_eq!(
        outcome("assign", assign("amount", 5), &by_other),
        conflict(Code::Stale, 1)
    );
    // Another record, and another month of the same one.
    let fuel = [("assign", json!({"category": "Fuel", "amount": 900}))];
    assert_eq!(outcome("assign", assign("amount", 5), &fuel), saved);
    let next = [(
        "assign",
        json!({"category": "Groceries", "amount": 9, "month": "2027-01"}),
    )];
    assert_eq!(outcome("assign", assign("amount", 5), &next), saved);
    // Something new rests on nothing.
    let new =
        json!({"amount": 12, "title": "Bakery", "category": "Groceries", "account": "Current"});
    assert_eq!(outcome("add_transaction", new.clone(), &by_other), saved);
    // R27: both made the same change.
    assert_eq!(outcome("assign", assign("amount", 900), &by_other), saved);
    // R28: both made the same group.
    let group = json!({"action": "add", "what": "group", "name": "Later"});
    let by_both = [("manage_setup", group.clone())];
    assert_eq!(outcome("manage_setup", group, &by_both), saved);
    // What it needs is gone. The refusal names the change that took it away.
    let gone = [(
        "manage_setup",
        json!({"action": "delete", "what": "category", "target": "Groceries", "into": "Fuel"}),
    )];
    assert_eq!(
        outcome("add_transaction", new.clone(), &gone),
        conflict(Code::NotFound, 1)
    );
    // An adjustment is worked out from every transaction of the account.
    let count = json!({"account": "Cash", "balance": 1, "adjust": true});
    let bought = |account: &str| {
        let mut one = new.clone();
        one["account"] = json!(account);
        [("add_transaction", one)]
    };
    assert_eq!(
        outcome("reconcile", count.clone(), &bought("Cash")),
        conflict(Code::Stale, 1)
    );
    assert_eq!(outcome("reconcile", count, &bought("Current")), saved);
}

/// R18: a name is what its caller saw. Another record has it by the time the change is checked again, and
/// nobody chose that one.
#[test]
fn a_change_never_goes_to_another_record_of_the_same_name() {
    let two = Two::new();
    let asks = two.asks("assign", json!({"category": "Groceries", "add": 5}));
    let id = two.queued(&asks);
    for input in [
        json!({"action": "delete", "what": "category", "target": "Groceries", "into": "Eating out"}),
        json!({"action": "add", "what": "category", "name": "Groceries", "group": "Everyday"}),
    ] {
        two.there("manage_setup", input);
    }
    two.bring();
    let Err(refused) = two.here().next(id, Some(&asks), None) else {
        panic!("it goes to another one");
    };
    assert_eq!(refused.code, Code::Stale);
    let expected = "What this change is about was replaced by something else with the same name in the \
                    meantime.";
    assert_eq!(refused.message, expected);
    let next = "Look at it, then make the change again.";
    assert_eq!(refused.next.as_deref(), Some(next));
}

/// R13: nobody waited when it was set aside. Whoever asks again gets the refusal, and where the change is.
#[test]
fn a_retry_of_a_conflict_is_told_its_number() {
    let two = Two::new();
    let set = json!({"category": "Groceries", "amount": 5, "idempotency_key": "mine"});
    let asks = two.asks("assign", set);
    let id = two.queued(&asks);
    two.there("assign", json!({"category": "Groceries", "amount": 900}));
    two.bring();
    assert!(two.send(id, None).is_none());
    let refused = two.here().find(&asks).unwrap_err();
    assert_eq!((refused.code, refused.changes.len()), (Code::Stale, 1));
    let is_kept = format!("It is kept under Conflicts, with the number {id}.");
    let next = refused.next.unwrap();
    assert!(next.starts_with(&is_kept), "{next}");
}

/// R24: one of three was split since, and the change would leave it out.
#[test]
fn a_change_that_would_do_less_than_it_did_is_no_small_thing() {
    let two = Two::new();
    let titles = ["Parking", "Bakery"];
    let new =
        json!({"amount": 12, "title": "Bakery", "category": "Groceries", "account": "Current"});
    two.done("add_transaction", new);
    let both = titles.map(|title| two.transaction(title));
    let id = two.queued(&two.asks(
        "set_category",
        json!({"transactions": both, "category": "Fuel"}),
    ));
    two.there(
        "edit_transaction",
        json!({
            "transaction": both[1], "splits": [
                {"category": "Groceries", "amount": 7}, {"category": "Fuel", "amount": 5}
            ]
        }),
    );
    two.bring();
    assert!(two.send(id, None).is_none());
    assert_eq!(two.row(id).state, RowState::Conflict);
    assert_eq!(two.waits().conflicts, 1);
}

/// R25: what this machine did itself is no surprise, and neither is the interest.
#[test]
fn own_changes_and_interest_are_in_nobodys_way() {
    let two = Two::new();
    let first = two.queued(&two.asks("assign", json!({"category": "Groceries", "amount": 5})));
    let second = two.queued(&two.asks("assign", json!({"category": "Groceries", "amount": 6})));
    assert_eq!(two.here().waiting().unwrap(), [first, second]);
    assert!(two.send(first, None).unwrap().is_ok());
    two.bring();
    assert!(two.send(second, None).unwrap().is_ok());
    two.bring();
    assert_eq!(two.assigned("Groceries"), json!(6_000));

    let undo = two.queued(&two.asks("undo", json!({})));
    let version = two.there.budget().version;
    two.there.clock().set("2027-01-01".parse().unwrap(), 9, 0);
    two.there.new_day().unwrap();
    assert!(
        two.there.budget().version > version,
        "the interest of January"
    );
    two.bring();
    assert!(two.send(undo, None).unwrap().is_ok());
    two.are_the_same();
    assert_eq!(two.assigned("Groceries").as_i64(), Some(0), "of January");
    assert_eq!(two.row(undo).state, RowState::Saved);
}

/// R14, R31.
#[test]
fn what_is_refused_later_is_set_aside_until_the_log_brings_it() {
    let mut two = Two::new();
    let input = json!({"category": "Groceries", "amount": 5, "idempotency_key": "one"});
    let asks = two.asks("assign", input.clone());
    let id = two.queued(&asks);
    let Next::Send(late) = two.here().next(id, None, None).unwrap() else {
        panic!("nothing to send");
    };
    let refused = Problem::refused("Not today.");
    two.here().was_refused(id, &refused, false).unwrap();
    assert_eq!(two.here().waiting().unwrap(), Vec::<Id>::new());
    two.start_again();
    let again = two.here().find(&two.asks("assign", input)).err().unwrap();
    assert_eq!(
        (again.code, &again.message),
        (Code::Refused, &refused.message)
    );
    // The first try was on its way all the time.
    let device = Caller {
        door: Door::App,
        who: Who::Device(LAPTOP),
    };
    two.there.call("assign", late.body, device).unwrap();
    two.bring();
    assert_eq!(two.row(id).state, RowState::Dropped);
    assert!(matches!(
        two.here().find(&asks),
        Ok(Some(Found::Answered(_)))
    ));
    two.here().was_refused(id, &refused, true).unwrap();
    assert!(two.row(id).version.is_some(), "the log was first");
}

/// R34.
#[test]
fn an_assistant_is_held_to_its_limits_before_anything_is_queued() {
    let limit = Limit {
        amount: Some(Money::units(100)),
        lines: None,
        changes_an_hour: Some(2),
    };
    let two = Two::with(Limits {
        assistant: limit,
        scripts: limit,
    });
    let machine = || two.here().machine();
    let assistant = machine().add_connection("A", "mcp", "a", NOW).unwrap();
    let script = machine().add_connection("B", "token", "b", NOW).unwrap();
    let write = |who: Who, add: i64| {
        let caller = Caller {
            door: Door::Mcp,
            who,
        };
        let input = json!({"category": "Groceries", "add": add});
        two.write(&asked(two.here(), "assign", input, caller))
    };
    let version = two.there.budget().version;
    let refused = write(Who::Assistant(assistant), 101).unwrap_err();
    assert_eq!(refused.code, Code::OverLimit);
    assert!(two.here().waiting().unwrap().is_empty());
    assert_eq!(two.there.budget().version, version);

    for _ in 0..2 {
        write(Who::Assistant(assistant), 1).unwrap();
    }
    let refused = write(Who::Assistant(assistant), 1).unwrap_err();
    assert_eq!(refused.code, Code::OverLimit);
    // Each has its own, and the owner none.
    write(Who::Script(script), 1).unwrap();
    write(Who::Owner, 101).unwrap();
    two.here().clock().set("2026-12-15".parse().unwrap(), 11, 0);
    write(Who::Assistant(assistant), 1).unwrap();

    // The one that is checked again counts once.
    let caller = Caller {
        door: Door::Mcp,
        who: Who::Assistant(assistant),
    };
    let asks = asked(
        two.here(),
        "assign",
        json!({"category": "Groceries", "add": 1}),
        caller,
    );
    let id = two.queued(&asks);
    two.there("assign", json!({"category": "Fuel", "add": 1}));
    two.bring();
    assert!(two.send(id, Some(&asks)).unwrap().is_ok());
    two.bring();
    // Whoever is revoked meanwhile makes nothing.
    let asks = asked(
        two.here(),
        "assign",
        json!({"category": "Groceries", "add": 1}),
        Caller {
            who: Who::Script(script),
            ..caller
        },
    );
    let id = two.queued(&asks);
    machine().revoke_connection(script, NOW).unwrap();
    let refused = two.here().next(id, Some(&asks), None).err().unwrap();
    assert_eq!(refused.code, Code::Unauthorized);
}

/// R43, R14: a copy that disconnects, and a crash in the middle of that.
#[test]
fn a_main_server_makes_what_waited_when_it_was_a_copy() {
    for crashes in [false, true] {
        let mut two = Two::new();
        two.here().clock().set("2026-12-31".parse().unwrap(), 23, 0);
        let keyed = |category: &str, amount: i64, key: &str| json!({"category": category, "amount": amount, "idempotency_key": key});
        let sent = two.queued(&two.asks("assign", keyed("Groceries", 5, "sent")));
        two.queued(&two.asks("assign", keyed("Groceries", 6, "second")));
        let gone = two.transaction("Parking");
        let deleted = json!({"transaction": gone});
        let nothing = two.queued(&two.asks("delete_transaction", deleted.clone()));
        let twice = two.queued(&two.asks("delete_transaction", deleted));
        two.here().next(sent, None, None).unwrap();
        two.here().clock().set("2027-01-02".parse().unwrap(), 9, 0);
        if crashes {
            let machine = rusqlite::Connection::open(two.path.with_file_name("queue.db")).unwrap();
            let left = "UPDATE machine SET main_address = NULL, main_token = NULL";
            machine.execute(left, []).unwrap();
            two.start_again();
            two.here().clock().set("2027-01-02".parse().unwrap(), 9, 0);
            two.here().make_what_waits().unwrap();
        } else {
            two.here().leave_main("Disconnected").unwrap();
        }
        let here = two.here();
        assert!(!here.is_copy());
        assert_eq!(two.waits(), Waiting::default());
        let states = [sent, nothing, twice].map(|id| {
            let row = two.row(id);
            (row.state, row.version.is_some())
        });
        let saved = RowState::Saved;
        assert_eq!(states, [(saved, true), (saved, true), (saved, false)]);
        let all = log(here, 0);
        let own: Vec<_> = all.iter().filter(|one| one.made_at.is_some()).collect();
        let keys = own.iter().map(|one| {
            one.key
                .as_deref()
                .unwrap()
                .split_once('/')
                .unwrap()
                .1
                .to_owned()
        });
        assert_eq!(keys.take(2).collect::<Vec<_>>(), ["sent", "second"]);
        assert!(
            own.iter()
                .all(|one| one.made_on.unwrap().to_string() == "2026-12-31")
        );
        let month = json!({"category": "Groceries", "month": "2026-12"});
        let month = here.call("get_category", month, Caller::OWNER).unwrap();
        assert_eq!(month["category"]["assigned"]["milli"], json!(6_000));
        assert_eq!(here.check().unwrap(), Vec::<String>::new());
        // Whoever asks again has the first answer.
        let again = here
            .call("assign", keyed("Groceries", 5, "sent"), Caller::OWNER)
            .unwrap();
        assert!(again["change"].is_i64());
        // Nothing is made twice by another start.
        let version = here.budget().version;
        here.make_what_waits().unwrap();
        assert_eq!(here.budget().version, version);
    }
}

/// R54: what hello said is of the join it was asked for. By the next one this machine may follow another
/// main server.
#[test]
fn a_change_goes_only_to_the_main_server_that_is_followed_now() {
    let two = Two::new();
    let before = two.main();
    let asks = |add| two.asks("assign", json!({"category": "Groceries", "add": add}));
    let Ok(Some(Found::Queued(id))) = two.here().queue(&asks(1), Some(&before)) else {
        panic!("it is not queued");
    };
    two.join();
    let late = two.here().next(id, Some(&asks(1)), Some(&before)).unwrap();
    assert!(matches!(late, Next::Another));
    assert_eq!(two.row(id).state, RowState::Queued, "nobody has it");
    assert!(two.here().queue(&asks(2), Some(&before)).unwrap().is_none());
    assert_eq!(two.waits().queued, 1);

    // It is the same budget, so what waited goes to the main server of now.
    let next = two.here().next(id, None, Some(&two.main())).unwrap();
    assert!(matches!(next, Next::Send(_)));
    let now = two.main();
    two.here().leave_main("Disconnected").unwrap();
    assert!(two.here().queue(&asks(3), Some(&now)).unwrap().is_none());
    assert_eq!(two.waits().queued, 0, "it is made here (R43)");
}

/// R19.
#[test]
fn a_clock_that_is_wrong_is_put_right_before_a_change_is_sent() {
    for (day, becomes) in [
        // The clock is behind: it was not made before the last version here.
        ("1970-01-02", None),
        ("2026-12-16", Some("2026-12-16")),
        ("2026-12-17", Some("2026-12-17")),
        ("2027-06-01", Some("2026-12-15")),
    ] {
        let two = Two::new();
        two.there("assign", json!({"category": "Fuel", "add": 1}));
        two.bring();
        two.here().clock().set(day.parse().unwrap(), 9, 0);
        let asks = two.asks("assign", json!({"category": "Groceries", "add": 1}));
        let Ok(Some(Found::Queued(id))) = two.here().queue(&asks, Some(&two.main())) else {
            panic!("it is not queued");
        };
        let row = two.row(id);
        match becomes {
            Some(becomes) => assert_eq!(row.made_on.to_string(), becomes),
            None => assert_eq!(
                (row.made_at, &*row.made_on.to_string()),
                (NOW, "2026-12-15")
            ),
        }
        assert!(two.send(id, Some(&asks)).unwrap().is_ok(), "{day}");
    }
}

/// What was looked up is in the exact input, and the caller is still told of it.
#[test]
fn what_was_looked_up_is_told() {
    let two = Two::new();
    let title = json!({"amount": 12, "title": "Parking", "account": "Current"});
    let there = two.there.call(
        "add_transaction",
        json!({"amount": 12, "title": "Parking", "account": "Current", "dry_run": true}),
        Caller::OWNER,
    );
    let notes = there.unwrap()["effect"]["notes"].clone();
    assert!(!notes.as_array().unwrap().is_empty());
    let answer = two.done("add_transaction", title);
    assert_eq!(answer["effect"]["notes"], notes);
    // Also when it was checked once more.
    let asks = two.asks(
        "add_transaction",
        json!({"amount": 13, "title": "Parking", "account": "Current"}),
    );
    let id = two.queued(&asks);
    two.there("assign", json!({"category": "Fuel", "add": 1}));
    two.bring();
    two.send(id, Some(&asks)).unwrap().unwrap();
    two.bring();
    let answer = two.here().answer(id, false, true).unwrap().unwrap().value;
    assert!(answer["effect"]["notes"].as_array().unwrap().len() >= notes.as_array().unwrap().len());
}

/// An undo that takes later changes with it is one answer.
#[test]
fn several_that_are_undone_at_once_are_one_answer() {
    let two = Two::new();
    let transaction = two.transaction("Parking");
    let edit = |title: &str| json!({"transaction": transaction, "title": title});
    let first = two.done("edit_transaction", edit("Garage"));
    two.done("edit_transaction", edit("Car park"));
    let undo = json!({"change": first["change"], "choice": "undo_later", "patch": true});
    let version = two.here().budget().version;
    let answer = two.done("undo", undo);
    assert_eq!(answer["version"], json!(version + 2));
    assert_eq!(answer["patch"].as_array().unwrap().len(), 2);
    two.are_the_same();
}

/// A device of the main server is no caller of a copy.
#[test]
fn a_copy_takes_no_change_of_another_machine() {
    let two = Two::new();
    two.here().add_device("Phone", &"1".repeat(64)).unwrap();
    let device = Caller {
        door: Door::App,
        who: Who::Device(LAPTOP),
    };
    let input = json!({
        "category": "Fuel", "add": 1, "idempotency_key": "phone/1", "made_at": NOW,
        "made_on": "2026-12-15"
    });
    let refused = two
        .here()
        .queue(&asked(two.here(), "assign", input, device), None);
    assert_eq!(refused.unwrap_err().code, Code::Replaced);
    assert!(two.here().waiting().unwrap().is_empty());
}
