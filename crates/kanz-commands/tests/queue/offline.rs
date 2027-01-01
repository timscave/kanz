//! A copy that goes on while its main server is away: what it changes is queued, and made on an
//! `offline.db` that can be thrown away at any moment.

use std::sync::{Arc, Barrier};

use kanz_commands::conflicts::Reason;
use kanz_commands::queue::{Found, Main, Next, answer_without_a_budget};
use kanz_commands::{Caller, Commands, Door, Limit, Limits, Who};
use kanz_core::{Id, Money};
use kanz_ops::{Code, Problem};
use kanz_store::{Numbers, REAL_NUMBERS_END, RowState, can_be_read};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::{LAPTOP, NOW, Two, asked, log};

/// Nothing can be saved on the `offline.db`, as on a full disk.
const NO_ROOM: &str = "CREATE TRIGGER no_room BEFORE INSERT ON applications
                       BEGIN SELECT RAISE(ABORT, 'the disk is full'); END";

impl Two {
    /// The main server does not answer any more. What waits is in the budget from here on.
    pub(crate) fn away(&mut self) {
        let offline = self.here.as_ref().unwrap().go_offline().unwrap();
        self.here = Some(Arc::new(offline));
    }

    /// Nothing waits any more, so the copy is back on the budget of the main server.
    pub(crate) fn back(&mut self) {
        let offline = self.here.take().unwrap();
        self.here = Some(Arc::into_inner(offline).unwrap().leave_offline());
    }

    /// The `offline.db`, for another program that does something to it.
    fn offline_file(&self) -> Connection {
        Connection::open(self.path.with_file_name("offline.db")).unwrap()
    }

    fn does(&self, name: &str, input: Value) -> Result<Value, Problem> {
        self.here().call(name, input, Caller::OWNER)
    }

    pub(crate) fn makes(&self, name: &str, input: Value) -> Value {
        self.does(name, input)
            .unwrap_or_else(|problem| panic!("{name}: {problem}"))
    }

    fn refuses(&self, name: &str, input: Value) -> Problem {
        match self.does(name, input) {
            Err(problem) => problem,
            Ok(answer) => panic!("{name} is not refused: {}", answer["did"]),
        }
    }

    /// Sends everything that waits.
    pub(crate) fn sends_all(&self) {
        self.bring();
        for id in self.here().waiting().unwrap() {
            if let Some(sent) = self.send(id, None) {
                sent.unwrap();
            }
            self.bring();
        }
    }

    /// What is assigned to a category in the budget that is shown here.
    pub(crate) fn assigned_here(&self, category: &str) -> i64 {
        let found = self.makes("get_category", json!({"category": category}));
        found["category"]["assigned"]["milli"].as_i64().unwrap()
    }

    /// The last changes and what was last done to a loan, with the numbers that both have in this file.
    fn shown(&self) -> [Value; 2] {
        let mut changes = self.makes("list_changes", json!({"limit": 6}));
        let loan = json!({"account": "Car loan", "limit": 2});
        let mut loan = self.makes("find_transactions", loan);
        [changes["changes"].take(), loan["transactions"].take()]
    }

    fn last_row(&self) -> kanz_store::QueueRow {
        self.row(*self.here().waiting().unwrap().last().unwrap())
    }
}

fn number(value: &Value) -> Id {
    value
        .as_i64()
        .unwrap_or_else(|| panic!("{value} is no number"))
}

/// The answer without the version, which is a new one each time the file is made.
fn but_its_version(answer: &Value) -> Value {
    let mut answer = answer.clone();
    answer["version"] = Value::Null;
    answer
}

/// R1, R2, R12, R20, R46: a change that was let through just before the connection went is in the new
/// file, and the ones after it are made there one by one.
#[test]
fn what_waits_is_in_the_budget_that_is_shown() {
    let mut two = Two::new();
    let before = two.here().budget().version;
    let asks = two.asks(
        "assign",
        json!({"category": "Groceries", "amount": 77, "idempotency_key": "first"}),
    );
    let first = two.queued(&asks);
    two.away();
    assert!(two.here().is_offline() && !two.here().is_behind());
    assert_eq!(two.assigned_here("Groceries"), 77_000);
    // Its caller waited for the main server, and is told what it has here.
    let told = two.here().is_queued(first, true).unwrap().value;
    assert_eq!(told["queued"], true);
    assert_eq!(told["change"], Numbers::TEMPORARY.change);
    assert_eq!(told["undo"]["change"], told["change"]);
    assert_eq!(told["patch"].as_array().unwrap().len(), 1);

    let bought = json!({"amount": 12, "title": "Bakery", "category": "Groceries",
                        "account": "Current", "patch": true, "reason": "Bread"});
    let second = two.makes("add_transaction", bought);
    assert_eq!(second["queued"], true);
    assert_eq!(second["change"], Numbers::TEMPORARY.change + 1);
    assert_eq!(second["record"], Numbers::TEMPORARY.record);
    assert_eq!(second["patch"][0]["after"]["id"], second["record"]);
    let version = second["version"].as_u64().unwrap();
    assert_eq!(version, two.here().budget().version);
    assert!(version > Numbers::TEMPORARY.version);
    assert_eq!(two.waits().queued, 2);
    let row = two.last_row();
    assert_eq!((row.state, row.did.based_on), (RowState::Queued, before));
    assert_eq!(row.reason.as_deref(), Some("Bread"));

    let history = |two: &Two| {
        let some = two.makes("list_changes", json!({"limit": 3}));
        let some = some["changes"].as_array().unwrap().clone();
        some.iter()
            .map(|one| (one["did"].clone(), one["queued"] == true))
            .collect::<Vec<_>>()
    };
    let mut seen = history(&two);
    assert_eq!(
        seen.iter().map(|one| one.1).collect::<Vec<_>>(),
        [true, true, false]
    );
    // Nothing of it is in the budget of the main server.
    assert_eq!(two.here().confirmed().budget().version, before);
    assert!(
        !two.here()
            .confirmed()
            .store()
            .has_temporary_numbers()
            .unwrap()
    );

    two.sends_all();
    two.back();
    assert!(!two.here().is_offline());
    assert!(!two.path.with_file_name("offline.db").exists());
    assert_eq!(two.assigned_here("Groceries"), 77_000);
    seen.iter_mut().for_each(|one| one.1 = false);
    assert_eq!(history(&two), seen);
    assert_eq!(two.waits().queued, 0);
    two.are_the_same();
}

/// R13, R20, R51: the same key again, on the same file, on one that was made again, and on the one of the
/// main server.
#[test]
fn a_retry_gets_the_first_answer_whichever_file_is_shown() {
    let mut two = Two::new();
    two.away();
    let input = json!({"amount": 12, "title": "Bakery", "category": "Groceries", "account": "Cash",
                       "idempotency_key": "once", "patch": true});
    let first = two.makes("add_transaction", input.clone());
    assert_eq!(two.makes("add_transaction", input.clone()), first);
    for _ in 0..2 {
        two.start_again();
        two.away();
        let again = two.makes("add_transaction", input.clone());
        assert_eq!(but_its_version(&again), but_its_version(&first));
        assert!(again["version"].as_u64() > first["version"].as_u64());
    }
    let mut other = input.clone();
    other["amount"] = json!(13);
    assert_eq!(two.refuses("add_transaction", other).code, Code::KeyReused);
    assert_eq!(two.waits().queued, 1);

    // It is saved there by now, and the copy still shows its own file.
    two.sends_all();
    let retry = |two: &Two| {
        let here = two.here();
        here.call_for(
            here.history(),
            "add_transaction",
            input.clone(),
            Caller::OWNER,
        )
        .unwrap()
    };
    let saved = retry(&two);
    assert!(!saved.of_this_file, "it is of `kanz.db`");
    for field in ["record", "change", "version"] {
        assert!(number(&saved.value[field]) <= REAL_NUMBERS_END, "{field}");
    }
    assert_eq!(saved.value["did"], first["did"]);
    assert!(saved.value.get("queued").is_none());
    two.back();
    let last = retry(&two);
    assert!(last.of_this_file);
    assert_eq!(last.value, saved.value);
    assert_eq!(two.times(first["did"].as_str().unwrap()), 1);
}

/// R13: no row has the key any more, and an `offline.db` is shown. The log of `kanz.db` knows the change, also
/// when the budget that is shown has all of it already.
#[test]
fn a_retry_is_known_from_the_log_alone_under_an_offline_file() {
    let mut two = Two::new();
    let adds = json!({"category": "Groceries", "add": "120+35.50", "idempotency_key": "adds"});
    let sets = json!({"category": "Eating out", "amount": "1,200", "idempotency_key": "sets"});
    let asks = [adds, sets];
    let first = asks.clone().map(|asks| two.done("assign", asks));
    two.forget();
    let waits = json!({"category": "Groceries", "amount": 77, "idempotency_key": "waits"});
    two.queued(&two.asks("assign", waits));
    two.away();
    for (asks, first) in asks.iter().zip(&first) {
        let again = two.makes("assign", asks.clone());
        assert_eq!(again["change"], first["change"]);
        assert_eq!(again["queued"], Value::Null);
    }
    let mut other = asks[0].clone();
    other["add"] = json!("120+35.51");
    let refused = two.refuses("assign", other);
    assert_eq!(refused.code, Code::KeyReused);
    assert_eq!(
        refused.message,
        "This key was used before, and this was done with it: Assigned 155.50 to Groceries."
    );
    assert_eq!(two.waits().queued, 1);
    assert_eq!(two.assigned_here("Groceries"), 77_000);
}

/// Somebody put an older `kanz.db` on the copy while changes waited (R13). They are not compared with that one,
/// and are made once the log has brought the rest.
#[test]
fn what_waits_is_not_set_aside_on_an_older_file() {
    let mut two = Two::new();
    let older = two.path.with_file_name("older.db");
    kanz_store::copy_file(&two.path, &older).unwrap();
    let made = two.there(
        "add_transaction",
        json!({"amount": 12, "title": "Bakery", "category": "Groceries", "account": "Cash"}),
    );
    two.bring();
    two.away();
    let deletes = json!({"transaction": made["record"], "idempotency_key": "deletes"});
    assert_eq!(two.makes("delete_transaction", deletes)["queued"], true);
    // It is about what one before it made.
    let adds = json!({"amount": 3, "title": "Tea", "category": "Groceries", "account": "Cash"});
    let added = two.makes("add_transaction", adds);
    let edits = json!({"transaction": added["record"], "amount": 4});
    assert_eq!(two.makes("edit_transaction", edits)["queued"], true);

    two.here = None;
    kanz_store::remove_whole(&two.path).unwrap();
    std::fs::rename(&older, &two.path).unwrap();
    two.start_again();
    two.away();
    assert_eq!((two.waits().queued, two.waits().conflicts), (3, 0));
    two.sends_all();
    assert_eq!((two.waits().queued, two.waits().conflicts), (0, 0));
    two.back();
    assert_eq!(two.times("Deleted −12.00 for Bakery in Groceries"), 1);
}

/// Why this change waits for a choice, when it is one of the conflicts.
fn why(two: &Two, id: Id) -> Option<Reason> {
    let all = two.here().list_conflicts().unwrap().conflicts;
    all.iter().find(|one| one.conflict == id).map(|one| one.why)
}

/// R43, R44: a copy whose `kanz.db` is an older file goes on alone, so it never gets the rest. The numbers from
/// after that file go to something else here. What was made on them, or with one of them, is asked about.
#[test]
fn what_an_older_file_does_not_have_is_not_changed_by_its_number() {
    goes_on_alone(|here| here.leave_main("Disconnected").unwrap());
}

/// The same for one that takes the place of its main server.
#[test]
fn a_promoted_older_file_does_not_change_what_has_the_number_now() {
    goes_on_alone(|here| drop(here.take_over(0, "Became the main server").unwrap()));
}

fn goes_on_alone(goes: impl Fn(&Commands)) {
    let mut two = Two::new();
    let older = two.path.with_file_name("older.db");
    kanz_store::copy_file(&two.path, &older).unwrap();
    let adds = |title: &str| json!({"amount": 3, "title": title, "category": "Groceries", "account": "Cash"});
    // These wait the whole time, and get the numbers of the three that the older file does not have.
    let before = ["Books", "Cinema", "Snacks"]
        .map(|title| two.queued(&two.asks("add_transaction", adds(title))));
    two.away();
    let tea = two.makes("add_transaction", adds("Tea"));
    let sent = two.last_row().id;
    let edits = json!({"transaction": tea["record"], "amount": 4});
    two.makes("edit_transaction", edits);
    let edited = two.last_row().id;
    two.send(sent, None).unwrap().unwrap();
    let bakery = two.there("add_transaction", adds("Bakery"));
    two.bring();
    assert_eq!(two.row(sent).state, RowState::Saved);
    two.back();
    let deletes = json!({"transaction": bakery["record"]});
    let deleted = two.queued(&two.asks("delete_transaction", deletes));
    // This one is in a conflict already, and nobody may keep it now.
    let tram = two.there("add_transaction", adds("Tram"));
    two.bring();
    let edits = |amount: i64| json!({"transaction": tram["record"], "amount": amount});
    let set_aside = two.queued(&two.asks("edit_transaction", edits(4)));
    two.there("edit_transaction", edits(5));
    two.bring();
    assert!(two.send(set_aside, None).is_none());
    assert_eq!(why(&two, set_aside), Some(Reason::Changed));

    two.here = None;
    kanz_store::remove_whole(&two.path).unwrap();
    std::fs::rename(&older, &two.path).unwrap();
    two.start_again();
    goes(two.here());
    let version = two.here().budget().version;
    let all = log(two.here(), version - 3);
    let did: Vec<_> = all.iter().map(|one| &*one.change.did).collect();
    assert_eq!(
        did,
        [
            "Added −3.00 for Books in Groceries",
            "Added −3.00 for Cinema in Groceries",
            "Added −3.00 for Snacks in Groceries"
        ]
    );
    for id in before {
        assert_eq!(two.row(id).state, RowState::Saved);
    }
    for id in [deleted, set_aside] {
        assert_eq!(why(&two, id), Some(Reason::Unreadable));
    }
    for id in [edited, deleted, set_aside] {
        assert_eq!(
            two.row(id).state,
            RowState::Conflict,
            "{}",
            two.row(id).did.did
        );
    }
    assert_eq!((two.waits().queued, two.waits().conflicts), (0, 3));
}

/// R31, R44: a form was opened on an `offline.db` whose budget had more than the older file has. Its version stands
/// for one that means nothing here, so it is compared with all that was done here.
#[test]
fn a_form_from_before_an_older_file_is_compared_from_the_beginning() {
    let mut two = Two::new();
    let older = two.path.with_file_name("older.db");
    kanz_store::copy_file(&two.path, &older).unwrap();
    let parking = two.transaction("Parking");
    for amount in [21, 22, 23] {
        two.there("assign", json!({"category": "Fun", "amount": amount}));
    }
    two.bring();
    two.away();
    let spent = json!({"amount": 3, "title": "Tea", "category": "Fun", "account": "Cash"});
    let seen = two.makes("add_transaction", spent)["version"].clone();
    two.here = None;
    kanz_store::remove_whole(&two.path).unwrap();
    std::fs::rename(&older, &two.path).unwrap();
    two.start_again();
    two.here().leave_main("Disconnected").unwrap();
    two.makes(
        "edit_transaction",
        json!({"transaction": parking, "amount": 40}),
    );
    // Without the repair the form is good again now: this budget has a version with that number.
    for amount in [31, 32, 33] {
        two.makes("assign", json!({"category": "Fun", "amount": amount}));
    }
    let form = json!({"transaction": parking, "amount": 41, "based_on": seen});
    assert_eq!(two.refuses("edit_transaction", form).code, Code::Stale);
}

/// R22, R49: somebody still has the temporary numbers after the main server gave the real ones.
#[test]
fn a_temporary_number_stands_for_the_same_record_later() {
    let mut two = Two::new();
    two.away();
    let made = two.makes(
        "add_transaction",
        json!({"amount": 12, "title": "Bakery", "category": "Groceries", "account": "Cash"}),
    );
    let (record, change) = (number(&made["record"]), number(&made["change"]));
    let seen = made["version"].clone();
    let title = |two: &Two| {
        let detail = two.makes("get_change", json!({"change": change}));
        detail["change"]["did"].clone()
    };
    two.sends_all();
    // The file here still has it under this number.
    assert_eq!(title(&two), made["did"]);
    let edit = json!({"transaction": record, "amount": 13, "based_on": seen});
    assert_eq!(two.makes("edit_transaction", edit)["queued"], true);
    two.sends_all();
    two.back();

    assert_eq!(title(&two), made["did"]);
    let edited = two.done(
        "edit_transaction",
        json!({"transaction": record, "amount": 14}),
    );
    assert!(number(&edited["record"]) <= REAL_NUMBERS_END);
    // Whoever saw it then saw a budget made from an older one. That may refuse what was fine.
    let old = json!({"transaction": record, "amount": 15, "based_on": seen});
    let refused = two
        .write(&two.asks("edit_transaction", old.clone()))
        .unwrap_err();
    assert_eq!(refused.code, Code::Stale);
    // The same on another file that was made since.
    two.away();
    assert_eq!(title(&two), made["did"]);
    assert_eq!(two.refuses("edit_transaction", old).code, Code::Stale);
    let gone = two.makes("delete_transaction", json!({"transaction": record}));
    assert_eq!(gone["record"], edited["record"]);
    let input: Value = serde_json::from_str(two.last_row().input.as_deref().unwrap()).unwrap();
    assert_eq!(input["transaction"], edited["record"]);
    two.sends_all();
    two.back();
    two.are_the_same();
    // One that nobody ever had, and a version that is still to come.
    let nowhere = json!({"transaction": record + 1000});
    assert_eq!(two.refuses_one(nowhere), Code::NotFound);
}

impl Two {
    fn refuses_one(&self, input: Value) -> Code {
        self.write(&self.asks("delete_transaction", input))
            .unwrap_err()
            .code
    }
}

/// R12: no budget here can be opened, and the queue says what became of a change. When another main server is
/// followed since, the queue left with the budget from before, and nothing here knows of the change.
#[test]
fn a_change_is_answered_without_a_budget() {
    let (two, other) = (Two::new(), Two::new());
    let id = two.queued(&two.asks("assign", json!({"category": "Groceries", "add": 5})));
    let answer = |of: &Two| {
        let failed = Problem::new(Code::Internal, "The budget cannot be opened.");
        answer_without_a_budget(&of.path, id, 7, failed)
    };
    let queued = answer(&two).unwrap().value;
    assert_eq!(
        (&queued["queued"], &queued["change"]),
        (&json!(true), &Value::Null)
    );

    let next = |of: &Two| answer(of).err().and_then(|refused| refused.next).unwrap();
    assert_eq!(
        next(&other),
        "Your change may have gone with the budget that was here before. Look on its main server before you \
         make it again."
    );
    let queue = Connection::open(two.path.with_file_name("queue.db")).unwrap();
    queue.execute("UPDATE queue SET effect = 'x'", []).unwrap();
    assert_eq!(
        next(&two),
        "Your change is kept on this computer. Look at the budget before you make it again."
    );
}

/// R33: loans look right, and nothing in the queue is about interest that the main server does not have.
#[test]
fn interest_that_is_only_here_is_not_final() {
    let mut two = Two::new();
    let day = "2027-01-02".parse().unwrap();
    two.here().clock().set(day, 9, 0);
    two.away();
    let interest = |two: &Two| {
        let found = json!({"account": "Car loan", "limit": 5});
        let found = two.makes("find_transactions", found);
        let mut found = found["transactions"].as_array().unwrap().iter();
        let found = found.find(|one| one["kind"] == "interest").unwrap();
        assert_eq!(found["date"], "2027-01-01", "{found}");
        found.clone()
    };
    let added = interest(&two);
    let here = number(&added["id"]);
    assert!(here > REAL_NUMBERS_END);
    let groceries = two.transaction("Parking");
    let last = two.makes("list_changes", json!({"limit": 1}))["changes"][0].clone();
    assert_eq!(last["automatic"], true);
    assert!(last.get("queued").is_none(), "it is never sent");
    for (name, input) in [
        (
            "edit_transaction",
            json!({"transaction": here, "amount": 1}),
        ),
        ("delete_transaction", json!({"transaction": here})),
        (
            "set_category",
            json!({"transactions": [here, groceries], "category": "Fuel"}),
        ),
    ] {
        for dry_run in [true, false] {
            let mut input = input.clone();
            input["dry_run"] = json!(dry_run);
            let refused = two.refuses(name, input);
            assert_eq!(
                (&*refused.message, refused.next.as_deref()),
                (
                    "This interest is not final until the main server has added it.",
                    Some("Change it once this computer is up to date again.")
                ),
                "{name}"
            );
        }
    }
    assert_eq!(two.waits().queued, 0);
    // A payment is about the loan, so it goes.
    two.makes(
        "record_loan_payment",
        json!({"loan": "Car loan", "amount": 50}),
    );

    two.there.clock().set(day, 9, 0);
    two.there.new_day().unwrap();
    two.sends_all();
    two.back();
    let added = interest(&two);
    assert!(number(&added["id"]) <= REAL_NUMBERS_END);
    two.done("delete_transaction", json!({"transaction": added["id"]}));
    two.are_the_same();
}

/// What is on the car loan, in thousandths.
fn owes(of: &Commands) -> i64 {
    let budget = of.budget();
    let loan = budget.loans().find(|loan| loan.rate > 0).unwrap();
    budget.balance(loan.account).milli()
}

/// A loan that is reconciled on the first of January, with the interest that the copy shows.
fn reconciled_on_the_first() -> (Two, Id) {
    let mut two = Two::new();
    two.here().clock().set("2027-01-01".parse().unwrap(), 9, 0);
    two.away();
    let owes = owes(two.here());
    assert!(owes < self::owes(&two.there), "the interest is in it");
    let balance = Money::from_milli(owes).to_string();
    two.makes(
        "reconcile",
        json!({"account": "Car loan", "balance": balance}),
    );
    let id = two.last_row().id;
    (two, id)
}

/// The main server, where it is still December.
fn the_day_before(two: &Two) -> Main {
    let mut main = two.main();
    main.day.today = "2026-12-31".parse().unwrap();
    main
}

/// R25, R32: the month begins at the copy first, as in another time zone. The main server adds the interest before the
/// change, so it is no difference for the copy either.
#[test]
fn a_loan_reconciled_on_the_first_goes_to_a_main_server_that_is_a_day_behind() {
    for is_paid_there in [false, true] {
        let (mut two, id) = reconciled_on_the_first();
        two.there.clock().set("2026-12-31".parse().unwrap(), 9, 0);
        if is_paid_there {
            let payment = json!({"loan": "Car loan", "amount": 50});
            two.there("record_loan_payment", payment);
            two.bring();
        }
        let version = two.here().confirmed().budget().version;
        let next = two
            .here()
            .confirmed()
            .next(id, None, Some(&the_day_before(&two)));
        assert_eq!(two.here().confirmed().budget().version, version, "R5");
        let row = two.row(id);
        if is_paid_there {
            assert!(matches!(next, Ok(Next::Over)));
            assert_eq!(row.state, RowState::Conflict, "{:?}", row.problem);
            continue;
        }
        let Ok(Next::Send(change)) = next else {
            panic!("{:?}: {:?}", row.state, row.problem);
        };
        let device = Caller {
            door: Door::Api,
            who: Who::Device(LAPTOP),
        };
        (two.there)
            .call(change.operation.name(), change.body, device)
            .unwrap();
        two.bring();
        assert_eq!(two.row(id).state, RowState::Saved);
        two.back();
        two.are_the_same();
        let new = log(&two.there, version);
        let interest = new.iter().filter(|one| one.change.automatic);
        assert_eq!(interest.count(), 1, "the interest is there once");
    }
}

/// R26: the same for a change that somebody waits for, when the budget moved on. It is compared with the interest, and
/// it is still made on the version that `kanz.db` has.
#[test]
fn a_new_change_on_the_first_is_checked_with_the_interest() {
    let two = Two::new();
    two.here().clock().set("2027-01-01".parse().unwrap(), 9, 0);
    let balance = |of: i64| {
        let balance = Money::from_milli(of).to_string();
        json!({"account": "Car loan", "balance": balance})
    };
    let before = owes(&two.there);
    let loan = two.asks("reconcile", balance(before));
    let assign = two.asks("assign", json!({"category": "Groceries", "add": 1}));
    let [loan_id, assign_id] = [&loan, &assign].map(|asked| two.queued(asked));
    two.there("assign", json!({"category": "Fuel", "add": 1}));
    two.bring();
    let version = two.here().budget().version;
    let main = the_day_before(&two);

    let refused = two.here().next(loan_id, Some(&loan), Some(&main));
    let refused = refused.err().map(|problem| problem.code);
    assert_eq!(refused, Some(Code::Differs), "the interest");
    let next = two.here().next(assign_id, Some(&assign), Some(&main));
    let Ok(Next::Send(change)) = next else {
        panic!("it is not sent");
    };
    assert_eq!(change.based_on, version);
    assert_eq!(change.body["based_on"], json!(version));
    assert_eq!(two.row(assign_id).did.based_on, version);
    assert_eq!(two.here().budget().version, version, "R5");
}

/// The same when this machine is the main server by then, and its clock was put right.
#[test]
fn a_loan_reconciled_on_the_first_is_made_on_the_day_before() {
    let (mut two, id) = reconciled_on_the_first();
    two.back();
    two.here().clock().set("2026-12-31".parse().unwrap(), 9, 0);
    two.here().leave_main("Disconnected").unwrap();
    let row = two.row(id);
    assert_eq!(row.state, RowState::Saved, "{:?}", row.problem);
    assert_eq!(two.here().check().unwrap(), Vec::<String>::new());
}

/// R2, R25, R30: when the file is made again, each change is compared with what others did since.
#[test]
fn what_others_changed_meanwhile_sets_a_change_aside() {
    let mut two = Two::new();
    two.away();
    let keyed = |category: &str, what: &str, amount: i64, key: &str| json!({"category": category, (what): amount, "idempotency_key": key});
    let fuel = two.assigned_here("Fuel");
    two.makes("assign", keyed("Groceries", "amount", 5, "set"));
    let set = two.last_row().id;
    two.makes("assign", keyed("Groceries", "add", 1, "added"));
    two.makes("assign", keyed("Fuel", "add", 2, "fuel"));
    two.there("assign", json!({"category": "Groceries", "amount": 900}));
    two.bring();
    assert_eq!(
        two.assigned_here("Groceries"),
        6_000,
        "the file is as it was"
    );

    two.start_again();
    two.away();
    let row = two.row(set);
    assert_eq!(row.state, RowState::Conflict);
    let why: Problem = serde_json::from_str(row.problem.as_deref().unwrap()).unwrap();
    assert_eq!((why.code, why.changes.len()), (Code::Stale, 1));
    // R29: what was added to the amount that was set waits with it.
    assert_eq!(two.assigned_here("Groceries"), 900_000);
    assert_eq!(two.assigned_here("Fuel"), fuel + 2_000);
    assert_eq!((two.waits().queued, two.waits().conflicts), (1, 1));
    // Whoever asks again hears of it, and where it is.
    let again = two.refuses("assign", keyed("Groceries", "amount", 5, "set"));
    let kept = format!(
        "It is kept under Conflicts, with the number {set}. Keep mine to make your change on top of the \
         budget as it is, or keep theirs to go on without it."
    );
    let told = Problem {
        message: "The same thing was changed twice.".to_owned(),
        next: Some(kept),
        ..why
    };
    assert_eq!(again, told);

    // What this machine did itself is nobody else's, also once it is saved there (R25).
    two.makes("assign", json!({"category": "Groceries", "add": 3}));
    two.makes("assign", json!({"category": "Groceries", "amount": 950}));
    let waiting = two.here().waiting().unwrap();
    assert_eq!(waiting.len(), 3);
    for id in &waiting[..2] {
        assert!(two.send(*id, None).unwrap().is_ok());
        two.bring();
    }
    two.start_again();
    two.away();
    assert_eq!(two.waits().conflicts, 1);
    assert_eq!(two.assigned_here("Groceries"), 950_000);
    two.sends_all();
    two.back();
    two.are_the_same();
}

/// R47: the second one sees what the first one did.
#[test]
fn two_changes_of_one_record_at_the_same_moment_see_each_other() {
    let mut two = Two::new();
    two.away();
    let based_on = two.here().budget().version;
    let both = Barrier::new(2);
    let answers = std::thread::scope(|scope| {
        let threads = [300, 450].map(|amount| {
            let (two, both) = (&two, &both);
            scope.spawn(move || {
                both.wait();
                let input =
                    json!({"category": "Groceries", "amount": amount, "based_on": based_on});
                two.does("assign", input)
            })
        });
        threads.map(|one| one.join().unwrap())
    });
    let refused: Vec<_> = answers
        .iter()
        .filter_map(|one| one.as_ref().err())
        .collect();
    assert_eq!(refused.len(), 1);
    assert_eq!(
        (refused[0].code, refused[0].changes.len()),
        (Code::Stale, 1)
    );
    assert_eq!(two.waits().queued, 1, "nothing of the other one is queued");
}

/// R18, R21, and "Undo of a change that is still queued" in the hard places.
#[test]
fn undo_and_redo_work_on_what_is_queued() {
    let mut two = Two::new();
    let before = two.there.budget().version;
    let there = two.there("assign", json!({"category": "Fuel", "add": 1}));
    two.bring();
    two.away();
    let made = two.makes("assign", json!({"category": "Groceries", "amount": 5}));
    let undone = two.makes("undo", json!({}));
    assert_eq!(undone["change"], made["change"], "the latest one here");
    assert_eq!(undone["undo"]["operation"], "redo");
    let again = two.refuses("undo", json!({"change": made["change"]}));
    assert_eq!(again.code, Code::NothingToDo);
    // Then the one of the main server.
    assert_eq!(two.makes("undo", json!({}))["change"], there["change"]);
    two.makes("redo", json!({"change": made["change"]}));
    assert_eq!(two.waits().queued, 4, "each is sent");
    assert_eq!(two.assigned_here("Groceries"), 5_000);
    let figures = |two: &Two| {
        let mut history = two.makes("list_changes", json!({"limit": 3}));
        for change in history["changes"].as_array_mut().unwrap() {
            for field in ["id", "queued"] {
                change.as_object_mut().unwrap().remove(field);
            }
        }
        (history, two.makes("get_month", json!({})))
    };
    let was = figures(&two);
    two.start_again();
    two.away();
    assert_eq!(figures(&two), was);
    two.sends_all();
    two.back();
    assert_eq!(figures(&two), was);
    assert_eq!(two.there.budget().version, before + 5);
    two.are_the_same();
}

/// What was last done with a change says whether the main server has it, also for one that it had before.
#[test]
fn history_says_which_changes_are_queued() {
    let mut two = Two::new();
    let old = two.there("assign", json!({"category": "Fuel", "add": 1}));
    two.bring();
    let queued = |two: &Two| {
        let list = two.makes("list_changes", json!({}));
        let all = list["changes"].as_array().unwrap().clone();
        let queued = all.into_iter().filter(|one| one["queued"] == true);
        queued.map(|one| one["id"].clone()).collect::<Vec<_>>()
    };
    two.away();
    assert!(queued(&two).is_empty());
    let new = two.makes("assign", json!({"category": "Groceries", "add": 1}));
    assert_eq!(queued(&two), [new["change"].clone()]);
    two.makes("undo", json!({"change": old["change"]}));
    assert_eq!(queued(&two), [new["change"].clone(), old["change"].clone()]);
    let detail = two.makes("get_change", json!({"change": old["change"]}));
    assert_eq!(detail["change"]["queued"], true);
    two.sends_all();
    two.back();
    assert!(queued(&two).is_empty());
}

/// R5: a backup has only its day for a name.
#[test]
fn a_backup_and_a_check_are_of_the_budget_of_the_main_server() {
    let mut two = Two::new();
    two.away();
    two.makes("assign", json!({"category": "Groceries", "amount": 5}));
    let admin = |name: &str| {
        let operation = kanz_commands::admin::admin(name).unwrap();
        (operation.run)(json!({}), two.here(), Who::Owner).unwrap()
    };
    let backups = admin("make_backup");
    let [only] = backups["files"].as_array().unwrap().as_slice() else {
        panic!("{backups}");
    };
    assert_eq!(only["name"], "kanz-2026-12-15.db");
    let folder = two.path.with_file_name("backups");
    let backup = folder.join("kanz-2026-12-15.db");
    let whole = |path: &std::path::Path| {
        let file = kanz_store::open_reader(path).unwrap();
        json!(kanz_store::whole_after(&file, 0).unwrap())
    };
    assert_eq!(whole(&backup), whole(&two.path));
    // Nothing is made by itself there, day after day.
    for day in ["2026-12-16", "2026-12-17"] {
        two.here().clock().set(day.parse().unwrap(), 9, 0);
        two.here().daily().unwrap();
    }
    assert_eq!(kanz_commands::backups_in(&folder).len(), 1);

    assert_eq!(admin("check_books")["fine"], true);
    let status = admin("get_status");
    assert_eq!(status["file"], json!(two.path));
    assert_eq!(
        status["changes"],
        two.here().confirmed().budget().version + 1
    );
    assert_eq!(
        status["last_change"],
        "Changed what is assigned to Groceries to 5.00"
    );
}

/// R19: its own clock is behind, and a clock is never trusted over what was saved.
#[test]
fn a_change_is_never_older_than_what_is_there() {
    let mut two = Two::new();
    two.here().clock().set("1970-01-02".parse().unwrap(), 9, 0);
    two.away();
    let bought =
        json!({"amount": 12, "title": "Bakery", "category": "Groceries", "account": "Cash"});
    let made = two.makes("add_transaction", bought);
    let row = two.last_row();
    assert_eq!(row.made_on.to_string(), "2026-12-15");
    let found = json!({"text": "Bakery", "limit": 1});
    let found = two.makes("find_transactions", found);
    assert_eq!(found["transactions"][0]["date"], "2026-12-15");
    let again = two.makes("get_change", json!({"change": made["change"]}));
    assert_eq!(again["change"]["date"], "2026-12-15");
}

/// R34, R35.
#[test]
fn an_assistant_has_its_limits_and_its_dry_runs_as_before() {
    let limit = Limit {
        amount: Some(Money::units(100)),
        lines: None,
        changes_an_hour: Some(2),
    };
    let mut two = Two::with(Limits {
        assistant: limit,
        scripts: limit,
    });
    let machine = two.here().machine();
    let assistant = machine.add_connection("A", "mcp", "a", NOW).unwrap();
    drop(machine);
    let caller = Caller {
        door: Door::Mcp,
        who: Who::Assistant(assistant),
    };
    let add =
        |add: i64, dry_run: bool| json!({"category": "Groceries", "add": add, "dry_run": dry_run});
    // One of the two an hour was made on the other file.
    let asks = asked(two.here(), "assign", add(1, false), caller);
    two.queued(&asks);
    two.away();
    let does = |two: &Two, input| two.here().call("assign", input, caller);
    assert_eq!(
        does(&two, add(101, false)).unwrap_err().code,
        Code::OverLimit
    );
    let dry = does(&two, add(1, true)).unwrap();
    assert_eq!((&dry["dry_run"], dry.get("queued")), (&json!(true), None));
    assert_eq!(two.waits().queued, 1);
    does(&two, add(1, false)).unwrap();
    for _ in 0..2 {
        assert_eq!(does(&two, add(1, false)).unwrap_err().code, Code::OverLimit);
        // Not one more after a start either.
        two.start_again();
        two.away();
    }
    assert_eq!(two.waits().queued, 2);
    two.here().clock().set("2026-12-15".parse().unwrap(), 11, 0);
    does(&two, add(1, false)).unwrap();
    // The one of the owner has none, and another machine has a main server of its own to ask.
    two.makes("assign", add(101, false));
    let device = Caller {
        door: Door::App,
        who: Who::Device(assistant),
    };
    let refused = two
        .here()
        .call("assign", add(1, false), device)
        .unwrap_err();
    assert_eq!(
        refused.message,
        "This computer is not the main server, so nothing was changed."
    );
}

/// "The disk is full" in the hard places: the change is in the queue, so it is safe, and only the file
/// that is thrown away does not have it. Nothing that is wrong with that file is wrong with the change, also
/// when nobody can look up there what became of it (R12).
#[test]
fn a_change_that_is_queued_and_cannot_be_made_here_is_not_lost() {
    let no_keys = "ALTER TABLE applications RENAME COLUMN idempotency_key TO gone";
    for fails in [NO_ROOM, no_keys] {
        let mut two = Two::new();
        two.away();
        two.makes("assign", json!({"category": "Fuel", "add": 1}));
        two.offline_file().execute_batch(fails).unwrap();
        let version = two.here().budget().version;
        let input = json!({"category": "Groceries", "amount": 5, "idempotency_key": "one"});
        let answer = two.makes("assign", input.clone());
        assert_eq!(
            (&answer["queued"], &answer["change"]),
            (&json!(true), &Value::Null)
        );
        assert_eq!(
            answer["did"],
            "Changed what is assigned to Groceries to 5.00"
        );
        assert_eq!(two.here().budget().version, version);
        assert!(two.here().is_behind());
        assert_eq!(
            two.makes("assign", input.clone()),
            answer,
            "it is not made twice"
        );
        let told = two.here().is_queued(two.last_row().id, true);
        assert_eq!(told.unwrap().value, answer);
        // What comes next has to see it (R47), so nothing is done with it before the file is made again.
        let next = json!({"category": "Groceries", "add": 1});
        assert!(
            two.here()
                .write_here(&two.asks("assign", next.clone()))
                .unwrap()
                .is_none()
        );
        assert_eq!(two.refuses("assign", next).code, Code::Busy);
        assert_eq!(two.waits().queued, 2);

        two.back();
        two.away();
        assert!(!two.here().is_behind());
        assert_eq!(two.assigned_here("Groceries"), 5_000);
        assert!(two.makes("assign", input)["change"].is_i64());
        two.sends_all();
        two.back();
        two.are_the_same();
    }
}

/// R12, R13: what waits is safe, and what was sent is saved there. A budget that cannot be read any more says
/// nothing else of the two, whichever file is served.
#[test]
fn a_budget_that_cannot_be_read_makes_no_error_of_a_change() {
    let assign = |add: i64| json!({"category": "Groceries", "add": add, "idempotency_key": format!("{add}")});
    let no_keys = "ALTER TABLE applications RENAME COLUMN idempotency_key TO gone";
    let is_told = |two: &Two, id: Id| match two.here().answer(id, false, true).unwrap() {
        Some(answer) => answer.value,
        None => two.here().is_queued(id, false).unwrap().value,
    };
    for is_away in [false, true] {
        let mut two = Two::new();
        let first = two.write(&two.asks("assign", assign(1))).unwrap();
        let waits = two.queued(&two.asks("assign", assign(2)));
        let mut all = vec![(1, waits - 1), (2, waits)];
        if is_away {
            // The last one is saved after the file here was made.
            two.away();
            two.sends_all();
            two.makes("assign", assign(3));
            two.sends_all();
            all.push((3, two.row(waits).id + 1));
            two.makes("assign", assign(4));
        }
        let waiting = two.here().waiting().unwrap();
        let budget = Connection::open(&two.path).unwrap();
        budget.execute_batch(no_keys).unwrap();
        for (add, id) in all {
            assert_eq!(two.row(id).version.is_some(), is_away || add == 1);
            let told = is_told(&two, id);
            let did = format!("Assigned {add}.00 to Groceries");
            assert_eq!(told["did"], did, "{told}");
            if is_away && add == 1 {
                // It was in the budget that the file here was made of.
                assert_eq!(told, first);
            } else {
                assert_eq!(told["queued"], true, "{told}");
                assert_eq!(told["change"].is_i64(), is_away, "{told}");
            }
            // Whoever asks again is told the same.
            if is_away {
                assert_eq!(two.makes("assign", assign(add)), told);
            } else {
                let found = two.here().find(&two.asks("assign", assign(add))).unwrap();
                assert!(matches!(found, Some(Found::Queued(same)) if same == id));
            }
        }
        assert_eq!(
            two.here().waiting().unwrap(),
            waiting,
            "no other one was made"
        );
    }
}

/// A change that is not in the queue is made nowhere.
#[test]
fn a_change_that_cannot_be_queued_is_refused() {
    let mut two = Two::new();
    two.away();
    let version = two.here().budget().version;
    let queue = Connection::open(two.path.with_file_name("queue.db")).unwrap();
    let no_room = "CREATE TRIGGER no_room BEFORE INSERT ON queue
                   BEGIN SELECT RAISE(ABORT, 'the disk is full'); END";
    queue.execute_batch(no_room).unwrap();
    two.refuses("assign", json!({"category": "Groceries", "amount": 5}));
    assert_eq!(two.here().budget().version, version);
    assert!(!two.here().is_behind());
    queue.execute_batch("DROP TRIGGER no_room").unwrap();
    two.makes("assign", json!({"category": "Groceries", "amount": 5}));
}

/// R27, R2: one before it did the same, and that one can still be refused. So it goes on waiting.
#[test]
fn a_change_that_has_nothing_left_to_do_is_decided_when_it_is_sent() {
    let mut two = Two::new();
    let gone = json!({"transaction": two.transaction("Parking")});
    let both = [0, 1].map(|_| two.queued(&two.asks("delete_transaction", gone.clone())));
    two.away();
    assert_eq!(two.here().waiting().unwrap(), both);
    let answer = two.here().is_queued(both[1], true).unwrap().value;
    assert_eq!(
        (&answer["queued"], &answer["change"]),
        (&json!(true), &Value::Null)
    );
    two.sends_all();
    let states = both.map(|id| (two.row(id).state, two.row(id).version.is_some()));
    assert_eq!(states, [(RowState::Saved, true), (RowState::Saved, false)]);
    two.back();
    two.are_the_same();
}

/// The numbers are given once, whatever file they are for (R20), and the file is made of the log that the
/// copy has by then.
#[test]
fn each_file_goes_on_where_the_one_before_ended() {
    let mut two = Two::new();
    let bought =
        |title: &str| json!({"amount": 1, "title": title, "category": "Fuel", "account": "Cash"});
    let mut last = [0; 3];
    for round in 0..3 {
        two.away();
        for at in 0..2 {
            let made = two.makes("add_transaction", bought(&format!("Shop {round} {at}")));
            let numbers = ["record", "change", "version"].map(|field| number(&made[field]));
            for (last, number) in last.iter_mut().zip(numbers) {
                assert!(*last < number);
                *last = number;
            }
        }
        two.there("assign", json!({"category": "Groceries", "add": 1}));
        two.sends_all();
        two.back();
    }
    two.are_the_same();
    let all = log(&two.there, 0);
    assert_eq!(
        all.iter()
            .filter(|one| one.change.did.contains("Shop"))
            .count(),
        6
    );
}

/// R12, R20: the first change of a month on a full disk. Neither the interest nor the change can be made here, and the
/// change is queued. Each has numbers of its own from then on.
#[test]
fn a_change_after_interest_that_could_not_be_saved_is_queued() {
    let mut two = Two::new();
    two.away();
    let file = two.offline_file();
    file.execute_batch(NO_ROOM).unwrap();
    two.here().clock().set("2027-01-02".parse().unwrap(), 9, 0);
    let bought =
        json!({"amount": 12, "title": "Bakery", "category": "Groceries", "account": "Cash"});
    let queued = two.makes("add_transaction", bought);
    assert_eq!(
        (&queued["queued"], &queued["change"]),
        (&json!(true), &Value::Null)
    );
    file.execute_batch("DROP TRIGGER no_room").unwrap();
    // The interest comes to this file before it is made again.
    let [changes, loan] = two.shown();
    assert_eq!(changes[0]["automatic"], true, "{changes}");
    assert_eq!(loan[0]["date"], "2027-01-01", "{loan}");
    two.back();
    two.away();
    // The change was made after the interest, as it will be on the main server, though its number is lower.
    let [again, same] = two.shown();
    assert_eq!((&again[1], &same), (&changes[0], &loan));
    assert_eq!(again[0]["queued"], true, "{again}");
}

/// R20: a number that was given once is used up, whatever becomes of what it was for. The interest of a new month
/// is added by itself, so nobody hears of it when it cannot be saved.
#[test]
fn interest_that_could_not_be_saved_is_in_nobodys_way() {
    let mut two = Two::new();
    let day = "2027-01-02".parse().unwrap();
    two.away();
    two.makes("assign", json!({"category": "Groceries", "amount": 5}));
    let file = two.offline_file();
    file.execute_batch(NO_ROOM).unwrap();
    two.here().clock().set(day, 9, 0);
    // Each request tries it again.
    let [changes, _] = two.shown();
    assert_eq!(changes[0]["automatic"], false, "{changes}");
    file.execute_batch("DROP TRIGGER no_room").unwrap();
    two.makes("assign", json!({"category": "Groceries", "add": 1}));
    let [changes, loan] = two.shown();
    assert_eq!(changes[1]["automatic"], true, "{changes}");
    assert_eq!(loan[0]["date"], "2027-01-01", "{loan}");

    // What was shown once has the same numbers in the next file.
    two.back();
    two.away();
    assert_eq!(two.shown(), [changes, loan]);
    two.makes("assign", json!({"category": "Groceries", "add": 1}));
    two.there.clock().set(day, 9, 0);
    two.there.new_day().unwrap();
    two.sends_all();
    two.back();
    two.are_the_same();
}

/// R20, R32: the budget is a month further than the clock here. The interest of that month comes before a change, and
/// goes again with one that is only tried or refused. Its numbers do not come back.
#[test]
fn interest_that_was_only_tried_is_in_nobodys_way() {
    let mut two = Two::new();
    // The interest of a loan that is back comes on the next day, so the main server has not added it yet.
    let flexible = json!({"loan": "Car loan", "kind": "flexible"});
    let flexible = two.there("set_loan", flexible);
    two.there.clock().set("2027-01-01".parse().unwrap(), 9, 0);
    two.there("undo", json!({"change": flexible["change"]}));
    two.bring();
    two.away();
    let before = two.shown();
    let add = json!({"category": "Groceries", "add": 1});
    let tried = json!({"category": "Groceries", "add": 1, "dry_run": true});
    two.makes("assign", tried);
    two.refuses("assign", json!({"category": "Nowhere", "add": 1}));
    assert_eq!(two.shown(), before);
    two.makes("assign", add.clone());
    let [changes, loan] = two.shown();
    assert_eq!(changes[1]["automatic"], true, "{changes}");
    assert_eq!(loan[0]["date"], "2027-01-01", "{loan}");

    two.back();
    two.away();
    assert_eq!(two.shown(), [changes, loan]);
    two.makes("assign", add);
    two.sends_all();
    two.back();
    two.are_the_same();
}

/// History has its changes in the order of their numbers. So interest that is added after others has a new one, also
/// when it was in a file before this one.
#[test]
fn interest_that_comes_again_is_the_last_in_history() {
    let mut two = Two::new();
    let clock = |two: &Two, day: &str| two.here().clock().set(day.parse().unwrap(), 10, 0);
    clock(&two, "2027-01-02");
    two.away();
    assert_eq!(two.shown()[0][0]["automatic"], true);
    // The clock was wrong, and is put right.
    two.back();
    clock(&two, "2026-12-15");
    two.away();
    two.makes("assign", json!({"category": "Groceries", "add": 1}));
    assert_eq!(two.shown()[0][0]["automatic"], false);
    clock(&two, "2027-01-02");
    let shown = two.shown();
    assert_eq!(shown[0][0]["automatic"], true, "{}", shown[0]);
    two.back();
    two.away();
    assert_eq!(two.shown(), shown);
}

/// R20: two months began while the main server was away, and two loans have interest. When the file is made again both
/// months are due at once, and History has them on their own days and in the order they came.
#[test]
fn interest_of_several_months_comes_again_in_its_order() {
    let mut two = Two::new();
    two.away();
    let bike = json!({
        "action": "add", "what": "account", "name": "Bike", "balance": 1000,
        "loan": {"kind": "interest", "rate": 6}
    });
    two.makes("manage_setup", bike);
    for day in ["2027-01-02", "2027-02-02"] {
        two.here().clock().set(day.parse().unwrap(), 9, 0);
        two.shown();
    }
    let shown = two.shown();
    let newest: Vec<_> = (shown[0].as_array().unwrap().iter().take(4))
        .map(|one| (one["date"].clone(), one["automatic"].clone()))
        .collect();
    let on = |day: &str| (json!(day), json!(true));
    let [january, february] = [on("2027-01-01"), on("2027-02-01")];
    assert_eq!(
        newest,
        [february.clone(), february, january.clone(), january]
    );
    two.back();
    two.away();
    assert_eq!(two.shown(), shown);
}

/// R20, R25: while the file is made, the interest of a month has its numbers before it is known that the change does
/// not fit any more. Nothing else gets them, so there can be a file.
#[test]
fn a_change_that_is_set_aside_leaves_no_number_to_another() {
    let mut two = Two::new();
    let parking = two.transaction("Parking");
    let amount = |amount: i64| json!({"transaction": parking, "amount": amount});
    two.here().clock().set("2027-01-02".parse().unwrap(), 9, 0);
    let later = two.queued(&two.asks("edit_transaction", amount(7)));
    // The clock was wrong, and is put right.
    two.here().clock().set("2026-12-15".parse().unwrap(), 10, 0);
    let add = json!({"category": "Groceries", "add": 1});
    two.queued(&two.asks("assign", add.clone()));
    two.there("edit_transaction", amount(8));
    two.bring();
    two.away();
    assert_eq!(two.row(later).state, RowState::Conflict);
    two.makes("assign", add.clone());
    let shown = two.shown();
    two.back();
    two.away();
    assert_eq!(two.shown(), shown);
    two.makes("assign", add);
    two.sends_all();
    two.back();
    two.are_the_same();
}

/// R20, R31: a change is refused while somebody waits for it, who asked again with its key. Nothing is left of it in
/// the queue, so the key is free. A number that somebody has from then never stands for what has the key now.
#[test]
fn a_key_that_was_refused_is_free_again() {
    let bought = |title: &str| {
        json!({
            "amount": 12, "title": title, "category": "Groceries", "account": "Cash",
            "idempotency_key": "one",
        })
    };
    for made_again_on in ["the same file", "another file", "kanz.db"] {
        let mut two = Two::new();
        two.away();
        let first = two.makes("add_transaction", bought("Bakery"));
        let id = two.last_row().id;
        let refused = Problem::refused("Not today.");
        two.here().was_refused(id, &refused, true).unwrap();
        assert_eq!(two.waits().queued, 0);
        match made_again_on {
            "the same file" => {}
            "another file" => {
                two.back();
                two.away();
            }
            _ => two.back(),
        }
        let again = if two.here().is_offline() {
            let again = two.makes("add_transaction", bought("Market"));
            assert_eq!(again["queued"], true, "{made_again_on}");
            two.sends_all();
            two.back();
            again
        } else {
            two.done("add_transaction", bought("Market"))
        };
        let gone = json!({"transaction": first["record"]});
        assert_eq!(two.refuses_one(gone), Code::NotFound, "{made_again_on}");
        let times = |answer: &Value| two.times(answer["did"].as_str().unwrap());
        assert_eq!((times(&first), times(&again)), (0, 1), "{made_again_on}");
        two.are_the_same();
    }
}

/// R12: the first read of a damaged `offline.db` fails as it opens the file. Whoever looks after that finds the
/// damage, so the file is made again and nobody is told to look after the disk.
#[test]
fn a_file_that_cannot_be_opened_is_looked_at() {
    let mut two = Two::new();
    two.away();
    two.makes("assign", json!({"category": "Groceries", "amount": 77}));
    assert!(!two.here().has_to_be_made_again().unwrap());
    let offline = two.path.with_file_name("offline.db");
    let length = std::fs::metadata(&offline).unwrap().len();
    for name in ["offline.db", "offline.db-wal"] {
        let bytes = vec![0x55; usize::try_from(length).unwrap()];
        std::fs::write(two.path.with_file_name(name), bytes).unwrap();
    }
    assert_eq!(
        two.refuses("find_transactions", json!({})).code,
        Code::Internal
    );
    assert!(two.here().has_to_be_made_again().unwrap());
}

/// R2: SQLite finds nothing wrong with a page where one letter went bad, and Kanz cannot start with it.
/// So the budget is lost, whoever looks: a start, one that leaves the `offline.db`, and whoever asks while it is
/// served. The last whole budget is kept each time.
#[test]
fn a_budget_that_only_kanz_cannot_read_is_lost() {
    for (what, spoils) in [
        (
            "a word of History",
            "UPDATE changes SET search = CAST(x'ff41' AS TEXT) WHERE id = 20",
        ),
        (
            "a title",
            "UPDATE transactions SET title = CAST(x'ff41' AS TEXT) WHERE id = (SELECT min(id) FROM transactions)",
        ),
        (
            "a month",
            "UPDATE category_months SET month = '2026-1x' WHERE (category_id, month) = (SELECT category_id, month FROM category_months LIMIT 1)",
        ),
    ] {
        for is_started_again in [true, false] {
            let about = format!("{what}, started again: {is_started_again}");
            let mut two = Two::new();
            two.away();
            two.makes("assign", json!({"category": "Groceries", "amount": 77}));
            let spoiled = Connection::open(&two.path)
                .unwrap()
                .execute(spoils, [])
                .unwrap();
            assert_eq!(spoiled, 1, "{about}");
            if is_started_again {
                two.start_again();
                assert!(!two.here().has_a_budget(), "{about}");
            } else {
                assert!(two.here().confirmed().has_lost_its_file(), "{about}");
                let kept = two.here().lost().unwrap().unwrap().kept.unwrap();
                assert_eq!(kept.file_name().unwrap(), "offline.db", "{about}");
                two.back();
            }
            let lost = two.here().lost().unwrap().unwrap();
            assert_eq!((lost.is_gone, lost.queued), (false, 1), "{about}");
            let kept = lost.kept.expect(&about);
            assert_ne!(kept.file_name().unwrap(), "offline.db", "{about}");
            assert!(!kept.with_file_name("offline.db").exists(), "{about}");
            assert!(can_be_read(&kept).unwrap(), "{about}");
        }
    }
}

/// R4, R22: `kanz.db` is written over while the `offline.db` made of it is served. Whoever saw the budget before can
/// still name its version, and what was set aside is no reason to make the file again.
#[test]
fn the_version_of_a_budget_that_is_lost_is_still_known() {
    let mut two = Two::new();
    two.away();
    let sets = json!({"category": "Groceries", "amount": 5, "idempotency_key": "set"});
    two.makes("assign", sets);
    let set = two.last_row().id;
    two.makes("assign", json!({"category": "Fuel", "add": 2}));
    two.there("assign", json!({"category": "Groceries", "amount": 900}));
    two.bring();
    two.start_again();
    two.away();
    assert_eq!(two.row(set).state, RowState::Conflict);
    let version = two.here().confirmed().budget().version;

    std::fs::write(&two.path, vec![0x55; 9_000]).unwrap();
    // Whoever asks is told at once, and does not have to wait until somebody looks.
    let lost = two.here().lost().unwrap().unwrap();
    assert_eq!((lost.is_gone, lost.queued), (false, 1));
    assert!(!two.here().confirmed().has_a_budget());
    assert!(!two.here().has_to_be_made_again().unwrap());
    let adds = |based_on: u64| json!({"category": "Groceries", "add": 1, "based_on": based_on});
    two.makes("assign", adds(version));
    assert_eq!(two.assigned_here("Groceries"), 901_000);
    assert_eq!((two.waits().queued, two.waits().conflicts), (2, 1));
    let refused = two.refuses("assign", adds(version + 1));
    assert_eq!(refused.code, Code::InvalidInput);
    assert!(
        refused.message.contains(&format!("version {version}.")),
        "{refused}"
    );
    assert!(!two.here().has_to_be_made_again().unwrap());
}

/// R13, R31: the file still has the change that was refused, under the key that another one has by now. A retry
/// of that one hears nothing of the first.
#[test]
fn a_retry_is_never_answered_with_the_refused_change_before_it() {
    let bought = |title: &str| {
        json!({
            "amount": 12, "title": title, "category": "Groceries", "account": "Cash",
            "idempotency_key": "one",
        })
    };
    // Another change, and the same one once more.
    for title in ["Market", "Bakery"] {
        let mut two = Two::new();
        two.away();
        two.makes("add_transaction", bought("Bakery"));
        let id = two.last_row().id;
        let refused = Problem::refused("Not today.");
        two.here().was_refused(id, &refused, true).unwrap();

        let again = two.makes("add_transaction", bought(title));
        assert!(again["did"].as_str().unwrap().contains(title), "{again}");
        assert_eq!(again["change"], Value::Null, "{again}");
        assert_eq!(two.makes("add_transaction", bought(title)), again);
        let told = two.here().is_queued(two.last_row().id, true);
        assert_eq!(told.unwrap().value, again);

        // The next file has it, with a number.
        two.back();
        two.away();
        let there = two.makes("add_transaction", bought(title));
        assert_eq!(there["did"], again["did"]);
        assert!(there["change"].is_i64(), "{there}");
        two.sends_all();
        two.back();
        two.are_the_same();
    }
}
