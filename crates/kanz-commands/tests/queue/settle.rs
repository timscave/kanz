//! The list of conflicts, and what comes of a choice.

use kanz_commands::conflicts::{
    Chosen, Conflict, Keep, Reason, SettleConflictInput, Settled, Theirs,
};
use kanz_commands::{Caller, Who};
use kanz_core::Id;
use kanz_ops::{Code, Problem};
use kanz_store::{Numbers, RowState};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::conflicts::{CHANGED, REFUSED, SAVED, WAITS, put, title};
use crate::{Two, log};

const TODAY: &str = "today at 09:12";

impl Two {
    pub(crate) fn list(&self) -> Vec<Conflict> {
        self.here().list_conflicts().unwrap().conflicts
    }

    /// The only conflict there is. It is the same on both files.
    pub(crate) fn only(&mut self) -> Conflict {
        let first = self.list();
        self.back();
        assert_eq!(self.list(), first, "on the budget of the main server");
        self.away();
        assert_eq!(self.list(), first, "on the one with what waits");
        let [only] = <[Conflict; 1]>::try_from(first).unwrap();
        only
    }

    /// A choice, and what comes of it once all that waits is on the main server.
    pub(crate) fn settles(
        &self,
        conflict: Id,
        keep: Keep,
        based_on: Option<u64>,
    ) -> Result<Settled, Problem> {
        let input = SettleConflictInput {
            conflict,
            keep,
            based_on,
        };
        let here = self.here();
        match here.settle(here.history(), &input, Who::Owner)? {
            Chosen::LeftOut(settled) => Ok(settled),
            Chosen::Kept(kept) => {
                if here.holds()?.joined.is_some() {
                    self.sends_all();
                }
                here.settled(&kept)
            }
        }
    }

    /// The queue, for what another issue does to it.
    pub(crate) fn queue_file(&self) -> Connection {
        Connection::open(self.path.with_file_name("queue.db")).unwrap()
    }

    pub(crate) fn keeps_mine(&self, conflict: Id) -> Settled {
        let version = self.here().list_conflicts().unwrap().version;
        self.settles(conflict, Keep::Mine, Some(version)).unwrap()
    }

    pub(crate) fn keeps_theirs(&self, conflict: Id) -> Settled {
        self.settles(conflict, Keep::Theirs, None).unwrap()
    }

    /// What there is in a category of the budget that is shown, in the words of the list.
    fn left_in(&self, category: &str) -> Option<String> {
        let found = self.makes("get_category", json!({"category": category}));
        let left = found["category"]["available"]["text"].as_str()?;
        Some(format!("Leaves {left} in {category}."))
    }
}

pub(crate) fn did(theirs: &[Theirs]) -> Vec<&str> {
    theirs.iter().map(|one| &*one.did).collect()
}

/// A conflict waits for a person as what the budget itself waits with does, and an assistant reads it there.
#[test]
fn the_overview_counts_what_waits_for_a_choice() {
    let mut two = Two::new();
    let to_do = |two: &Two| {
        let view = two.here().call("get_overview", json!({}), Caller::OWNER);
        let to_do = view.unwrap()["to_do"].take();
        (to_do["count"].as_u64().unwrap(), to_do["conflicts"].clone())
    };
    let (before, none) = to_do(&two);
    assert_eq!(none, 0);
    two.away();
    let taxi = two.transaction("Taxi");
    let fields = |amount: i64| json!({"transaction": taxi, "amount": amount});
    two.adds("edit_transaction", fields(48));
    two.there("edit_transaction", fields(45));
    two.sends_all();
    assert_eq!(to_do(&two), (before + 1, json!(1)));
    let only = two.only();
    assert_eq!(to_do(&two), (before + 1, json!(1)));
    two.keeps_theirs(only.conflict);
    assert_eq!(to_do(&two), (before, json!(0)));
}

/// R23, R24, R29: what was done here, what was done there, and what each choice leaves.
#[test]
fn both_sides_are_in_the_list_in_words() {
    let mut two = Two::new();
    two.away();
    let taxi = two.transaction("Taxi");
    let edit = two.adds(
        "edit_transaction",
        json!({"transaction": taxi, "amount": 48}),
    );
    let gone = two.adds("delete_transaction", json!({"transaction": taxi}));
    let there = two.there(
        "edit_transaction",
        json!({"transaction": taxi, "amount": 45}),
    );
    two.sends_all();
    let version = two.here().list_conflicts().unwrap().version;
    assert_eq!(version, two.there.budget().version);
    let only = two.only();
    let version = two.here().list_conflicts().unwrap().version;
    assert_eq!(
        version,
        two.here().budget().version,
        "the one that is shown"
    );

    assert_eq!((only.conflict, only.why), (edit, Reason::Changed));
    assert_eq!(only.short, "Changed twice");
    assert_eq!(only.message, "The same thing was changed twice.");
    assert_eq!(
        only.next,
        "Keep mine to make your change on top of the budget as it is, or keep theirs to go on without it."
    );
    assert_eq!(only.choices, [Keep::Mine, Keep::Theirs]);
    assert_eq!(only.cannot_keep, None);
    let mine = &only.mine;
    assert_eq!(mine.operation, "edit_transaction");
    let input = json!({"transaction": taxi, "amount": 48});
    assert_eq!(json!(mine.input), input);
    assert_eq!(
        mine.did,
        "Changed −48.00 for Taxi in Outings, it was −50.00"
    );
    assert_eq!((&*mine.when.text, mine.here), (TODAY, true));
    // With the deletion, which is made at once.
    assert_eq!(mine.leaves.as_deref(), Some("Leaves 160.00 in Outings."));
    assert_eq!(
        only.theirs_leaves.as_deref(),
        Some("Leaves 115.00 in Outings.")
    );
    let [theirs] = &only.theirs[..] else {
        panic!("{:?}", only.theirs)
    };
    assert_eq!(theirs.change, there["change"].as_i64());
    assert_eq!(
        theirs.did,
        "Changed −45.00 for Taxi in Outings, it was −50.00"
    );
    assert_eq!((&*theirs.when.text, theirs.here), (TODAY, false));
    let [with] = &only.with[..] else {
        panic!("{:?}", only.with)
    };
    assert_eq!((with.conflict, with.why), (gone, None));
    assert_eq!(with.did, "Deleted −48.00 for Taxi in Outings");
    assert_eq!(with.also_needs, Vec::<Id>::new());
    assert_eq!(with.then, "It is made with mine, and dropped with theirs.");

    // Nothing of that was done.
    assert_eq!((two.is(edit), two.is(gone)), (CHANGED, WAITS));
    // Each choice leaves what was said of it.
    two.keeps_theirs(edit);
    two.away_again();
    assert_eq!(two.left_in("Outings"), only.theirs_leaves);
    let settled = two.keeps_mine(edit);
    assert_eq!(
        settled.did,
        "Changed −48.00 for Taxi in Outings, it was −45.00"
    );
    assert_eq!(settled.changes.len(), 2);
    assert_eq!((settled.queued, settled.conflicts), (false, 0));
    assert_eq!((two.is(edit), two.is(gone)), (SAVED, SAVED));
    two.back();
    assert_eq!(two.left_in("Outings"), mine.leaves);
    two.are_the_same();
    let last = |change: &Id| two.there("undo", json!({"change": change}));
    settled.changes.iter().rev().for_each(|change| {
        last(change);
    });
}

/// R27, R30: a transaction that was edited here and deleted there cannot be kept, until it is there again.
#[test]
fn a_change_that_does_not_fit_can_be_kept_once_it_does() {
    let mut two = Two::new();
    two.away();
    let taxi = two.transaction("Taxi");
    let edit = two.adds("edit_transaction", title(taxi, "Cab"));
    let put = two.adds("set_category", put(&[taxi], "Fuel"));
    let deleted = two.there("delete_transaction", json!({"transaction": taxi}));
    two.sends_all();
    assert_eq!((two.is(edit), two.is(put)), (REFUSED, WAITS));
    let only = two.only();
    assert_eq!(only.why, Reason::Refused);
    assert_eq!(only.short, "Not possible now");
    assert_eq!(only.message, "This transaction is deleted.");
    assert_eq!(
        only.next,
        "Restore it first. Then keep mine, or keep theirs to go on without it."
    );
    assert_eq!(only.choices, [Keep::Theirs]);
    assert_eq!(
        only.cannot_keep.as_deref(),
        Some(
            "It cannot be kept as the budget is now. When that changes, the choice is there again."
        )
    );
    assert_eq!((only.mine.leaves, only.theirs_leaves), (None, None));
    assert_eq!(did(&only.theirs), ["Deleted −50.00 for Taxi in Outings"]);
    assert_eq!(only.with[0].then, "It is dropped with theirs.");
    let refused = two.settles(edit, Keep::Mine, None).unwrap_err();
    assert_eq!(refused.code, Code::Refused);
    assert_eq!(refused.message, only.message);
    assert_eq!(refused.next.as_deref(), Some(&*only.next));
    assert_eq!((two.is(edit), two.is(put)), (REFUSED, WAITS));

    two.there("undo", json!({"change": deleted["change"]}));
    two.away_again();
    let only = two.only();
    assert_eq!(only.short, "Not in the budget");
    assert_eq!(only.message, "This change could not be made before.");
    assert_eq!(
        only.next,
        "Keep mine to try again, or keep theirs to go on without it."
    );
    assert_eq!(only.choices, [Keep::Mine, Keep::Theirs]);
    assert_eq!(
        did(&only.theirs),
        ["Undone: Deleted −50.00 for Taxi in Outings"]
    );
    two.keeps_mine(edit);
    assert_eq!((two.is(edit), two.is(put)), (SAVED, SAVED));
    assert_eq!(two.title_of(taxi), "Cab");
    assert_eq!(two.categories_of(taxi), ["Fuel"]);
    two.back();
    two.are_the_same();
}

/// R29: a change that waits for two is under both, and one with a reason of its own says so before.
#[test]
fn a_change_that_waits_is_under_each_that_it_waits_for() {
    let mut two = Two::new();
    two.away();
    let [parking, taxi, station] =
        ["Parking", "Taxi", "Station service"].map(|one| two.transaction(one));
    let first = two.adds("edit_transaction", title(parking, "Garage"));
    let second = two.adds("edit_transaction", title(taxi, "Cab"));
    let both = two.adds("set_category", put(&[parking, taxi], "Fuel"));
    let own = two.adds("set_category", put(&[taxi, station], "Books"));
    let last = two.adds(
        "edit_transaction",
        json!({"transaction": station, "amount": 9}),
    );
    for (one, name) in [
        (parking, "Car park"),
        (taxi, "Minicab"),
        (station, "Petrol"),
    ] {
        two.there("edit_transaction", title(one, name));
    }
    two.sends_all();
    assert_eq!([both, own, last].map(|id| two.is(id)), [WAITS; 3]);
    let list = two.list();
    let numbers = |list: &[Conflict]| list.iter().map(|one| one.conflict).collect::<Vec<_>>();
    assert_eq!(numbers(&list), [second, first], "the newest first");
    let with = |one: &Conflict| {
        let with = one.with.iter();
        with.map(|one| (one.conflict, one.why, one.also_needs.clone()))
            .collect::<Vec<_>>()
    };
    for (one, other) in [(&list[0], &list[1]), (&list[1], &list[0])] {
        // The one of the station was changed there too. That is known before the choice.
        let changed = Some(Reason::Changed);
        let needs = vec![other.conflict];
        let expected = [
            (both, None, needs.clone()),
            (own, changed, needs.clone()),
            (last, None, needs),
        ];
        assert_eq!(with(one), expected);
        let did = &other.mine.did;
        let then = [
            format!(
                "It also needs “{did}”. It is made once you keep mine in both, and dropped once you keep \
                 theirs in one of them."
            ),
            format!(
                "It has a reason of its own to wait: The same thing was changed twice. It also needs \
                 “{did}”. It comes into this list once you keep mine in both, and is dropped once you keep \
                 theirs in one of them."
            ),
            format!(
                "It also needs “{did}” and 1 more. It is made once you keep mine in all of them, and \
                 dropped once you keep theirs in one of them."
            ),
        ];
        let said: Vec<_> = one.with.iter().map(|one| one.then.clone()).collect();
        assert_eq!(said, then);
    }
    // A choice about one that waits comes too early.
    let early = two.settles(both, Keep::Mine, None).unwrap_err();
    assert_eq!(early.code, Code::Refused);
    let needs = format!(
        "This change needs others that are not in the budget: “{}” and 1 more.",
        list[1].mine.did
    );
    assert_eq!(early.message, needs);
    let next = format!("Keep mine for that one first. It has the number {first}.");
    assert_eq!(early.next, Some(next));

    assert_eq!(two.keeps_mine(second).changes.len(), 1);
    let list = two.list();
    assert_eq!(numbers(&list), [first]);
    let with = |one: &Conflict| {
        let with = one.with.iter();
        with.map(|one| (one.conflict, one.why, one.then.clone()))
            .collect::<Vec<_>>()
    };
    let needs_own = format!(
        "It also needs “{}”. It is made once you keep mine in both, and dropped once you keep theirs in one \
         of them.",
        two.row(own).did.did
    );
    let expected = [
        (both, None, "It is made with mine, and dropped with theirs.".to_owned()),
        (
            own,
            Some(Reason::Changed),
            "It has a reason of its own to wait: The same thing was changed twice. It comes into this list \
             after you keep mine, and is dropped with theirs."
                .to_owned(),
        ),
        (last, None, needs_own),
    ];
    assert_eq!(with(&list[0]), expected);
    let settled = two.keeps_mine(first);
    assert_eq!((settled.changes.len(), settled.conflicts), (2, 1));
    assert_eq!(two.is(both), SAVED);
    assert_eq!((two.is(own), two.is(last)), (CHANGED, WAITS));
    let list = two.list();
    assert_eq!(numbers(&list), [own]);
    // It would put the taxi somewhere else than they did too.
    assert_eq!(
        did(&list[0].theirs),
        [
            "Changed −50.00 for Minicab in Outings",
            "Changed −300.00 for Petrol in Fuel"
        ]
    );
    two.away_again();
    two.back();
    two.are_the_same();
}

/// R26, R30: nobody keeps a change over something that they did not see.
#[test]
fn a_choice_about_an_older_list_is_refused() {
    let mut two = Two::new();
    two.away();
    let taxi = two.transaction("Taxi");
    let edit = two.adds("edit_transaction", title(taxi, "Cab"));
    two.there("edit_transaction", title(taxi, "Minicab"));
    two.away_again();
    let shown = two.here().list_conflicts().unwrap();
    assert!(shown.version > Numbers::TEMPORARY.version);
    let keeps = |two: &Two, version| {
        let refused = two.settles(edit, Keep::Mine, Some(version)).unwrap_err();
        assert_eq!(refused.code, Code::Stale);
        assert_eq!(refused.message, "This conflict has changed.");
        assert_eq!(
            refused.next.as_deref(),
            Some("Look at it again, then choose.")
        );
        refused
            .changes
            .into_iter()
            .map(|one| one.did)
            .collect::<Vec<_>>()
    };
    // What has to do with something else is in nobody's way.
    two.there("assign", json!({"category": "Fuel", "add": 1}));
    two.there(
        "edit_transaction",
        json!({"transaction": taxi, "amount": 45}),
    );
    let later = ["Changed −45.00 for Minicab in Outings, it was −50.00"];
    two.bring();
    assert_eq!(
        keeps(&two, shown.version),
        later,
        "on the budget of the main server"
    );
    let between = two.here().list_conflicts().unwrap().version;
    assert!(between < Numbers::TEMPORARY.version);
    two.back();
    assert_eq!(keeps(&two, shown.version), later, "with nothing else open");
    two.away();
    assert_eq!(keeps(&two, shown.version), later, "in a file that has it");
    assert_eq!(two.is(edit), CHANGED);
    two.there(
        "edit_transaction",
        json!({"transaction": taxi, "amount": 46}),
    );
    two.bring();
    let last = ["Changed −46.00 for Minicab in Outings, it was −45.00"];
    assert_eq!(keeps(&two, between), last);

    // The same for one that was dropped. It is in the list again then.
    assert_eq!(
        two.keeps_theirs(edit).did,
        "Kept theirs. 1 change was left out."
    );
    assert_eq!(two.list(), []);
    assert_eq!(keeps(&two, between), last);
    let list = two.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].theirs.len(), 3);
    two.keeps_mine(edit);
    assert_eq!(two.title_of(taxi), "Cab");
    two.back();
    two.are_the_same();
}

/// R30: what was left out can still be kept, with all that waited for it, and after another start.
#[test]
fn a_change_that_was_left_out_can_be_kept_later() {
    let mut two = Two::new();
    two.away();
    let taxi = two.transaction("Taxi");
    let edit = two.adds("edit_transaction", title(taxi, "Cab"));
    let puts = two.adds("set_category", put(&[taxi], "Fuel"));
    let alone = two.adds("set_note", json!({"category": "Fuel", "text": "Diesel"}));
    two.there("edit_transaction", title(taxi, "Minicab"));
    two.away_again();
    assert_eq!(two.categories_of(taxi), ["Outings"]);
    let left_out = two.keeps_theirs(edit);
    assert_eq!(left_out.did, "Kept theirs. 2 changes were left out.");
    assert_eq!((left_out.changes.len(), left_out.queued), (0, false));
    assert_eq!(left_out.conflicts, 0);
    assert_eq!(
        two.keeps_theirs(edit).did,
        "This change was left out before. Nothing was changed."
    );
    let early = two.settles(puts, Keep::Mine, None).unwrap_err();
    assert_eq!(
        early.message,
        format!(
            "This change needs another one that is not in the budget: “{}”.",
            two.row(edit).did.did
        )
    );
    two.sends_all();
    assert_eq!(two.is(alone), SAVED);

    two.start_again();
    assert_eq!(two.list(), []);
    let settled = two.keeps_mine(edit);
    assert_eq!(settled.changes.len(), 2);
    assert_eq!((two.is(edit), two.is(puts)), (SAVED, SAVED));
    assert_eq!(two.title_of(taxi), "Cab");
    assert_eq!(two.categories_of(taxi), ["Fuel"]);
    for keep in [Keep::Mine, Keep::Theirs] {
        let refused = two.settles(edit, keep, None).unwrap_err();
        assert_eq!(refused.code, Code::Refused);
        assert_eq!(refused.message, "This conflict is settled already.");
        assert_eq!(
            refused.next.as_deref(),
            Some("To take the change back, undo it in History.")
        );
        let unknown = two.settles(999, keep, None).unwrap_err();
        assert_eq!(unknown.code, Code::NotFound);
        assert_eq!(unknown.message, "There is no such conflict any more.");
        assert_eq!(unknown.next.as_deref(), Some("Look at the list again."));
    }
    two.are_the_same();
}

/// A change that is kept is made last, whatever number it has. So it is the first in History, and what an undo
/// takes back that names none. It is the same while the main server is away and once it has the change.
#[test]
fn what_is_kept_is_the_last_change_that_was_made() {
    for is_away in [true, false] {
        let mut two = Two::new();
        two.away();
        let taxi = two.transaction("Taxi");
        let edit = two.adds("edit_transaction", title(taxi, "Cab"));
        two.there("edit_transaction", title(taxi, "Minicab"));
        two.away_again();
        for amount in [1, 2] {
            two.adds("assign", json!({"category": "Fuel", "add": amount}));
        }
        let mut kept = two.row(edit).did.did;
        let version = two.here().list_conflicts().unwrap().version;
        if is_away {
            let input = SettleConflictInput {
                conflict: edit,
                keep: Keep::Mine,
                based_on: Some(version),
            };
            let here = two.here();
            here.settle(here.history(), &input, Who::Owner).unwrap();
            two.away_again();
        } else {
            kept = two.keeps_mine(edit).did;
            two.back();
        }
        let does = |name: &str, input: Value| match is_away {
            true => two.makes(name, input),
            false => two.there(name, input),
        };
        let list = |more: Value| {
            let mut input = json!({"limit": 3});
            input
                .as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            let all = does("list_changes", input);
            let all = all["changes"].as_array().unwrap().clone();
            all.into_iter()
                .map(|one| one["did"].clone())
                .collect::<Vec<_>>()
        };
        let [two_more, one_more] = [2, 1].map(|one| json!(format!("Assigned {one}.00 to Fuel")));
        let expected = [json!(kept), two_more.clone(), one_more.clone()];
        assert_eq!(list(json!({})), expected, "{is_away}");
        assert_eq!(list(json!({"offset": 1}))[..2], expected[1..]);
        assert_eq!(list(json!({"area": "budget"}))[..2], expected[1..]);
        assert_eq!(list(json!({"text": "assigned"}))[..2], expected[1..]);
        assert_eq!(list(json!({"text": "cab"}))[0], expected[0]);
        // Each page has the next ones, over the end of what is only here.
        let pages = [0, 2, 4].map(|offset| list(json!({"limit": 2, "offset": offset})));
        assert_eq!(pages.concat(), list(json!({"limit": 6})));

        let undone = does("undo", json!({}));
        assert_eq!(undone["did"], format!("Undone: {kept}"));
        assert_eq!(
            does("undo", json!({}))["did"],
            format!("Undone: {}", two_more.as_str().unwrap())
        );
    }
}

/// R27: the budget may have a change already, whoever made it.
#[test]
fn a_change_that_the_budget_has_already_is_kept_without_an_error() {
    for is_offline in [false, true] {
        let mut two = Two::new();
        two.away();
        let taxi = two.transaction("Taxi");
        let edit = two.adds("edit_transaction", title(taxi, "Cab"));
        let puts = two.adds("set_category", put(&[taxi], "Fuel"));
        two.there("edit_transaction", title(taxi, "Minicab"));
        two.sends_all();
        assert_eq!(two.is(edit), CHANGED);
        two.there("edit_transaction", title(taxi, "Cab"));
        match is_offline {
            true => two.away_again(),
            false => two.bring(),
        }
        let list = two.list();
        assert_eq!(list[0].choices, [Keep::Mine, Keep::Theirs]);
        let settled = two.keeps_mine(edit);
        assert_eq!(
            settled.did,
            "The budget has this already. What waited for it was made."
        );
        assert_eq!(settled.changes.len(), 1);
        assert_eq!((two.is(edit), two.row(edit).version), (SAVED, None));
        assert_eq!(two.is(puts), SAVED);

        two.away_again();
        let again = two.adds("edit_transaction", title(taxi, "Car"));
        two.there("edit_transaction", title(taxi, "Bus"));
        two.sends_all();
        two.there("edit_transaction", title(taxi, "Car"));
        two.bring();
        let settled = two.keeps_mine(again);
        assert_eq!(
            settled.did,
            "The budget has this already. Nothing was changed."
        );
        assert_eq!((settled.changes.len(), settled.queued), (0, false));
        two.back();
        two.are_the_same();
    }
}

/// R41: a change that this machine made before it was connected, and that is in no other budget. Whoever
/// joins writes it into the queue. Here the test does.
#[test]
fn a_goal_that_both_set_before_joining_shows_both_figures() {
    let mut two = Two::new();
    two.away();
    let goal = |amount: i64| json!({"category": "New laptop", "amount": amount});
    let set = two.adds("set_goal", goal(700));
    let note = |text: &str| json!({"category": "Fuel", "text": text});
    let wrote = two.adds("set_note", note("Diesel"));
    two.back();
    let only_here = "UPDATE queue SET state = 'conflict', why = 'only_here', until = position";
    two.queue_file().execute(only_here, []).unwrap();
    two.there("set_goal", goal(900));
    two.bring();
    let [second, first] = <[Conflict; 2]>::try_from(two.list()).unwrap();
    assert_eq!((first.conflict, second.conflict), (set, wrote));
    let says = |one: &Conflict| (one.why, one.short.clone(), one.message.clone());
    let either = "Keep mine to make your change on top of the budget as it is, or keep theirs to go on \
                  without it.";
    let there_too =
        "The budget does not have this change, and the same thing was changed there too.";
    let changed = |message: &str| {
        let short = "Changed twice".to_owned();
        (Reason::OnlyHere, short, message.to_owned())
    };
    assert_eq!(says(&first), changed(there_too));
    assert_eq!(first.next, either);
    assert!(first.mine.did.contains("700.00"), "{}", first.mine.did);
    assert!(did(&first.theirs)[0].contains("900.00"), "{first:?}");
    let not_there = "The budget does not have this change.".to_owned();
    let expected = (Reason::OnlyHere, "Not in the budget".to_owned(), not_there);
    assert_eq!((says(&second), second.theirs.len()), (expected, 0));
    assert_eq!(second.next, either);

    // Somebody goes on at this computer. Then "there" would be wrong.
    two.away();
    two.adds("set_note", note("Petrol"));
    let [second, _] = <[Conflict; 2]>::try_from(two.list()).unwrap();
    let since = "The budget does not have this change, and the same thing was changed since.";
    assert_eq!(says(&second), changed(since));
    assert_eq!(second.theirs.len(), 1);
    assert!(second.theirs[0].here);
    assert_eq!(second.theirs[0].change, Some(Numbers::TEMPORARY.change + 2));

    for id in [set, wrote] {
        assert_eq!(two.keeps_mine(id).changes.len(), 1);
        two.away_again();
    }
    let found = two.there("get_category", json!({"category": "New laptop"}));
    assert_eq!(found["category"]["target"]["amount"]["milli"], 700_000);
    two.back();
    two.are_the_same();
}

/// R44, R31: where another history took the place of the budget, a change says what it was and no more.
#[test]
fn a_change_that_means_nothing_any_more_can_only_be_left_out() {
    let mut two = Two::new();
    two.away();
    let [parking, taxi] = ["Parking", "Taxi"].map(|one| two.transaction(one));
    let lost = two.adds("edit_transaction", title(parking, "Garage"));
    let edit = two.adds("edit_transaction", title(taxi, "Cab"));
    let both = two.adds("set_category", put(&[parking, taxi], "Fuel"));
    for (one, name) in [(parking, "Car park"), (taxi, "Minicab")] {
        two.there("edit_transaction", title(one, name));
    }
    two.sends_all();
    let of_another_history = "UPDATE queue SET why = 'unreadable', problem = NULL WHERE id = ?1";
    two.queue_file()
        .execute(of_another_history, [lost])
        .unwrap();
    let [second, first] = <[Conflict; 2]>::try_from(two.list()).unwrap();
    assert_eq!((first.conflict, first.why), (lost, Reason::Unreadable));
    assert_eq!(first.short, "Cannot be kept");
    assert_eq!(
        first.message,
        "What this change was about cannot be found any more."
    );
    let again =
        "If you still want it, make it again yourself. Then keep theirs to take it off this list.";
    assert_eq!(first.next, again);
    assert_eq!(first.cannot_keep.as_deref(), Some("It cannot be kept."));
    assert_eq!(
        (&first.choices[..], &first.theirs[..]),
        (&[Keep::Theirs][..], &[][..])
    );
    assert_eq!(first.mine.did, two.row(lost).did.did);
    assert_eq!(first.with[0].then, "It is dropped with theirs.");
    assert_eq!(
        second.with[0].then,
        format!(
            "It also needs “{}”, which cannot be kept. So it is not made, whatever you choose here.",
            first.mine.did
        )
    );
    let refused = two.settles(lost, Keep::Mine, None).unwrap_err();
    assert_eq!(
        (refused.code, refused.message),
        (Code::Refused, first.message)
    );
    assert_eq!(refused.next, Some(first.next));
    assert_eq!(two.keeps_mine(edit).changes.len(), 1);
    assert_eq!(
        two.keeps_theirs(lost).did,
        "Kept theirs. 2 changes were left out."
    );
    assert_eq!(two.row(both).state, RowState::Dropped);
    let refused = two.settles(lost, Keep::Mine, None).unwrap_err();
    assert_eq!(refused.code, Code::Refused);
    assert_eq!(two.list(), [], "it would only have to be left out again");
}

/// R28, R29: the name of an account is taken. Nothing that needs the account can be made before.
#[test]
fn what_needs_an_account_whose_name_is_taken_says_so() {
    let mut two = Two::new();
    two.away();
    let taxi = two.transaction("Taxi");
    let card =
        json!({"action": "add", "what": "account", "name": "Travel card", "kind": "current"});
    let adds = two.adds("manage_setup", card.clone());
    let edit = two.adds("edit_transaction", title(taxi, "Cab"));
    let paid = json!({"transaction": taxi, "account": "Travel card"});
    let moves = two.adds("edit_transaction", paid);
    two.there("manage_setup", card);
    two.there("edit_transaction", title(taxi, "Minicab"));
    two.sends_all();
    assert_eq!(
        [adds, edit, moves].map(|id| two.is(id)),
        [REFUSED, CHANGED, WAITS]
    );
    let [second, first] = <[Conflict; 2]>::try_from(two.list()).unwrap();
    assert_eq!(first.message, "There is one called Travel card already.");
    assert_eq!(
        first.next,
        "Rename that one first. Then keep mine, or keep theirs to go on without it."
    );
    assert_eq!(did(&first.theirs), [&*first.mine.did]);
    assert_eq!(first.choices, [Keep::Theirs]);
    assert_eq!(
        second.with[0].then,
        format!(
            "It also needs “{}”, which cannot be kept as the budget is now. It waits for that one after you \
             keep mine, and is dropped once you keep theirs in one of them.",
            first.mine.did
        )
    );
    assert_eq!(second.with[0].also_needs, [adds]);
    assert_eq!(two.keeps_mine(edit).changes.len(), 1);
    let rename =
        json!({"action": "rename", "what": "account", "target": "Travel card", "name": "Old"});
    two.there("manage_setup", rename);
    two.away_again();
    let only = two.only();
    assert_eq!(only.choices, [Keep::Mine, Keep::Theirs]);
    // Neither a category nor Ready to assign has another figure then.
    assert_eq!(
        [only.mine.leaves, only.theirs_leaves].map(Option::unwrap),
        [
            "Leaves −50.00 in Travel card and 1\u{202f}800.00 in Cash.",
            "Leaves 0.00 in Travel card and 1\u{202f}750.00 in Cash."
        ]
    );
    assert_eq!(two.keeps_mine(adds).changes.len(), 2);
    two.back();
    two.are_the_same();
}

/// R13: a script that sends its change again is told where it is, whatever keeps it.
#[test]
fn a_retry_is_told_what_a_change_waits_for() {
    let two = Two::new();
    let taxi = two.transaction("Taxi");
    let retry = |key: &str, mut input: Value| {
        input["idempotency_key"] = json!(key);
        two.asks("edit_transaction", input)
    };
    let edit = retry("edit", title(taxi, "Cab"));
    let amount = retry("amount", json!({"transaction": taxi, "amount": 45}));
    let [first, second] = [&edit, &amount].map(|asked| two.queued(asked));
    two.there("edit_transaction", title(taxi, "Minicab"));
    two.sends_all();
    assert_eq!((two.is(first), two.is(second)), (CHANGED, WAITS));
    let told = |asked| {
        let refused = two.write(asked).unwrap_err();
        (refused.code, refused.message, refused.next.unwrap())
    };
    let (code, message, next) = told(&edit);
    assert_eq!(
        (code, &*message),
        (Code::Stale, "The same thing was changed twice.")
    );
    assert_eq!(
        next,
        format!(
            "It is kept under Conflicts, with the number {first}. Keep mine to make your change on top of \
             the budget as it is, or keep theirs to go on without it."
        )
    );
    let (code, message, next) = told(&amount);
    assert_eq!(code, Code::Refused);
    let did = two.row(first).did.did;
    assert_eq!(
        message,
        format!("This change waits for another one that was set aside: “{did}”.")
    );
    assert_eq!(
        next,
        format!("Choose for that one first. It is under Conflicts, with the number {first}.")
    );
    two.keeps_theirs(first);
    for (asked, id) in [(&edit, first), (&amount, second)] {
        let (_, message, next) = told(asked);
        assert_eq!(message, "Theirs was kept, so this change was left out.");
        assert_eq!(
            next,
            format!("To make it after all, keep mine for the number {id}.")
        );
    }
}

/// R41, R43: a main server has conflicts too, from when it was a copy. One that was replaced can only leave
/// them out.
#[test]
fn a_main_server_settles_what_it_has_from_before() {
    let mut two = Two::new();
    two.away();
    let [parking, taxi] = ["Parking", "Taxi"].map(|one| two.transaction(one));
    let edits = [parking, taxi].map(|one| two.adds("edit_transaction", title(one, "Mine")));
    let puts = two.adds("set_category", put(&[taxi], "Fuel"));
    for one in [parking, taxi] {
        two.there("edit_transaction", title(one, "Theirs"));
    }
    two.sends_all();
    two.back();
    two.here().leave_main("Disconnected").unwrap();
    let settled = two.keeps_mine(edits[1]);
    assert_eq!((settled.changes.len(), settled.queued), (2, false));
    assert_eq!((two.is(edits[1]), two.is(puts)), (SAVED, SAVED));
    let last = log(two.here(), 0).pop().unwrap();
    assert_eq!(settled.changes.last(), Some(&last.change.id));

    two.here().machine().heard_of(9).unwrap();
    two.start_again();
    let list = two.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].short, "Not possible now");
    assert_eq!(
        list[0].message,
        "This computer is not the main server any more."
    );
    assert_eq!(
        list[0].next,
        "Connect it with the new main server, then choose. Or keep theirs to go on without it."
    );
    assert_eq!(
        list[0].cannot_keep.as_deref(),
        Some("It can be kept again once this computer is connected.")
    );
    assert_eq!(did(&list[0].theirs).len(), 1);
    let refused = two.settles(edits[0], Keep::Mine, None).unwrap_err();
    assert_eq!(
        (refused.code, &refused.message),
        (Code::Replaced, &list[0].message)
    );
    assert_eq!(two.keeps_theirs(edits[0]).conflicts, 0);
}

/// The figures of a month that is not on the screen say which one it is.
#[test]
fn what_a_choice_leaves_in_another_month_names_it() {
    let mut two = Two::new();
    let set = |amount: i64| json!({"category": "Outings", "amount": amount, "month": "2027-01"});
    two.away();
    two.adds("assign", set(48));
    two.there("assign", set(40));
    two.sends_all();
    let only = two.only();
    let [mine, theirs] = [only.mine.leaves, only.theirs_leaves].map(Option::unwrap);
    for says in [mine, theirs] {
        assert!(
            says.starts_with("Leaves ") && says.ends_with(" in Outings, in January 2027."),
            "{says}"
        );
    }
}

/// R25, R30: a change was set aside a moment ago, and the `offline.db` still shows it. So the list is made on
/// `kanz.db`, with what waits. What this machine did since is in that list, and so it was seen by whoever chooses.
/// What it did after the list was not.
#[test]
fn a_conflict_that_was_just_listed_can_be_settled_with_an_own_change_since() {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Then {
        Nothing,
        /// What waited is sent before the choice.
        IsSent,
        /// The file is made again before the choice.
        IsMadeAgain,
        /// This machine does something to the same thing.
        IsChangedHere,
        /// The main server brings something that others did to it.
        IsChangedThere,
    }
    for then in [
        Then::Nothing,
        Then::IsSent,
        Then::IsMadeAgain,
        Then::IsChangedHere,
        Then::IsChangedThere,
    ] {
        let mut two = Two::new();
        two.away();
        let [taxi, parking] = ["Taxi", "Parking"].map(|title| two.transaction(title));
        let name = "Parking and tolls";
        assert_eq!(two.categories_of(parking), [name]);
        let both = two.adds("set_category", put(&[taxi, parking], name));
        two.there("set_category", put(&[taxi], "Groceries"));
        two.sends_all();
        assert_eq!(two.is(both), CHANGED);
        two.adds("set_category", put(&[parking], "Outings"));
        let list = two.here().list_conflicts().unwrap();
        let theirs = [
            "Put −50.00 for Taxi in Groceries",
            "Put −14.00 for Parking in Outings",
        ];
        assert_eq!(did(&list.conflicts[0].theirs), theirs);

        let last = "Put −14.00 for Parking in Groceries";
        match then {
            Then::Nothing => {}
            Then::IsSent => two.sends_all(),
            Then::IsMadeAgain => two.away_again(),
            Then::IsChangedHere => {
                two.adds("set_category", put(&[parking], "Groceries"));
            }
            Then::IsChangedThere => {
                two.there("set_category", put(&[parking], "Groceries"));
                two.bring();
            }
        }
        let chosen = two.settles(both, Keep::Mine, Some(list.version));
        if matches!(then, Then::IsChangedHere | Then::IsChangedThere) {
            let refused = chosen.unwrap_err();
            assert_eq!(refused.code, Code::Stale, "{then:?}");
            let later: Vec<_> = refused.changes.iter().map(|one| &*one.did).collect();
            assert_eq!(later, [last], "{then:?}");
            // The next list has it.
            two.keeps_mine(both);
        } else {
            chosen.unwrap_or_else(|refused| panic!("{then:?}: {refused:?}"));
        }
        assert_eq!(two.categories_of(parking), [name], "{then:?}");
        two.back();
        two.are_the_same();
    }
}
