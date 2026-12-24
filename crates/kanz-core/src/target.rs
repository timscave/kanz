//! Targets: what a category needs this month, and goals, which are targets with a date.
//!
//! The monthly amount is worked out from what is left each time it is asked for, and is never
//! stored. A month in which less was assigned makes the later ones larger by itself.

use serde::{Deserialize, Serialize};

use crate::{CategoryMonth, Money, Month};

/// What a category is asked to hold or receive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    /// The same amount assigned every month, whatever is left from before.
    Monthly { amount: Money },
    /// Filled up to the amount every month: what is left from before counts.
    Refill { amount: Money },
    /// The amount by the end of a month. A yearly one starts again after its month.
    ByDate {
        amount: Money,
        by: Month,
        yearly: bool,
    },
    /// A loan paid off by the end of a month.
    PayOff { by: Month },
}

/// What is owed on a loan, for a target that pays it off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Owed {
    /// When the month began. The monthly amount comes from this one, so that a payment made during
    /// the month does not change what the month asks for.
    pub at_start: Money,
    pub now: Money,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum TargetState {
    /// The month has what the target asks for.
    OnTrack,
    /// The month needs more.
    Behind,
    /// Everything is there, or the loan is paid.
    Reached,
    /// It asks for nothing until it is resumed.
    Paused,
}

/// A target in one month.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetStatus {
    /// What this month asks for, in whole units unless less than a unit is left.
    pub monthly: Money,
    /// What is still to assign this month. Zero while it is paused.
    pub more_needed: Money,
    /// What is still to save, or to set aside for a loan. `None` when the target has no end.
    pub to_go: Option<Money>,
    /// The month it is due: for a yearly one, the next time.
    pub due: Option<Month>,
    /// When it is reached if every later month gets what this one got. `None` when the target has
    /// no end, is reached, or got nothing this month.
    pub at_this_pace: Option<Month>,
    pub state: TargetState,
}

impl Target {
    /// The target in `month`, given what the category had and got in it. `owed` matters to a target
    /// that pays off a loan.
    pub fn status(
        self,
        month: Month,
        category: CategoryMonth,
        owed: Owed,
        paused: bool,
    ) -> TargetStatus {
        let due = self.due(month);
        let (monthly, to_go) = match self {
            Self::Monthly { amount } => (amount, None),
            Self::Refill { amount } => ((amount - category.carried).or_zero(), None),
            Self::ByDate { amount, .. } => (
                each_month(amount - category.carried, month, due.unwrap_or(month)),
                Some((amount - category.available).or_zero()),
            ),
            Self::PayOff { by } => (
                each_month(owed.at_start - category.carried, month, by),
                Some((owed.now - category.available.or_zero()).or_zero()),
            ),
        };
        let reached = to_go.is_some_and(Money::is_zero);
        let missing = (monthly - category.assigned).or_zero();
        let missing = to_go.map_or(missing, |to_go| missing.min(to_go));
        let state = if paused {
            TargetState::Paused
        } else if reached {
            TargetState::Reached
        } else if missing.is_positive() {
            TargetState::Behind
        } else {
            TargetState::OnTrack
        };
        TargetStatus {
            monthly,
            more_needed: if paused { Money::ZERO } else { missing },
            to_go,
            due,
            at_this_pace: to_go.and_then(|to_go| at_pace(month, to_go, category.assigned)),
            state,
        }
    }

    /// The month the target is due, seen from `month`. A yearly one moves on by whole years.
    pub fn due(self, month: Month) -> Option<Month> {
        match self {
            Self::Monthly { .. } | Self::Refill { .. } => None,
            Self::PayOff { by } => Some(by),
            Self::ByDate { by, yearly, .. } => {
                let late = month.since(by);
                let years = if yearly && late > 0 {
                    (late + 11) / 12
                } else {
                    0
                };
                Some(by.plus(years * 12))
            }
        }
    }
}

impl TargetStatus {
    /// What `Fund targets` gives this category. A category below zero gets nothing here: covering
    /// what is overspent comes first (D14).
    pub fn to_fund(self, category: CategoryMonth) -> Money {
        if category.available.is_negative() {
            Money::ZERO
        } else {
            self.more_needed
        }
    }
}

/// What to put aside each month, `month` included, to have `left` by the end of `by`. Once the date
/// has passed, all of it.
pub fn each_month(left: Money, month: Month, by: Month) -> Money {
    let left = left.or_zero();
    let months = u32::try_from(by.since(month) + 1).unwrap_or(0).max(1);
    left.div_up(months).round_up_to_unit().min(left)
}

/// The month in which `to_go` is gone when each month after `month` takes `pace` off it.
fn at_pace(month: Month, to_go: Money, pace: Money) -> Option<Month> {
    if !to_go.is_positive() || !pace.is_positive() {
        return None;
    }
    let months = (to_go.milli() - 1) / pace.milli() + 1;
    let end = month.plus(i32::try_from(months).ok()?);
    // `plus` stops at the last month a budget may reach, and that is no answer.
    (i64::from(end.since(month)) == months).then_some(end)
}

/// Shares `ready` over what each target needs, in order, until it runs out. The ones that get
/// nothing are left out.
pub fn fund<C>(needs: impl IntoIterator<Item = (C, Money)>, ready: Money) -> Vec<(C, Money)> {
    let mut left = ready.or_zero();
    let mut funded = Vec::new();
    for (category, need) in needs {
        let amount = need.or_zero().min(left);
        if amount.is_positive() {
            left -= amount;
            funded.push((category, amount));
        }
    }
    funded
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const DECEMBER: &str = "2026-12";

    fn month(text: &str) -> Month {
        text.parse().unwrap()
    }

    fn units(units: i64) -> Money {
        Money::units(units)
    }

    /// A category of the sample: what was assigned in December, and what is available.
    fn holding(assigned: i64, available: i64) -> CategoryMonth {
        CategoryMonth::new(units(available - assigned), units(assigned), Money::ZERO)
    }

    fn goal(amount: i64, by: &str) -> Target {
        Target::ByDate {
            amount: units(amount),
            by: month(by),
            yearly: false,
        }
    }

    fn in_december(target: Target, category: CategoryMonth) -> TargetStatus {
        target.status(month(DECEMBER), category, Owed::default(), false)
    }

    #[test]
    fn the_goals_of_the_sample() {
        // Name, amount, by, assigned, available, a month, more needed: the figures of the mocks.
        let goals = [
            ("Car insurance", 4200, "2027-03", 350, 2450, 525, 175),
            ("Domains", 400, "2027-03", 0, 310, 23, 23),
            ("Eid gifts", 3000, "2027-05", 300, 1500, 300, 0),
            ("Car tax", 960, "2027-05", 80, 560, 80, 0),
            ("Maintenance", 3000, "2027-06", 300, 1200, 300, 0),
            ("Income tax", 7200, "2027-06", 600, 3600, 600, 0),
            ("Home insurance", 1440, "2027-08", 120, 480, 120, 0),
            ("Vacation", 12000, "2027-08", 1000, 6200, 756, 0),
            ("Flights", 6000, "2027-10", 400, 2200, 382, 0),
            ("New laptop", 9200, "2027-11", 400, 2400, 600, 200),
            ("Emergency fund", 30000, "2027-12", 1000, 18000, 1000, 0),
            ("Equipment", 5000, "2028-08", 200, 1100, 196, 0),
            ("New phone", 4500, "2028-09", 150, 1350, 150, 0),
        ];
        for (name, amount, by, assigned, available, monthly, more) in goals {
            let status = in_december(goal(amount, by), holding(assigned, available));
            assert_eq!(status.monthly, units(monthly), "{name}: a month");
            assert_eq!(status.more_needed, units(more), "{name}: more needed");
            let state = if more == 0 {
                TargetState::OnTrack
            } else {
                TargetState::Behind
            };
            assert_eq!(status.state, state, "{name}");
        }
    }

    #[test]
    fn a_loan_paid_off_by_a_date() {
        let owed = Owed {
            at_start: units(15000),
            now: units(15000),
        };
        let target = Target::PayOff {
            by: month("2027-06"),
        };
        let status = target.status(month(DECEMBER), holding(1500, 1500), owed, false);
        assert_eq!(
            (status.monthly, status.more_needed),
            (units(2143), units(643))
        );

        // Paying during the month changes what is owed, and not what the month asks for.
        let paid = CategoryMonth::new(Money::ZERO, units(1500), units(-1500));
        let owed = Owed {
            now: units(13500),
            ..owed
        };
        let status = target.status(month(DECEMBER), paid, owed, false);
        assert_eq!(
            (status.monthly, status.more_needed),
            (units(2143), units(643))
        );
        assert_eq!(status.to_go, Some(units(13500)));

        let owed = Owed {
            at_start: units(1000),
            now: Money::ZERO,
        };
        let paid = CategoryMonth::new(Money::ZERO, units(1000), units(-1000));
        let status = target.status(month(DECEMBER), paid, owed, false);
        assert_eq!(
            (status.state, status.more_needed),
            (TargetState::Reached, Money::ZERO)
        );
    }

    #[test]
    fn changing_a_goal_shows_the_new_amount_before_it_is_saved() {
        let laptop = holding(400, 2400);
        let now = in_december(goal(9200, "2027-11"), laptop);
        assert_eq!(now.to_go, Some(units(6800)));
        assert_eq!(now.at_this_pace, Some(month("2028-05")));
        assert_eq!(
            in_december(goal(9200, "2028-02"), laptop).monthly,
            units(480)
        );
        // A new goal, with nothing assigned yet.
        let new = in_december(goal(3000, "2027-06"), CategoryMonth::default());
        assert_eq!((new.monthly, new.at_this_pace), (units(429), None));
    }

    #[test]
    fn every_month_sets_aside_or_refills() {
        let category = CategoryMonth::new(units(80), units(100), units(-150));
        let aside = in_december(Target::Monthly { amount: units(300) }, category);
        assert_eq!((aside.monthly, aside.more_needed), (units(300), units(200)));
        let refill = in_december(Target::Refill { amount: units(300) }, category);
        assert_eq!(
            (refill.monthly, refill.more_needed),
            (units(220), units(120))
        );
        assert_eq!(
            (refill.to_go, refill.due, refill.at_this_pace),
            (None, None, None)
        );
    }

    #[test]
    fn a_yearly_goal_starts_again_after_its_month() {
        let yearly = Target::ByDate {
            amount: units(1200),
            by: month("2026-03"),
            yearly: true,
        };
        assert_eq!(yearly.due(month("2025-12")), Some(month("2026-03")));
        assert_eq!(yearly.due(month("2026-03")), Some(month("2026-03")));
        assert_eq!(yearly.due(month("2026-04")), Some(month("2027-03")));
        assert_eq!(yearly.due(month("2028-03")), Some(month("2028-03")));
        let status = yearly.status(
            month("2026-04"),
            CategoryMonth::default(),
            Owed::default(),
            false,
        );
        assert_eq!(status.monthly, units(100));
    }

    #[test]
    fn reached_paused_and_late() {
        let reached = in_december(goal(1000, "2027-06"), holding(0, 1000));
        assert_eq!(
            (reached.state, reached.monthly),
            (TargetState::Reached, Money::ZERO)
        );

        let laptop = holding(400, 2400);
        let paused = goal(9200, "2027-11").status(month(DECEMBER), laptop, Owed::default(), true);
        assert_eq!(
            (paused.state, paused.more_needed),
            (TargetState::Paused, Money::ZERO)
        );
        assert_eq!(paused.monthly, units(600));

        // The date has passed: all of it is asked for now.
        let late = in_december(goal(1000, "2026-10"), holding(0, 400));
        assert_eq!(
            (late.state, late.monthly),
            (TargetState::Behind, units(600))
        );
    }

    #[test]
    fn a_category_below_zero_is_covered_before_it_is_funded() {
        let overspent = CategoryMonth::new(Money::ZERO, units(100), units(-150));
        let status = in_december(Target::Monthly { amount: units(300) }, overspent);
        assert_eq!(status.more_needed, units(200));
        assert_eq!(status.to_fund(overspent), Money::ZERO);
    }

    #[test]
    fn funding_goes_in_order_until_the_money_runs_out() {
        let needs = [
            ("a", units(643)),
            ("b", Money::ZERO),
            ("c", units(200)),
            ("d", units(175)),
        ];
        assert_eq!(fund(needs, units(1250)).len(), 3);
        assert_eq!(
            fund(needs, units(700)),
            [("a", units(643)), ("c", units(57))]
        );
        assert_eq!(fund(needs, units(-5)), []);
    }

    proptest! {
        /// Paying what it asks each month reaches the goal in its month, and never overshoots.
        #[test]
        fn the_monthly_amount_reaches_the_goal_on_time(
            amount in 1i64..100_000_000, start in 0i64..100_000_000, months in 0i32..120,
        ) {
            let amount = Money::from_milli(amount);
            let by = month(DECEMBER).plus(months);
            let target = Target::ByDate { amount, by, yearly: false };
            let mut category = CategoryMonth::new(Money::from_milli(start), Money::ZERO, Money::ZERO);
            for at in month(DECEMBER).through(by) {
                let asked = target.status(at, category, Owed::default(), false);
                category = CategoryMonth::new(category.carried, asked.more_needed, Money::ZERO);
                let given = target.status(at, category, Owed::default(), false);
                prop_assert!(given.more_needed.is_zero());
                prop_assert_ne!(given.state, TargetState::Behind);
                if at < by {
                    category = category.into_next();
                }
            }
            prop_assert_eq!(category.available, amount.max(Money::from_milli(start)));
        }

        #[test]
        fn funding_never_gives_more_than_there_is(
            needs in prop::collection::vec(-1000i64..100_000, 0..20), ready in -1000i64..500_000,
        ) {
            let needs: Vec<_> = needs.into_iter().map(Money::from_milli).enumerate().collect();
            let ready = Money::from_milli(ready);
            let funded = fund(needs.iter().copied(), ready);
            let total: Money = funded.iter().map(|&(_, amount)| amount).sum();
            let wanted: Money = needs.iter().map(|&(_, need)| need.or_zero()).sum();
            prop_assert_eq!(total, wanted.min(ready.or_zero()));
        }
    }
}
