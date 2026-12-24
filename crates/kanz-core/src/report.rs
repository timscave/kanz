//! Report maths: spending over months, its average, and the parts a month is cut in.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Money, Month};

/// The parts of a month, as the strip and the stacked columns draw them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parts<G> {
    /// The groups with a part of their own, biggest first.
    pub named: Vec<(G, Money)>,
    /// How many groups share the last part, and what they hold together.
    pub rest: Option<(usize, Money)>,
}

/// The most groups that get a part of their own.
const MOST_PARTS: usize = 6;
/// A group gets its own part when it holds at least one in this many of the whole.
const SHARE: i64 = 20;

/// Cuts a month in parts: the groups that hold at least a twentieth of it, biggest first and six
/// at most; the others share one. Groups of the same size keep the order they came in.
pub fn parts<G: Copy>(groups: &[(G, Money)]) -> Parts<G> {
    let whole: Money = groups.iter().map(|&(_, amount)| amount.or_zero()).sum();
    let mut sorted = groups.to_vec();
    sorted.sort_by_key(|&(_, amount)| std::cmp::Reverse(amount));
    let named = sorted
        .iter()
        .take(MOST_PARTS)
        .take_while(|(_, amount)| {
            amount.is_positive()
                && i128::from(amount.milli()) * i128::from(SHARE) >= i128::from(whole.milli())
        })
        .count();
    let rest = sorted.split_off(named);
    Parts {
        named: sorted,
        rest: (!rest.is_empty())
            .then(|| (rest.len(), rest.iter().map(|&(_, amount)| amount).sum())),
    }
}

/// The average of some months, to the nearest hundredth of a unit. `None` without any month.
pub fn average(months: &[Money]) -> Option<Money> {
    let count = i64::try_from(months.len())
        .ok()
        .filter(|&count| count > 0)?;
    Some(months.iter().copied().sum::<Money>().times_ratio(1, count))
}

/// What was spent on one thing in each month of a report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spent {
    pub months: Vec<Money>,
    /// The average of the full months.
    pub average: Option<Money>,
}

/// The months of a report. The averages leave out the month that is still running, and the months
/// before the budget began.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    pub months: Vec<Month>,
    full: std::ops::Range<usize>,
}

impl Window {
    /// The `count` months that end with `last`. `running` is the month of today and `began` the
    /// first month of the budget.
    pub fn new(last: Month, count: u8, running: Month, began: Month) -> Self {
        let first = last.plus(1 - i32::from(count.max(1)));
        let months: Vec<Month> = first.through(last).collect();
        let from = months.partition_point(|&month| month < began);
        let to = months.partition_point(|&month| month < running).max(from);
        Self {
            months,
            full: from..to,
        }
    }

    /// The months an average is of.
    pub fn full(&self) -> &[Month] {
        &self.months[self.full.clone()]
    }

    fn position(&self, month: Month) -> Option<usize> {
        self.months.binary_search(&month).ok()
    }

    pub fn average(&self, months: &[Money]) -> Option<Money> {
        average(&months[self.full.clone()])
    }

    /// What was spent on each thing, from its activity in each month. Spending is a negative
    /// activity and a positive amount here; money that came back takes from it. A thing with no
    /// activity in these months has no entry.
    pub fn spending<K: Copy + Ord>(
        &self,
        activity: impl IntoIterator<Item = (K, Month, Money)>,
    ) -> BTreeMap<K, Spent> {
        let mut spent: BTreeMap<K, Vec<Money>> = BTreeMap::new();
        for (key, month, amount) in activity {
            if let Some(at) = self.position(month) {
                spent
                    .entry(key)
                    .or_insert_with(|| vec![Money::ZERO; self.months.len()])[at] -= amount;
            }
        }
        spent
            .into_iter()
            .map(|(key, months)| {
                let average = self.average(&months);
                (key, Spent { months, average })
            })
            .collect()
    }
}

/// Income against spending in one month.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomeAndSpending {
    pub income: Money,
    pub spent: Money,
    pub left: Money,
}

impl IncomeAndSpending {
    /// From a month's income and its activity, where spending is negative.
    pub fn new(income: Money, activity: Money) -> Self {
        Self {
            income,
            spent: -activity,
            left: income + activity,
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

    const ASSIGNED: [(&str, i64); 18] = [
        ("Bills", 5319),
        ("Debt", 2950),
        ("Everyday", 4650),
        ("Kids", 1700),
        ("Health", 600),
        ("Car", 750),
        ("Home", 650),
        ("Work", 850),
        ("Subscriptions", 180),
        ("Giving", 1000),
        ("Fun", 930),
        ("Travel", 700),
        ("Education", 450),
        ("Parents", 1000),
        ("Pets", 280),
        ("Taxes", 680),
        ("Tech", 200),
        ("Goals", 2400),
    ];

    const SPENT: [(&str, i64); 18] = [
        ("Bills", 5161),
        ("Debt", 1450),
        ("Everyday", 4170),
        ("Kids", 1350),
        ("Health", 345),
        ("Car", 64),
        ("Home", 300),
        ("Work", 716),
        ("Subscriptions", 180),
        ("Giving", 700),
        ("Fun", 245),
        ("Travel", 0),
        ("Education", 450),
        ("Parents", 800),
        ("Pets", 120),
        ("Taxes", 0),
        ("Tech", 0),
        ("Goals", 0),
    ];

    fn sample(groups: [(&'static str, i64); 18]) -> Parts<&'static str> {
        parts(&groups.map(|(name, amount)| (name, units(amount))))
    }

    #[test]
    fn the_strip_of_the_sample() {
        let strip = sample(ASSIGNED);
        let named = [
            ("Bills", 5319),
            ("Everyday", 4650),
            ("Debt", 2950),
            ("Goals", 2400),
            ("Kids", 1700),
        ];
        assert_eq!(
            strip.named,
            named.map(|(name, amount)| (name, units(amount)))
        );
        assert_eq!(strip.rest, Some((13, units(8270))));
    }

    #[test]
    fn the_column_of_december_in_the_sample() {
        let column = sample(SPENT);
        let names: Vec<_> = column.named.iter().map(|&(name, _)| name).collect();
        assert_eq!(names, ["Bills", "Everyday", "Debt", "Kids"]);
        assert_eq!(column.rest, Some((14, units(3920))));
    }

    #[test]
    fn six_parts_at_most_and_none_for_nothing() {
        let even: Vec<_> = (0..10).map(|group| (group, units(100))).collect();
        let cut = parts(&even);
        assert_eq!(
            cut.named
                .iter()
                .map(|&(group, _)| group)
                .collect::<Vec<_>>(),
            [0, 1, 2, 3, 4, 5]
        );
        assert_eq!(cut.rest, Some((4, units(400))));
        assert_eq!(
            parts(&[(1, Money::ZERO)]),
            Parts {
                named: vec![],
                rest: Some((1, Money::ZERO))
            }
        );
        assert_eq!(
            parts::<u8>(&[]),
            Parts {
                named: vec![],
                rest: None
            }
        );
    }

    #[test]
    fn the_average_month_of_the_sample() {
        let window = Window::new(month("2026-12"), 6, month("2026-12"), month("2026-07"));
        let spent = [18_719, 24_889, 18_409, 17_359, 22_734, 16_051];
        let lines = window.months.clone().into_iter().zip(spent);
        let report = window.spending(lines.map(|(month, spent)| ((), month, units(-spent))));
        assert_eq!(report[&()].average, Some(units(20_422)));
        assert_eq!(report[&()].months, spent.map(units));
        let full = window.full();
        assert_eq!((full[0], full[4]), (month("2026-07"), month("2026-11")));
        assert_eq!(full.len(), 5);
    }

    #[test]
    fn the_average_counts_full_months_of_the_budget() {
        let months = [100, 200, 300, 400, 500, 60].map(units);
        let average = |last, running, began| {
            Window::new(month(last), 6, month(running), month(began)).average(&months)
        };
        assert_eq!(average("2026-12", "2026-12", "2026-01"), Some(units(300)));
        assert_eq!(average("2026-12", "2026-12", "2026-10"), Some(units(450)));
        assert_eq!(average("2026-11", "2026-12", "2026-01"), Some(units(260)));
        assert_eq!(average("2026-12", "2026-12", "2026-12"), None);
    }

    #[test]
    fn income_against_spending() {
        let december = IncomeAndSpending::new(units(21_000), units(-16_051));
        assert_eq!(
            (december.spent, december.left),
            (units(16_051), units(4949))
        );
    }

    proptest! {
        #[test]
        fn the_parts_add_up_to_the_whole(
            amounts in prop::collection::vec(-100_000i64..1_000_000, 0..25),
        ) {
            let groups: Vec<_> =
                amounts.into_iter().map(Money::from_milli).enumerate().collect();
            let cut = parts(&groups);
            let whole: Money = groups.iter().map(|&(_, amount)| amount).sum();
            let named: Money = cut.named.iter().map(|&(_, amount)| amount).sum();
            let (count, rest) = cut.rest.unwrap_or_default();
            prop_assert_eq!(named + rest, whole);
            prop_assert_eq!(cut.named.len() + count, groups.len());
            prop_assert!(cut.named.len() <= MOST_PARTS);
            prop_assert!(cut.named.is_sorted_by(|a, b| a.1 >= b.1));
        }

        #[test]
        fn categories_add_up_to_their_group(
            lines in prop::collection::vec((0u8..6, 0i32..8, -100_000i64..100_000), 0..60),
        ) {
            let window = Window::new(month("2026-12"), 6, month("2026-12"), month("2020-01"));
            let lines: Vec<_> = lines
                .into_iter()
                .map(|(category, back, amount)| {
                    (category, month("2026-12").plus(-back), Money::from_milli(amount))
                })
                .collect();
            let categories = window.spending(lines.iter().copied());
            let groups = window.spending(lines.iter().map(|&(c, month, amount)| (c / 2, month, amount)));
            for (group, spent) in groups {
                for (at, &whole) in spent.months.iter().enumerate() {
                    let sum: Money = categories
                        .iter()
                        .filter(|(category, _)| **category / 2 == group)
                        .map(|(_, spent)| spent.months[at])
                        .sum();
                    prop_assert_eq!(sum, whole);
                }
            }
        }
    }
}
