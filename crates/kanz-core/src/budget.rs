//! A month of the budget: Assigned, Activity, Available, Ready to assign, and what rolls over.
//!
//! The rules, in one place:
//!
//! - A category's Available is what it carried into the month, plus Assigned, plus Activity
//!   (spending is negative).
//! - What is left at the end of a month carries over. A category below zero starts the next month at
//!   zero, and what it overspent comes out of that month's Ready to assign.
//! - Money assigned in a later month is held back from this month's Ready to assign, as far as the
//!   income of the months between does not pay for it.
//! - A transaction that still needs a category is counted apart. It is in the accounts, and in no
//!   category.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Money, Month};

/// One category in one month.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryMonth {
    /// What it had left when the month began, never below zero.
    pub carried: Money,
    pub assigned: Money,
    /// What was spent, as a negative amount, and what came back.
    pub activity: Money,
    pub available: Money,
}

impl CategoryMonth {
    pub fn new(carried: Money, assigned: Money, activity: Money) -> Self {
        Self {
            carried,
            assigned,
            activity,
            available: carried + assigned + activity,
        }
    }

    /// The same category in the month after, before anything happens there.
    pub fn into_next(self) -> Self {
        let carried = self.available.or_zero();
        Self::new(carried, Money::ZERO, Money::ZERO)
    }

    /// How far below zero it is; zero when it is not.
    pub fn overspent(self) -> Money {
        (-self.available).or_zero()
    }
}

/// What a month adds to the whole budget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonthFlow {
    /// What came in for Ready to assign.
    pub income: Money,
    pub assigned: Money,
    /// The activity of every category.
    pub activity: Money,
    /// The total its categories are below zero by at the end of the month.
    pub overspent: Money,
    /// The transactions that still need a category.
    pub uncategorised: Money,
}

/// Ready to assign in a month, with the parts it is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadyToAssign {
    pub amount: Money,
    /// Left over from the months before.
    pub from_before: Money,
    /// What came in this month.
    pub income: Money,
    /// What was assigned this month.
    pub assigned: Money,
    /// What was overspent in the month before, taken out of this one.
    pub overspent_before: Money,
    /// Assigned in later months and not paid for by their income.
    pub held_for_later: Money,
}

/// Ready to assign in `month`, from the flows of every month in order.
///
/// `flows` may skip months in which nothing happened.
pub fn ready_to_assign<'a>(
    flows: impl IntoIterator<Item = (Month, &'a MonthFlow)>,
    month: Month,
) -> ReadyToAssign {
    let mut ready = ReadyToAssign::default();
    // How far the assignments of the months after `month` run ahead of their income, so far.
    let mut ahead = Money::ZERO;
    for (at, flow) in flows {
        if at < month {
            ready.from_before += flow.income - flow.assigned;
            if at == month.previous() {
                ready.overspent_before = flow.overspent;
            } else {
                ready.from_before -= flow.overspent;
            }
        } else if at == month {
            ready.income = flow.income;
            ready.assigned = flow.assigned;
        } else {
            ahead += flow.assigned - flow.income;
            ready.held_for_later = ready.held_for_later.max(ahead);
        }
    }
    ready.amount = ready.from_before - ready.overspent_before + ready.income
        - ready.assigned
        - ready.held_for_later;
    ready
}

/// The balance identity (D8): at the end of a month, the budget accounts hold exactly what is ready
/// to assign, held for later, available in the categories and waiting for a category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    /// The balances of the budget accounts.
    pub accounts: Money,
    pub ready_to_assign: Money,
    pub held_for_later: Money,
    pub available: Money,
    pub uncategorised: Money,
}

impl Identity {
    /// What the accounts hold beyond what the budget explains. Zero, or something is wrong.
    pub fn difference(self) -> Money {
        self.accounts
            - self.ready_to_assign
            - self.held_for_later
            - self.available
            - self.uncategorised
    }

    pub fn holds(self) -> bool {
        self.difference().is_zero()
    }
}

/// Where a line of a transaction in a budget account counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Counts<C> {
    /// It is income: it adds to Ready to assign.
    ReadyToAssign,
    Category(C),
    /// It still needs a category.
    Uncategorised,
}

/// Every month of a budget, worked out from the start. This is what the store's kept totals are
/// compared with, and what tests use as the truth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Months<C: Ord> {
    pub categories: BTreeMap<(Month, C), CategoryMonth>,
    pub flows: BTreeMap<Month, MonthFlow>,
}

/// Works out every month from the lines of the budget accounts and the amounts assigned.
///
/// A category has an entry for every month from its first line or assignment to the last month in
/// which anything happens in the budget.
pub fn work_out<C: Copy + Ord>(
    lines: impl IntoIterator<Item = (Month, Counts<C>, Money)>,
    assigned: impl IntoIterator<Item = (Month, C, Money)>,
) -> Months<C> {
    let mut flows: BTreeMap<Month, MonthFlow> = BTreeMap::new();
    let mut cells: BTreeMap<C, BTreeMap<Month, (Money, Money)>> = BTreeMap::new();
    for (month, counts, amount) in lines {
        let flow = flows.entry(month).or_default();
        match counts {
            Counts::ReadyToAssign => flow.income += amount,
            Counts::Uncategorised => flow.uncategorised += amount,
            Counts::Category(category) => {
                flow.activity += amount;
                cells
                    .entry(category)
                    .or_default()
                    .entry(month)
                    .or_default()
                    .1 += amount;
            }
        }
    }
    for (month, category, amount) in assigned {
        flows.entry(month).or_default().assigned += amount;
        cells
            .entry(category)
            .or_default()
            .entry(month)
            .or_default()
            .0 += amount;
    }
    let mut categories = BTreeMap::new();
    if let Some(last) = flows.keys().next_back().copied() {
        for (category, months) in cells {
            let first = *months.keys().next().expect("a category with an entry");
            let mut before = CategoryMonth::default();
            for month in first.through(last) {
                let (assigned, activity) = months.get(&month).copied().unwrap_or_default();
                let cell = CategoryMonth::new(before.available.or_zero(), assigned, activity);
                if cell.overspent().is_positive() {
                    flows.entry(month).or_default().overspent += cell.overspent();
                }
                categories.insert((month, category), cell);
                before = cell;
            }
        }
    }
    Months { categories, flows }
}

impl<C: Copy + Ord> Months<C> {
    /// One category in one month, also before its first entry and after the last one.
    pub fn category(&self, month: Month, category: C) -> CategoryMonth {
        if let Some(cell) = self.categories.get(&(month, category)) {
            return *cell;
        }
        // The entries of a category have no gap, so this one is before them or after them.
        self.flows
            .keys()
            .next_back()
            .filter(|&&last| last < month)
            .and_then(|&last| self.categories.get(&(last, category)))
            .map(|cell| {
                // Overspending of the last month is not carried any further than the next one.
                cell.into_next()
            })
            .unwrap_or_default()
    }

    pub fn ready_to_assign(&self, month: Month) -> ReadyToAssign {
        ready_to_assign(self.flows.iter().map(|(&month, flow)| (month, flow)), month)
    }

    /// The balance identity at the end of `month`, given what the budget accounts held then.
    pub fn identity(&self, month: Month, accounts: Money) -> Identity {
        let ready = self.ready_to_assign(month);
        let categories: std::collections::BTreeSet<C> = self
            .categories
            .keys()
            .map(|&(_, category)| category)
            .collect();
        Identity {
            accounts,
            ready_to_assign: ready.amount,
            held_for_later: ready.held_for_later,
            available: categories
                .into_iter()
                .map(|c| self.category(month, c).available)
                .sum(),
            uncategorised: self
                .flows
                .range(..=month)
                .map(|(_, flow)| flow.uncategorised)
                .sum(),
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn month(text: &str) -> Month {
        text.parse().unwrap()
    }

    fn units(units: i64) -> Money {
        Money::units(units)
    }

    const RENT: u8 = 1;
    const FOOD: u8 = 2;

    /// Two months written by hand: 5 000 comes in, food is overspent by 50 in November.
    fn autumn() -> Months<u8> {
        work_out(
            [
                (month("2026-11"), Counts::ReadyToAssign, units(5000)),
                (month("2026-11"), Counts::Category(RENT), units(-3000)),
                (month("2026-11"), Counts::Category(FOOD), units(-850)),
                (month("2026-12"), Counts::ReadyToAssign, units(5000)),
                (month("2026-12"), Counts::Category(FOOD), units(-200)),
                (month("2026-12"), Counts::Uncategorised, units(-85)),
            ],
            [
                (month("2026-11"), RENT, units(3100)),
                (month("2026-11"), FOOD, units(800)),
                (month("2026-12"), RENT, units(2900)),
                (month("2026-12"), FOOD, units(900)),
            ],
        )
    }

    #[test]
    fn what_is_left_carries_over_and_overspending_does_not() {
        let months = autumn();
        let rent = months.category(month("2026-12"), RENT);
        assert_eq!((rent.carried, rent.available), (units(100), units(3000)));
        let november = months.category(month("2026-11"), FOOD);
        assert_eq!(
            (november.available, november.overspent()),
            (units(-50), units(50))
        );
        let december = months.category(month("2026-12"), FOOD);
        assert_eq!(
            (december.carried, december.available),
            (Money::ZERO, units(700))
        );
    }

    #[test]
    fn overspending_comes_out_of_the_next_month() {
        let months = autumn();
        // 5 000 less 3 900 assigned. The 50 overspent does not count yet.
        assert_eq!(months.ready_to_assign(month("2026-11")).amount, units(1100));
        let december = months.ready_to_assign(month("2026-12"));
        assert_eq!(december.from_before, units(1100));
        assert_eq!(december.overspent_before, units(50));
        assert_eq!(december.amount, units(1100 - 50 + 5000 - 3800));
    }

    #[test]
    fn the_accounts_hold_what_the_budget_explains() {
        let months = autumn();
        for (at, accounts) in [("2026-11", 1150), ("2026-12", 5865), ("2027-03", 5865)] {
            let identity = months.identity(month(at), units(accounts));
            assert!(identity.holds(), "{at}: {identity:?}");
        }
        assert!(!months.identity(month("2026-12"), units(5864)).holds());
    }

    #[test]
    fn a_month_after_the_last_one_starts_from_what_was_left() {
        let months = autumn();
        let later = months.category(month("2027-06"), RENT);
        assert_eq!(
            (later.carried, later.assigned, later.available),
            (units(3000), Money::ZERO, units(3000))
        );
        assert_eq!(
            months.category(month("2020-01"), RENT),
            CategoryMonth::default()
        );
    }

    #[test]
    fn money_assigned_ahead_is_held_back_now() {
        let january = month("2027-01");
        let assigned = [
            (month("2026-12"), RENT, units(1000)),
            (january, RENT, units(400)),
        ];
        let income = (month("2026-12"), Counts::ReadyToAssign, units(2000));
        let months = work_out([income], assigned);
        let december = months.ready_to_assign(month("2026-12"));
        assert_eq!(
            (december.amount, december.held_for_later),
            (units(600), units(400))
        );
        assert_eq!(months.ready_to_assign(january).amount, units(600));

        // January's own income pays for it once it is there, and December gets its 400 back.
        let months = work_out(
            [income, (january, Counts::ReadyToAssign, units(2000))],
            assigned,
        );
        assert_eq!(months.ready_to_assign(month("2026-12")).amount, units(1000));
        assert_eq!(months.ready_to_assign(january).amount, units(2600));
    }

    #[derive(Clone, Debug)]
    struct Generated {
        lines: Vec<(Month, Counts<u8>, Money)>,
        assigned: Vec<(Month, u8, Money)>,
    }

    fn any_month() -> impl Strategy<Value = Month> {
        (0i32..14).prop_map(|by| month("2026-06").plus(by))
    }

    fn any_amount() -> impl Strategy<Value = Money> {
        (-500_000i64..500_000).prop_map(Money::from_milli)
    }

    fn any_budget() -> impl Strategy<Value = Generated> {
        let counts = prop_oneof![
            2 => Just(Counts::ReadyToAssign),
            6 => (0u8..5).prop_map(Counts::Category),
            1 => Just(Counts::Uncategorised),
        ];
        (
            prop::collection::vec((any_month(), counts, any_amount()), 0..40),
            prop::collection::vec((any_month(), 0u8..5, any_amount()), 0..30),
        )
            .prop_map(|(lines, assigned)| Generated { lines, assigned })
    }

    proptest! {
        #[test]
        fn the_identity_holds_for_every_budget(budget in any_budget(), at in any_month()) {
            let accounts =
                budget.lines.iter().filter(|line| line.0 <= at).map(|line| line.2).sum();
            let months = work_out(budget.lines, budget.assigned);
            let identity = months.identity(at, accounts);
            prop_assert!(identity.holds(), "{:?}", identity);
        }

        #[test]
        fn moving_money_changes_no_total(
            budget in any_budget(), at in any_month(), from in 0u8..5, to in 0u8..5,
            milli in 0i64..500_000,
        ) {
            let amount = Money::from_milli(milli);
            let before = work_out(budget.lines.clone(), budget.assigned.clone());
            let mut assigned = budget.assigned;
            assigned.extend([(at, from, -amount), (at, to, amount)]);
            let after = work_out(budget.lines, assigned);
            prop_assert_eq!(before.ready_to_assign(at).amount, after.ready_to_assign(at).amount);
            let total = |months: &Months<u8>| -> Money {
                (0..5).map(|category| months.category(at, category).available).sum()
            };
            prop_assert_eq!(total(&before), total(&after));
        }

        /// The kept row of a month says all that later months need to know of the ones before it.
        #[test]
        fn a_month_follows_from_the_one_before(budget in any_budget()) {
            let months = work_out(budget.lines, budget.assigned);
            for (&(at, category), cell) in &months.categories {
                let before = months.category(at.previous(), category);
                prop_assert_eq!(cell.carried, before.into_next().carried);
                prop_assert_eq!(cell.available, cell.carried + cell.assigned + cell.activity);
                prop_assert!(!cell.carried.is_negative());
            }
        }

        #[test]
        fn assigning_moves_money_out_of_ready_to_assign(
            budget in any_budget(), at in any_month(), category in 0u8..5, milli in 1i64..500_000,
        ) {
            // Only what happened up to this month, so that nothing later leans on it.
            let mut budget = budget;
            budget.lines.retain(|line| line.0 <= at);
            budget.assigned.retain(|line| line.0 <= at);
            let amount = Money::from_milli(milli);
            let before = work_out(budget.lines.clone(), budget.assigned.clone());
            let mut assigned = budget.assigned;
            assigned.push((at, category, amount));
            let after = work_out(budget.lines, assigned);
            prop_assert_eq!(
                after.ready_to_assign(at).amount,
                before.ready_to_assign(at).amount - amount
            );
            prop_assert_eq!(
                after.category(at, category).available,
                before.category(at, category).available + amount
            );
        }
    }
}
