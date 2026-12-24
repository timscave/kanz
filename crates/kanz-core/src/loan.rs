//! Loans: the interest of a month, the payments still to make, and what paying more changes.
//!
//! Interest is added on the first of the month, on what is owed then, and payments come after it.
//! Amounts owed are positive here, whatever the sign of the account's balance.

use serde::{Deserialize, Serialize};

use crate::{Money, Month};

/// A year has 12 months and a rate is in hundredths of a percent.
const BASIS_POINT_MONTHS: i64 = 12 * 10_000;

/// The interest of one month on what is owed, to the nearest hundredth of a unit. `rate` is a
/// year's, in basis points: 650 is 6.5%.
pub fn monthly_interest(owed: Money, rate: u32) -> Money {
    owed.or_zero()
        .times_ratio(i64::from(rate), BASIS_POINT_MONTHS)
}

/// One month of a loan still to come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instalment {
    pub month: Month,
    /// Added on the first, before the payment.
    pub interest: Money,
    pub payment: Money,
    /// What is owed after the payment.
    pub owed: Money,
}

/// How a loan ends when the same amount is paid every month.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schedule {
    pub instalments: Vec<Instalment>,
    /// All the interest still to pay.
    pub interest: Money,
}

/// Why a payment does not end a loan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NeverPaidOff {
    /// The payment is no more than the interest of a month, so what is owed never goes down.
    PaymentTooSmall,
    /// It would take more than a hundred years.
    TooLong,
}

/// The longest schedule worked out, in months.
const LONGEST: usize = 1200;

impl Schedule {
    /// The payments still to make on `owed`, the first in `first`.
    ///
    /// `interest_added` says that the interest of the first month is in `owed` already, which is
    /// so when the first payment is still to be made this month.
    pub fn new(
        owed: Money,
        rate: u32,
        payment: Money,
        first: Month,
        interest_added: bool,
    ) -> Result<Self, NeverPaidOff> {
        let mut schedule = Self {
            instalments: Vec::new(),
            interest: Money::ZERO,
        };
        let mut owed = owed.or_zero();
        let mut month = first;
        while owed.is_positive() {
            if schedule.instalments.len() == LONGEST {
                return Err(NeverPaidOff::TooLong);
            }
            let added = interest_added && schedule.instalments.is_empty();
            let interest = if added {
                Money::ZERO
            } else {
                monthly_interest(owed, rate)
            };
            if payment <= interest || !payment.is_positive() {
                return Err(NeverPaidOff::PaymentTooSmall);
            }
            let paid = payment.min(owed + interest);
            owed += interest - paid;
            schedule.interest += interest;
            schedule.instalments.push(Instalment {
                month,
                interest,
                payment: paid,
                owed,
            });
            month = month.next();
        }
        Ok(schedule)
    }

    /// The month of the last payment; `None` when nothing is owed.
    pub fn paid_off(&self) -> Option<Month> {
        self.instalments.last().map(|last| last.month)
    }

    /// What this schedule saves against `other`: the months it ends sooner, and the interest.
    pub fn saves(&self, other: &Self) -> (i32, Money) {
        let sooner = match (self.paid_off(), other.paid_off()) {
            (Some(this), Some(other)) => other.since(this),
            _ => 0,
        };
        (sooner, other.interest - self.interest)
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

    fn cents(cents: i64) -> Money {
        Money::from_milli(cents * 10)
    }

    /// The car loan of the sample, December's payment made.
    fn car_loan(payment: i64) -> Schedule {
        Schedule::new(units(48_500), 650, units(payment), month("2027-01"), false).unwrap()
    }

    #[test]
    fn the_car_loan_of_the_sample() {
        let plan = car_loan(1450);
        assert_eq!(plan.instalments.len(), 38);
        assert_eq!(plan.paid_off(), Some(month("2030-02")));
        assert_eq!(plan.interest, cents(515_348));

        let more = car_loan(1950);
        assert_eq!(more.paid_off(), Some(month("2029-03")));
        assert_eq!(more.saves(&plan), (11, cents(141_795)));
    }

    #[test]
    fn the_interest_already_added_to_the_car_loan() {
        // Backwards from 48 500 after December's payment: the four lines of the mock.
        let mut owed = units(48_500);
        for expected in [26_910, 27_547, 28_179, 28_809] {
            let interest = cents(expected);
            owed += units(1450) - interest;
            assert_eq!(monthly_interest(owed, 650), interest);
        }
    }

    #[test]
    fn a_loan_without_interest() {
        let plan = Schedule::new(units(15_000), 0, units(3000), month("2027-01"), false).unwrap();
        assert_eq!(
            (plan.instalments.len(), plan.paid_off()),
            (5, Some(month("2027-05")))
        );
        assert_eq!(plan.interest, Money::ZERO);
        let plan = Schedule::new(units(100), 0, units(30), month("2027-01"), false).unwrap();
        assert_eq!(plan.instalments.last().unwrap().payment, units(10));
    }

    #[test]
    fn interest_is_not_added_twice_in_the_month_of_the_first_payment() {
        let plan = Schedule::new(units(1000), 1200, units(500), month("2026-12"), true).unwrap();
        let interest: Vec<_> = plan.instalments.iter().map(|one| one.interest).collect();
        assert_eq!(interest, [Money::ZERO, units(5), cents(5)]);
    }

    #[test]
    fn a_payment_that_never_ends_the_loan_is_reported() {
        let first = month("2027-01");
        let end = |owed, rate, payment| {
            Schedule::new(units(owed), rate, payment, first, false).map(|plan| plan.paid_off())
        };
        assert_eq!(
            end(48_500, 650, units(200)),
            Err(NeverPaidOff::PaymentTooSmall)
        );
        assert_eq!(
            end(48_500, 0, Money::ZERO),
            Err(NeverPaidOff::PaymentTooSmall)
        );
        assert_eq!(end(48_500, 0, units(1)), Err(NeverPaidOff::TooLong));
        assert_eq!(end(0, 650, units(200)), Ok(None));
        // The interest of the first month is already there, and the next one is not covered.
        let late = Schedule::new(units(48_500), 650, units(200), first, true);
        assert_eq!(late, Err(NeverPaidOff::PaymentTooSmall));
    }

    proptest! {
        #[test]
        fn a_schedule_ends_at_zero_and_adds_up(
            owed in 0i64..1_000_000_000, rate in 0u32..3000, payment in 1i64..5_000_000,
            interest_added: bool,
        ) {
            let owed = cents(owed);
            let first = month("2027-01");
            if let Ok(plan) = Schedule::new(owed, rate, cents(payment), first, interest_added) {
                let paid: Money = plan.instalments.iter().map(|one| one.payment).sum();
                let interest: Money = plan.instalments.iter().map(|one| one.interest).sum();
                prop_assert_eq!(plan.interest, interest);
                prop_assert_eq!(paid, owed + interest);
                if let Some(last) = plan.instalments.last() {
                    prop_assert_eq!(last.owed, Money::ZERO);
                }
                for pair in plan.instalments.windows(2) {
                    prop_assert!(pair[1].owed < pair[0].owed);
                    prop_assert_eq!(pair[1].month, pair[0].month.next());
                }
            }
        }

        #[test]
        fn paying_more_never_costs_more(
            owed in 1i64..1_000_000, rate in 0u32..3000, payment in 1i64..20_000, more in 1i64..20_000,
        ) {
            let first = month("2027-01");
            let plan = |payment| Schedule::new(units(owed), rate, units(payment), first, false);
            if let Ok(before) = plan(payment) {
                let (sooner, less) = plan(payment + more).unwrap().saves(&before);
                prop_assert!(sooner >= 0);
                prop_assert!(!less.is_negative());
            }
        }
    }
}
