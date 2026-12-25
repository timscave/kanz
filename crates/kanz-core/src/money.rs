//! Money: whole milliunits, a thousandth of a currency unit, in an `i64`. Never a float.

use std::fmt;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Neg, Sub, SubAssign};

use serde::{Deserialize, Serialize};

/// An amount of money in milliunits: `Money::from_milli(120_000)` is 120.00.
///
/// The operators check for overflow and panic, in release builds too: a wrong amount must never
/// pass silently. Amounts that come from outside go through [`Money::checked_add`] and
/// [`Money::LIMIT`], so a person cannot reach that panic.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Money(i64);

impl Money {
    pub const ZERO: Self = Self(0);

    /// The largest amount accepted from outside, a thousand billion units. Millions of such amounts
    /// still add up within an `i64`.
    pub const LIMIT: Self = Self(1_000_000_000_000_000);

    pub const fn from_milli(milli: i64) -> Self {
        Self(milli)
    }

    /// Whole units: `Money::units(120)` is 120.00.
    pub const fn units(units: i64) -> Self {
        Self(units * 1000)
    }

    pub const fn milli(self) -> i64 {
        self.0
    }

    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }

    pub const fn is_negative(self) -> bool {
        self.0 < 0
    }

    pub const fn is_positive(self) -> bool {
        self.0 > 0
    }

    pub const fn abs(self) -> Self {
        Self(self.0.abs())
    }

    /// The amount, or zero when it is below zero.
    pub fn or_zero(self) -> Self {
        self.max(Self::ZERO)
    }

    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.0.checked_add(other.0).map(Self)
    }

    /// Whether the amount is one a person may enter.
    pub const fn within_limit(self) -> bool {
        self.0 <= Self::LIMIT.0 && self.0 >= -Self::LIMIT.0
    }

    /// The smallest whole number of units that is at least this amount.
    pub fn round_up_to_unit(self) -> Self {
        Self(div_ceil(self.0, 1000) * 1000)
    }

    /// This amount split over `parts`, rounded up to a milliunit.
    pub fn div_up(self, parts: u32) -> Self {
        Self(div_ceil(self.0, i64::from(parts.max(1))))
    }

    /// `self * numerator / denominator`, rounded half away from zero to a hundredth of a unit.
    pub fn times_ratio(self, numerator: i64, denominator: i64) -> Self {
        assert!(denominator > 0, "a ratio needs a positive denominator");
        let product = i128::from(self.0) * i128::from(numerator);
        let scale = i128::from(denominator) * 10;
        let half = scale / 2;
        let hundredths = if product >= 0 {
            (product + half) / scale
        } else {
            (product - half) / scale
        };
        Self(i64::try_from(hundredths * 10).expect("an amount within an i64"))
    }
}

fn div_ceil(a: i64, b: i64) -> i64 {
    a.div_euclid(b) + i64::from(a.rem_euclid(b) != 0)
}

impl Add for Money {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self(
            self.0
                .checked_add(other.0)
                .expect("an amount within an i64"),
        )
    }
}

impl Sub for Money {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self(
            self.0
                .checked_sub(other.0)
                .expect("an amount within an i64"),
        )
    }
}

impl Neg for Money {
    type Output = Self;
    fn neg(self) -> Self {
        Self(self.0.checked_neg().expect("an amount within an i64"))
    }
}

impl AddAssign for Money {
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}

impl SubAssign for Money {
    fn sub_assign(&mut self, other: Self) {
        *self = *self - other;
    }
}

impl Sum for Money {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        iter.fold(Self::ZERO, Add::add)
    }
}

impl<'a> Sum<&'a Money> for Money {
    fn sum<I: Iterator<Item = &'a Money>>(iter: I) -> Self {
        iter.copied().sum()
    }
}

/// For logs and test failures only. What a person reads comes from [`crate::Format`].
impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let milli = self.0.unsigned_abs();
        write!(f, "{sign}{}.{:03}", milli / 1000, milli % 1000)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn rounding_up_goes_towards_more_money() {
        assert_eq!(Money::from_milli(1).round_up_to_unit(), Money::units(1));
        assert_eq!(Money::units(7).round_up_to_unit(), Money::units(7));
        assert_eq!(
            Money::from_milli(-1500).round_up_to_unit(),
            Money::units(-1)
        );
    }

    #[test]
    fn a_ratio_rounds_to_a_hundredth_away_from_zero() {
        // 0.5 % of 1.00 is half a hundredth.
        assert_eq!(Money::units(1).times_ratio(5, 1000), Money::from_milli(10));
        assert_eq!(
            Money::units(-1).times_ratio(5, 1000),
            Money::from_milli(-10)
        );
        assert_eq!(Money::units(1).times_ratio(4, 1000), Money::ZERO);
    }

    #[test]
    #[should_panic(expected = "an amount within an i64")]
    fn a_sum_that_does_not_fit_never_wraps() {
        let _ = Money::from_milli(i64::MAX) + Money::from_milli(1);
    }

    proptest! {
        #[test]
        fn parts_rounded_up_cover_the_whole(milli in 0..Money::LIMIT.milli(), parts in 1u32..600) {
            let whole = Money::from_milli(milli);
            let part = whole.div_up(parts);
            prop_assert!(part.milli() * i64::from(parts) >= milli);
            prop_assert!((part.milli() - 1) * i64::from(parts) < milli);
        }
    }
}
