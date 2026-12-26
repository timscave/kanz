//! The numbers of the records that a write makes, for those who give them another number than the next
//! one: the page before the server answers, and a copy while its main server is away (R20 and R21 in
//! `docs/architecture/sync.md`).

use std::collections::BTreeMap;

use kanz_core::{Change, Entity, Id};

use crate::Plan;

/// Where the numbers of a plan begin that gets others by [`number_by_kind`]. No record of a budget has a
/// number below zero, and the number of an assignment in such a category still fits.
pub const PROVISIONAL: Id = -4_000_000_000_000;

/// The records that take a number of their own, in the order they are made. In the changes of an undo or
/// a redo these are also the ones that come back, which have a number.
pub fn made(changes: &[Change]) -> Vec<(Entity, Id)> {
    let own = |change: &Change| match change {
        Change::Account(delta) => delta.before.is_none(),
        Change::Group(delta) => delta.before.is_none(),
        Change::Category(delta) => delta.before.is_none(),
        Change::Transaction(delta) => delta.before.is_none(),
        Change::Settings(_)
        | Change::Loan(_)
        | Change::Target(_)
        | Change::Assignment(_)
        | Change::Note(_) => false,
    };
    let own = changes.iter().filter(|change| own(change));
    own.map(|change| (change.entity(), change.id())).collect()
}

/// The place of each new record among those of its kind.
pub fn places(made: &[(Entity, Id)]) -> Vec<(Entity, usize, Id)> {
    let mut counts = BTreeMap::new();
    let place = |&(entity, id): &(Entity, Id)| {
        let count = counts.entry(entity).or_insert(0);
        *count += 1;
        (entity, *count - 1, id)
    };
    made.iter().map(place).collect()
}

/// Gives each new record of a plan the number that `number` has for its kind and its place in that kind.
///
/// The kinds are counted apart from each other. A write that is planned again when something else changed
/// may make fewer records by then, and the others keep their numbers: a form or a later write may have
/// them. The plan has to be made with a [`crate::Context::next_id`] from [`PROVISIONAL`] on.
pub fn number_by_kind(plan: &mut Plan, mut number: impl FnMut(Entity, usize) -> Id) {
    let names: BTreeMap<_, _> = places(&made(&plan.changes))
        .into_iter()
        .map(|(entity, place, id)| (id, number(entity, place)))
        .collect();
    let name = |id| names.get(&id).copied().unwrap_or(id);
    if !names.is_empty() {
        plan.changes.iter_mut().for_each(|one| one.renumber(name));
        plan.record = plan.record.map(name);
    }
}

#[cfg(test)]
mod tests {
    use kanz_core::{
        Category, Counts, Date, Group, Line, Money, Month, Transaction, TransactionKind, Transfer,
    };

    use super::*;
    use crate::Area;

    fn plan(changes: Vec<Change>, record: Id) -> Plan {
        Plan {
            changes,
            did: String::new(),
            area: Area::Budget,
            month: Month::new(2026, 12).unwrap(),
            record: Some(record),
            notes: Vec::new(),
        }
    }

    fn transaction(id: Id, category: Id, other: Option<Id>) -> Transaction {
        Transaction {
            id,
            date: Date::new(2026, 12, 15).unwrap(),
            account: 3,
            title: String::new(),
            amount: Money::from_milli(-25_000),
            kind: TransactionKind::Normal,
            transfer: other.map(|transaction| Transfer {
                transaction,
                account: 4,
            }),
            deleted: None,
            lines: vec![Line {
                category: Counts::Category(category),
                amount: Money::from_milli(-25_000),
                memo: String::new(),
            }],
        }
    }

    /// A person may have such an amount, in a currency with large figures.
    #[test]
    fn an_amount_is_never_taken_for_a_number() {
        let mut one = transaction(PROVISIONAL, 7, None);
        one.amount = Money::from_milli(PROVISIONAL);
        one.lines[0].amount = one.amount;
        assert!(one.amount.within_limit());
        let mut plan = plan(vec![Change::new(one.clone())], PROVISIONAL);
        number_by_kind(&mut plan, |_, _| 300);
        assert_eq!(plan.changes, [Change::new(Transaction { id: 300, ..one })]);
    }

    /// Wherever one names another, and whatever the order they are made in.
    #[test]
    fn each_kind_is_numbered_by_itself() {
        let first = PROVISIONAL;
        let changes = vec![
            Change::new(Group {
                id: first,
                name: "Home".to_owned(),
                colour: "#3B5BC0".to_owned(),
                position: 1,
                hidden: false,
            }),
            Change::new(transaction(first + 1, first + 3, Some(first + 2))),
            Change::new(transaction(first + 2, 7, Some(first + 1))),
            Change::new(Category {
                id: first + 3,
                group: first,
                name: "Rent".to_owned(),
                position: 1,
                hidden: false,
                pinned: None,
                note: String::new(),
            }),
        ];
        let mut plan = plan(changes, first + 2);
        let mut asked = Vec::new();
        number_by_kind(&mut plan, |entity, place| {
            asked.push((entity, place));
            let kind = match entity {
                Entity::Group => 100,
                Entity::Category => 200,
                _ => 300,
            };
            kind + Id::try_from(place).unwrap()
        });
        let of = [
            Entity::Group,
            Entity::Transaction,
            Entity::Transaction,
            Entity::Category,
        ];
        assert_eq!(asked, of.into_iter().zip([0, 0, 1, 0]).collect::<Vec<_>>());
        assert_eq!(
            made(&plan.changes),
            of.into_iter().zip([100, 300, 301, 200]).collect::<Vec<_>>()
        );
        assert_eq!(
            plan.changes[1],
            Change::new(transaction(300, 200, Some(301)))
        );
        assert_eq!(plan.changes[2], Change::new(transaction(301, 7, Some(300))));
        assert_eq!(plan.record, Some(301));
    }
}
