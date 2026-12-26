//! Changes that are made on a copy while its main server is away, and sent to it later: with the
//! real numbers in the place of the temporary ones (R21), and on the day they were made (R19, R32).
//! Meanwhile the copy has them in its `offline.db`, which is made again at any moment (R2, R20).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kanz_commands::queue::{Main, Next, ThatDay};
use kanz_commands::{ALL, Numbered, Operation, Published, SqlLedger, operation};
use kanz_core::{Change, Id};
use kanz_ops::{Code, Context};
use kanz_store::{Logged, REAL_NUMBERS_END, RowState, Waiting, open_reader, whole_after};
use proptest::prelude::*;
use proptest::sample::Index;
use serde_json::{Value, json};

use crate::diagram::walk_until;
use crate::everything::busy;
use crate::inputs::{Inputs, Rolls, rolls};
use crate::world::{DEVICE, World, same};

#[derive(Clone, Debug)]
enum Step {
    Write(Index, Rolls),
    Undo(Rolls),
    Wait(u8),
    /// The program of the copy ends without a word, and is started again.
    StartsAgain,
    /// The main server is there for so many changes, and then it is away again.
    Send(u8),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        24 => (any::<Index>(), rolls()).prop_map(|(at, rolls)| Step::Write(at, rolls)),
        6 => rolls().prop_map(Step::Undo),
        6 => (1..40_u8).prop_map(Step::Wait),
        2 => Just(Step::StartsAgain),
        1 => (1..6_u8).prop_map(Step::Send),
    ]
}

/// The two machines, and what is known of both.
struct Two {
    copy: World,
    main: World,
    /// How many days the clock of the main server is before the one of the copy: some when it gets the
    /// changes later, none or less when time zones are apart.
    ahead: i32,
    /// How often something was made again.
    times: usize,
}

fn made_by(patch: &[Change]) -> Vec<Id> {
    let new = patch.iter().filter(|one| one.makes_a_record());
    new.map(Change::id).collect()
}

/// Notes that what has a temporary number here has a real one there.
fn pair(real: &mut BTreeMap<Id, Id>, here: Id, there: Id) {
    if Numbered::temporary(here).is_none() {
        assert_eq!(here, there, "both had it before");
        return;
    }
    assert!(there <= REAL_NUMBERS_END, "{there} is no real number");
    let before = real.insert(here, there);
    assert!(before.is_none_or(|before| before == there), "{here} is two");
}

/// The same with the real numbers, wherever they stand.
fn with_real(value: &mut Value, real: &BTreeMap<Id, Id>) {
    match value {
        Value::Number(number) => {
            if let Some(real) = number.as_i64().and_then(|one| real.get(&one)) {
                *value = json!(real);
            }
        }
        Value::Array(all) => all.iter_mut().for_each(|one| with_real(one, real)),
        Value::Object(fields) => fields.values_mut().for_each(|one| with_real(one, real)),
        _ => {}
    }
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

/// The interest that the budget added itself, by what no machine calls another way: the account and the
/// day. It has the numbers of the transaction and of the change.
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

/// What a person sees: every figure, and History with the numbers of its changes.
fn seen(world: &World) -> Value {
    let history = world.done("list_changes", json!({"limit": 500}));
    json!({"figures": world.figures(), "history": history["changes"]})
}

impl Two {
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
        if self.ahead > 0 {
            // The interest there can be another one (R33), and then something may not fit any more.
            return self;
        }
        assert_eq!(self.copy.commands.waiting().unwrap(), waiting);
        let mut real = self.real();
        // The interest has the numbers of the main server once that one has added it.
        for (place, now) in interest(&self.copy) {
            for (was, now) in was.get(&place).into_iter().flatten().zip(now) {
                if *was != now {
                    real.insert(*was, now);
                }
            }
        }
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

    fn conflicts(&self) -> u32 {
        let waiting: Waiting = self.copy.commands.machine().how_many_wait().unwrap();
        waiting.conflicts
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
                    // The interest came before it there, so it may not fit any more.
                    let row = confirmed.machine().queued(id).unwrap().unwrap();
                    assert!(self.ahead > 0, "{:?}: {:?}", row.state, row.problem);
                    continue;
                }
            };
            let name = next.operation.name();
            assert!(all_real(&next.body), "{name} {}", next.body);
            assert_eq!(next.body["made_on"], json!(row.made_on));
            match self.main.call_as(DEVICE, name, next.body) {
                Ok(_) => self.bring(),
                Err(refused) => {
                    assert!(self.ahead > 0, "{name}: {refused}");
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
    let writes: Vec<_> = ALL.iter().filter(|one| one.writes()).collect();
    for step in steps {
        let (operation, rolls) = match step {
            Step::Write(at, rolls) => (*at.get(&writes), rolls),
            Step::Undo(rolls) => (operation("undo").unwrap(), rolls),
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
                if two.conflicts() > 0 {
                    // What waits for one that is set aside waits too:
                    // https://github.com/timscave/kanz/issues/122
                    return two;
                }
                continue;
            }
        };
        let name = operation.name();
        let input = Inputs::new(&two.copy, rolls).of(name);
        let waiting = || two.copy.commands.waiting().unwrap().len();
        let before = waiting();
        let answer = two.copy.call(name, input);
        assert_eq!(waiting(), before + usize::from(answer.is_ok()), "{name}");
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

fn walk(done: &RefCell<BTreeSet<&'static str>>, ahead: i32, steps: &[Step]) {
    let main = busy();
    let mut copy = World::copy_of(&main);
    main.told();
    copy.away();
    copy.told();
    let two = Two {
        copy,
        main,
        ahead,
        times: 0,
    };
    let mut two = make(two, steps, done).starts_again().send(usize::MAX);
    assert!(two.copy.commands.waiting().unwrap().is_empty());
    if ahead <= 0 {
        // The interest since the last change.
        two.main.go_to(two.copy.today());
        two.bring();
        same_story(&two.copy.told(), &two.main.told());
        let (mut here, mut there) = (seen(&two.copy), seen(&two.main));
        let mut real = two.real();
        let theirs = interest(&two.main);
        for (place, numbers) in interest(&two.copy) {
            for (here, there) in numbers.into_iter().zip(theirs[&place]) {
                real.insert(here, there);
            }
        }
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
        |(ahead, steps)| walk(&done, *ahead, steps),
        missing,
    );
}
