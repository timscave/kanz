//! Changes that are made on a copy while its main server is away, and sent to it later: with the
//! real numbers in the place of the temporary ones (R21), and on the day they were made (R19, R32).
//! Meanwhile the copy has them in its `offline.db`, which is made again at any moment (R2, R20).
//!
//! In a second walk the budget is changed on the main server too, and a person settles what comes of it (R23
//! to R31).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kanz_commands::conflicts::{Chosen, Keep, SettleConflictInput};
use kanz_commands::queue::{Main, Next, ThatDay};
use kanz_commands::{ALL, Operation, Published, SqlLedger, Who};
use kanz_core::Id;
use kanz_ops::{Code, Context};
use kanz_store::{Logged, REAL_NUMBERS_END, RowState, Waiting, open_reader, whole_after};
use proptest::prelude::*;
use serde_json::{Value, json};

use crate::common::{made_by, pair, with_real};
use crate::diagram::walk_until;
use crate::everything::busy;
use crate::inputs::{Inputs, Rolls};
use crate::world::{DEVICE, World, rolls, same};

#[derive(Clone, Debug)]
enum Step {
    /// Any write, by its name, so that a walk that failed can be written down as it was printed.
    Write(&'static str, Rolls),
    Undo(Rolls),
    /// Somebody changes something on the main server.
    There(&'static str, Rolls),
    Wait(u8),
    /// The program of the copy ends without a word, and is started again.
    StartsAgain,
    /// The main server is there for so many changes, and then it is away again.
    Send(u8),
    /// A person looks at what was set aside. There is a bit for each choice.
    Settle(u32),
}

/// The name of any write.
fn write() -> impl Strategy<Value = &'static str> {
    let writes = ALL.iter().filter(|one| one.writes());
    prop::sample::select(writes.map(|one| one.name()).collect::<Vec<_>>())
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        24 => (write(), rolls()).prop_map(|(name, rolls)| Step::Write(name, rolls)),
        6 => rolls().prop_map(Step::Undo),
        6 => (1..40_u8).prop_map(Step::Wait),
        2 => Just(Step::StartsAgain),
        1 => (1..6_u8).prop_map(Step::Send),
    ]
}

/// The same with somebody at the main server.
fn step_of_two() -> impl Strategy<Value = Step> {
    prop_oneof![
        16 => (write(), rolls()).prop_map(|(name, rolls)| Step::Write(name, rolls)),
        3 => rolls().prop_map(Step::Undo),
        8 => (write(), rolls()).prop_map(|(name, rolls)| Step::There(name, rolls)),
        1 => (1..10_u8).prop_map(Step::Wait),
        1 => Just(Step::StartsAgain),
        2 => (1..6_u8).prop_map(Step::Send),
        2 => any::<u32>().prop_map(Step::Settle),
    ]
}

/// The two machines, and what is known of both.
struct Two {
    copy: World,
    main: World,
    /// How many days the clock of the main server is before the one of the copy: some when it gets the
    /// changes later, none or less when time zones are apart.
    ahead: i32,
    /// Whether nobody changes anything on the main server.
    is_alone: bool,
    /// How often something was made again.
    times: usize,
}

/// No whole number is a temporary one, wherever it stands.
fn all_real(input: &Value) -> bool {
    match input {
        Value::Number(number) => number.as_i64().is_none_or(|one| one <= REAL_NUMBERS_END),
        Value::Array(all) => all.iter().all(all_real),
        Value::Object(fields) => fields.values().all(all_real),
        _ => true,
    }
}

fn interest_is_due(world: &World) -> bool {
    let budget = world.commands.budget();
    let store = world.commands.store();
    let ledger = SqlLedger(store.connection());
    let context = Context {
        budget: &budget,
        ledger: &ledger,
        today: world.today(),
        made_before: false,
        next_id: store.next_id(),
    };
    let mut loans = budget.loans();
    loans.any(|loan| kanz_ops::writes::interest(loan, &context).is_some())
}

/// The interest that the budget added itself, by the account and the day. It has the numbers of the
/// transaction and of the change. The account has a temporary number while its loan is only on a copy, so
/// `of_the_same` compares two of these.
fn interest(world: &World) -> BTreeMap<(Id, String), [Id; 2]> {
    let store = world.commands.store();
    let sql = "SELECT t.account_id, t.date, t.id, c.id FROM transactions t
               JOIN applications a ON a.record_id = t.id AND a.kind = 'do'
               JOIN changes c ON c.id = a.change_id WHERE c.automatic";
    let mut found = store.connection().prepare(sql).unwrap();
    let rows = found.query_map([], |row| {
        let place = (row.get(0)?, row.get(1)?);
        Ok((place, [row.get(2)?, row.get(3)?]))
    });
    rows.unwrap().map(Result::unwrap).collect()
}

/// Notes the numbers of the interest `there` for the interest `here`: the same loan on the same day. `real`
/// has the real number of a loan that has a temporary one here. All that is here has to be there, and
/// nothing else is there.
fn of_the_same(
    here: &BTreeMap<(Id, String), [Id; 2]>,
    there: &BTreeMap<(Id, String), [Id; 2]>,
    real: &mut BTreeMap<Id, Id>,
) {
    let mut left = there.clone();
    for ((account, day), numbers) in here {
        let account = real.get(account).copied().unwrap_or(*account);
        let place = (account, day.clone());
        let Some(theirs) = left.remove(&place) else {
            panic!("the interest of {place:?} is missing: {there:?}");
        };
        real.extend(numbers.iter().copied().zip(theirs));
    }
    assert!(left.is_empty(), "interest that was not here: {left:?}");
}

/// What a person sees: every figure, and History with the numbers of its changes.
fn seen(world: &World) -> Value {
    let history = world.done("list_changes", json!({"limit": 500}));
    json!({"figures": world.figures(), "history": history["changes"]})
}

impl Two {
    /// Whether a change can be one that does not fit any more: somebody else was there, or the interest is
    /// another one (R33).
    fn may_be_set_aside(&self) -> bool {
        self.ahead > 0 || !self.is_alone
    }

    /// The numbers of the copy that have a real one by now.
    fn real(&self) -> BTreeMap<Id, Id> {
        let mut real = BTreeMap::new();
        let machine = self.copy.commands.machine();
        for temporary in given(&self.copy) {
            if let Some(found) = machine.real(temporary).unwrap() {
                pair(&mut real, temporary, found.number);
            }
        }
        real
    }

    /// Makes `offline.db` again. A person sees no difference: each change has the numbers it had, or the
    /// real ones once it was sent.
    fn starts_again(mut self) -> Self {
        let (before, was) = (seen(&self.copy), interest(&self.copy));
        let waiting = self.copy.commands.waiting().unwrap();
        self.copy = self.copy.starts_again();
        if self.may_be_set_aside() {
            return self;
        }
        assert_eq!(self.copy.commands.waiting().unwrap(), waiting);
        let mut real = self.real();
        // The interest has the numbers of the main server once that one has added it.
        of_the_same(&was, &interest(&self.copy), &mut real);
        let mut before = before;
        with_real(&mut before, &real);
        let mut now = seen(&self.copy);
        for seen in [&mut before, &mut now] {
            is_not_queued_any_more(seen);
        }
        same(&before, &now, "what is made again");
        self.times += 1;
        self
    }

    fn conflicts(&self) -> usize {
        let waiting: Waiting = self.copy.commands.machine().how_many_wait().unwrap();
        waiting.conflicts as usize
    }

    /// Chooses for each conflict, until there is none. The bits of `mine` say where mine is kept, when that is
    /// among the choices. What is kept is sent with the rest.
    fn settle(mut self, mut mine: u32, done: &RefCell<BTreeSet<&'static str>>) -> Self {
        if self.conflicts() == 0 {
            return self;
        }
        loop {
            let list = self.copy.commands.list_conflicts().unwrap();
            assert_eq!(list.conflicts.len(), self.conflicts());
            let Some(one) = list.conflicts.first() else {
                // The budget that is shown is made again with what was kept.
                self.copy = self.copy.starts_again();
                return self;
            };
            let keep = match mine & 1 == 1 && one.choices.contains(&Keep::Mine) {
                true => Keep::Mine,
                false => Keep::Theirs,
            };
            mine >>= 1;
            let input = SettleConflictInput {
                conflict: one.conflict,
                keep,
                based_on: Some(list.version),
            };
            let commands = &self.copy.commands;
            let chosen = commands.settle(commands.history(), &input, Who::Owner);
            let is_kept = matches!(chosen.unwrap(), Chosen::Kept(_));
            assert_eq!(is_kept, keep == Keep::Mine);
            let mut done = done.borrow_mut();
            done.insert(match keep {
                Keep::Mine => "mine",
                Keep::Theirs if one.choices.contains(&Keep::Mine) => "theirs, by choice",
                Keep::Theirs => "theirs, since mine cannot be kept",
            });
            if !one.with.is_empty() {
                done.insert("with a later one");
            }
        }
    }

    /// Everything was decided: it is on the main server once, or it is not there.
    fn is_decided(&self) {
        // R14: that a change is over is written a moment later, as soon as nothing more comes.
        self.copy.commands.machine().catch_up().unwrap();
        let queue = open_reader(&self.copy.commands.path().with_file_name("queue.db")).unwrap();
        let mut rows = queue
            .prepare("SELECT key, state, version FROM queue")
            .unwrap();
        let rows = rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)));
        let main = open_reader(self.main.commands.path()).unwrap();
        for row in rows.unwrap() {
            let (key, state, version): (String, String, Option<i64>) = row.unwrap();
            let says = "SELECT count(*) FROM applications WHERE idempotency_key = ?1";
            let times: i64 = main.query_row(says, [&key], |row| row.get(0)).unwrap();
            let expected = match (&*state, version) {
                ("saved", Some(_)) => 1,
                ("saved" | "dropped", None) => 0,
                other => panic!("{key}: {other:?}"),
            };
            assert_eq!(times, expected, "{key} is {state}");
        }
    }

    /// Sends what waits, in its order, or the first ones of it. The copy goes on with its `offline.db`.
    fn send(mut self, many: usize) -> Self {
        let confirmed = self.copy.commands.to_confirmed();
        let waiting = confirmed.waiting().unwrap();
        for id in waiting.into_iter().take(many) {
            let row = confirmed.machine().queued(id).unwrap().unwrap();
            let day = row.made_on.plus_days(self.ahead).unwrap();
            if day > self.main.today() {
                self.main.go_to(day);
            }
            self.bring();
            let main = Main {
                joined: confirmed.holds().unwrap().joined.unwrap(),
                day: ThatDay {
                    at: self.main.commands.clock().now().at,
                    today: self.main.today(),
                },
            };
            let next = match confirmed.next(id, None, Some(&main)).unwrap() {
                Next::Send(next) => next,
                Next::Another => panic!("it follows another one"),
                Next::Over => {
                    let row = confirmed.machine().queued(id).unwrap().unwrap();
                    assert!(
                        self.may_be_set_aside(),
                        "{:?}: {:?}",
                        row.state,
                        row.problem
                    );
                    continue;
                }
            };
            let name = next.operation.name();
            assert!(all_real(&next.body), "{name} {}", next.body);
            assert_eq!(next.body["made_on"], json!(row.made_on));
            match self.main.call_as(DEVICE, name, next.body) {
                Ok(_) => self.bring(),
                Err(refused) => {
                    assert!(self.may_be_set_aside(), "{name}: {refused}");
                    assert_ne!(refused.code, Code::Internal, "{name}: {refused}");
                    confirmed.was_refused(id, &refused, false).unwrap();
                    continue;
                }
            }
            let row = confirmed.machine().queued(id).unwrap().unwrap();
            assert_eq!(row.state, RowState::Saved, "{name}");
            if interest_is_due(&self.main) {
                // A loan that is back, for example. A main server adds it on the next day or at its next
                // start, and an `offline.db` at once.
                self.main = self.main.starts_again();
            }
        }
        self
    }

    /// The log of the main server is written to `kanz.db`.
    fn bring(&self) {
        let confirmed = self.copy.commands.confirmed();
        let joined = confirmed.holds().unwrap().joined.unwrap();
        let file = open_reader(self.main.commands.path()).unwrap();
        loop {
            let part: Vec<Logged> = whole_after(&file, confirmed.budget().version).unwrap();
            if part.is_empty() {
                return;
            }
            confirmed.accept(&joined, &part, Some(0)).unwrap();
        }
    }
}

/// Every temporary number that was given on this machine.
fn given(world: &World) -> Vec<Id> {
    let path = world.commands.path().with_file_name("queue.db");
    let queue = rusqlite::Connection::open(path).unwrap();
    let mut all = queue
        .prepare("SELECT temporary FROM numbers WHERE kind <> 'version'")
        .unwrap();
    let all = all.query_map([], |row| row.get(0)).unwrap();
    all.map(Result::unwrap).collect()
}

/// Leaves out of History what says that a change was not sent yet, and when it was saved here.
fn is_not_queued_any_more(seen: &mut Value) {
    for change in seen["history"].as_array_mut().unwrap() {
        let fields = change.as_object_mut().unwrap();
        for field in ["queued", "made", "date", "day", "time"] {
            fields.remove(field);
        }
    }
}

/// Makes the changes on the copy, while the main server is away.
fn make(mut two: Two, steps: &[Step], done: &RefCell<BTreeSet<&'static str>>) -> Two {
    for step in steps {
        let (name, rolls) = match step {
            Step::Write(name, rolls) => (*name, rolls),
            Step::Undo(rolls) => ("undo", rolls),
            Step::There(name, rolls) => {
                let _ = two.main.call(name, Inputs::new(&two.main, rolls).of(name));
                continue;
            }
            Step::Wait(days) => {
                two.copy.wait(*days);
                continue;
            }
            Step::StartsAgain => {
                two = two.starts_again();
                continue;
            }
            Step::Send(many) => {
                two = two.send(usize::from(*many));
                continue;
            }
            Step::Settle(mine) => {
                two = two.settle(*mine, done);
                continue;
            }
        };
        let input = Inputs::new(&two.copy, rolls).of(name);
        // What needs one that is set aside, and that the budget here still shows, is not sent before that one.
        let kept = || {
            let machine = two.copy.commands.machine();
            machine.waiting().unwrap().len() + machine.aside().unwrap().len()
        };
        let before = kept();
        let answer = two.copy.call(name, input);
        assert_eq!(kept(), before + usize::from(answer.is_ok()), "{name}");
        if let Ok(answer) = answer {
            assert_eq!(answer["queued"], true);
            done.borrow_mut().insert(name);
        }
    }
    two
}

/// What each says it did, one change after the other, with the real numbers in the place of the
/// temporary ones.
fn same_story(copy: &[Arc<Published>], main: &[Arc<Published>]) {
    let story = |all: &[Arc<Published>]| -> Vec<_> {
        all.iter().map(|one| (one.kind, one.did.clone())).collect()
    };
    assert_eq!(story(copy), story(main));
    let mut real = BTreeMap::new();
    for (here, there) in copy.iter().zip(main) {
        pair(&mut real, here.change, there.change);
        let made = (made_by(&here.patch), made_by(&there.patch));
        assert_eq!(made.0.len(), made.1.len(), "{}", here.did);
        for (here, there) in made.0.into_iter().zip(made.1) {
            pair(&mut real, here, there);
        }
        let mut patch = serde_json::to_value(&here.patch).unwrap();
        with_real(&mut patch, &real);
        assert_eq!(patch, serde_json::to_value(&there.patch).unwrap());
    }
}

fn walk(done: &RefCell<BTreeSet<&'static str>>, ahead: i32, is_alone: bool, steps: &[Step]) {
    let main = busy();
    let mut copy = World::copy_of(&main);
    main.told();
    copy.away();
    copy.told();
    let two = Two {
        copy,
        main,
        ahead,
        is_alone,
        times: 0,
    };
    let mut two = make(two, steps, done).starts_again().send(usize::MAX);
    let mut mine = 0b1011_0110;
    while two.conflicts() > 0 {
        two = two.settle(mine, done).send(usize::MAX);
        mine >>= 1;
    }
    assert!(two.copy.commands.waiting().unwrap().is_empty());
    two.is_decided();
    if !two.may_be_set_aside() {
        // The interest since the last change.
        two.main.go_to(two.copy.today());
        two.bring();
        same_story(&two.copy.told(), &two.main.told());
        let (mut here, mut there) = (seen(&two.copy), seen(&two.main));
        let mut real = two.real();
        of_the_same(&interest(&two.copy), &interest(&two.main), &mut real);
        with_real(&mut here, &real);
        for seen in [&mut here, &mut there] {
            is_not_queued_any_more(seen);
        }
        same(&here, &there, "what is sent");
    }
    // R1: whatever was made here, `kanz.db` is the one of the main server.
    two.bring();
    two.copy.back();
    let log = |world: &World| {
        let file = open_reader(world.commands.path()).unwrap();
        json!(whole_after(&file, 0).unwrap())
    };
    assert_eq!(log(&two.copy), log(&two.main));
    two.main.opens_the_same();
}

/// R2, R20, R21, R25, R32, R33. The main server is as far as a time zone can be apart, on the same day, or
/// gets them later.
#[test]
fn changes_made_on_a_copy_are_the_same_on_the_main_server() {
    let done = RefCell::new(BTreeSet::new());
    // The budget is there already.
    let expected = |one: &&Operation| one.writes() && one.name() != "start_budget";
    let missing = || {
        ALL.iter()
            .filter(expected)
            .map(|one| one.name())
            .filter(|name| !done.borrow().contains(name))
            .map(str::to_owned)
            .collect()
    };
    let steps = (
        prop::sample::select(vec![-2, -1, 0, 0, 1, 3, 40]),
        prop::collection::vec(step(), 1..24),
    );
    walk_until(
        60,
        steps,
        |(ahead, steps)| walk(&done, *ahead, true, steps),
        missing,
    );
}

/// Walks of the test above in which months begin after a loan was made on the copy. They are made every time.
/// The first one failed in CI.
#[test]
fn the_interest_of_a_loan_made_on_a_copy_is_the_same_on_the_main_server() {
    // The account Shop: a loan of 10.00 with interest at 6.5%.
    let shop = || {
        let rolls = [82, 0, 0, 8, 0, 0, 103, 0, 0, 103, 19, 45, 85, 56, 0, 0];
        Step::Write("manage_setup", rolls.to_vec())
    };
    let february = || Step::Wait(27);
    let march = || Step::Wait(28);
    let walks = [
        vec![shop(), february()],
        // The loan has its real number when `offline.db` is made again, and its interest is still only there.
        vec![shop(), february(), Step::Send(1), Step::StartsAgain],
        // Two months that began one after the other, and are both due when the file is made again.
        vec![shop(), february(), march()],
    ];
    for steps in walks {
        let done = RefCell::default();
        walk(&done, -2, true, &steps);
        assert!(done.borrow().contains("manage_setup"), "the loan is made");
    }
}

/// R23 to R31: whatever two people do, each change of the copy is on the main server once, or a person left it
/// out, and both have the same budget in the end.
#[test]
fn changes_made_on_both_are_settled() {
    let done = RefCell::new(BTreeSet::new());
    let expected = [
        "mine",
        "theirs, by choice",
        "theirs, since mine cannot be kept",
        "with a later one",
    ];
    let missing = || {
        let done = done.borrow();
        let never = expected.iter().filter(|one| !done.contains(*one));
        never.map(|&one| one.to_owned()).collect()
    };
    let steps = (
        prop::sample::select(vec![0, 0, 0, 3]),
        prop::collection::vec(step_of_two(), 4..30),
    );
    walk_until(
        40,
        steps,
        |(ahead, steps)| walk(&done, *ahead, false, steps),
        missing,
    );
}
