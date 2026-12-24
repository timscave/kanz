//! Plain calendar dates and months. No time of day and no time zone: a transaction happens on a day.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A month of a year, counted so that months compare and subtract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Month(i32);

/// A day of the calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    month: Month,
    day: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

/// A text that is not a date or a month as they are written in the API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotADate(pub String);

impl fmt::Display for NotADate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\" is not a date", self.0)
    }
}

impl std::error::Error for NotADate {}

/// The years a budget may reach. Wide enough for any loan, and every date has four digits.
const YEARS: std::ops::RangeInclusive<i32> = 1900..=2999;

impl Month {
    /// The first and the last month a budget may reach.
    pub const FIRST: Self = Self(*YEARS.start() * 12);
    pub const LAST: Self = Self(*YEARS.end() * 12 + 11);

    /// `month` from 1 to 12.
    pub fn new(year: i32, month: u8) -> Option<Self> {
        (YEARS.contains(&year) && (1..=12).contains(&month))
            .then(|| Self(year * 12 + i32::from(month) - 1))
    }

    pub fn year(self) -> i32 {
        self.0.div_euclid(12)
    }

    /// From 1 to 12.
    pub fn number(self) -> u8 {
        u8::try_from(self.0.rem_euclid(12) + 1).expect("a month of a year")
    }

    /// The month `months` later, or earlier when it is negative. Stays within the years a budget
    /// may reach.
    pub fn plus(self, months: i32) -> Self {
        Self(
            self.0
                .saturating_add(months)
                .clamp(Self::FIRST.0, Self::LAST.0),
        )
    }

    pub fn next(self) -> Self {
        self.plus(1)
    }

    pub fn previous(self) -> Self {
        self.plus(-1)
    }

    /// How many months after `earlier` this one is; negative when it is before.
    pub fn since(self, earlier: Self) -> i32 {
        self.0 - earlier.0
    }

    pub fn days(self) -> u8 {
        match self.number() {
            4 | 6 | 9 | 11 => 30,
            2 if is_leap(self.year()) => 29,
            2 => 28,
            _ => 31,
        }
    }

    pub fn first_day(self) -> Date {
        Date {
            month: self,
            day: 1,
        }
    }

    pub fn last_day(self) -> Date {
        Date {
            month: self,
            day: self.days(),
        }
    }

    /// The given day of this month, or its last day when the month is shorter.
    pub fn day(self, day: u8) -> Date {
        Date {
            month: self,
            day: day.clamp(1, self.days()),
        }
    }

    /// Every month from this one to `last`, both included.
    pub fn through(self, last: Self) -> impl DoubleEndedIterator<Item = Self> + ExactSizeIterator {
        (self.0..last.0 + 1).map(Self)
    }
}

impl Date {
    pub fn new(year: i32, month: u8, day: u8) -> Option<Self> {
        let month = Month::new(year, month)?;
        (1..=month.days())
            .contains(&day)
            .then_some(Self { month, day })
    }

    pub fn month(self) -> Month {
        self.month
    }

    pub fn year(self) -> i32 {
        self.month.year()
    }

    /// The day of the month, from 1.
    pub fn day(self) -> u8 {
        self.day
    }

    /// Days since 1970-01-01.
    pub fn days_since_epoch(self) -> i32 {
        // Howard Hinnant's days_from_civil: years start in March, so a leap day comes last.
        let m = i32::from(self.month.number());
        let y = if m <= 2 { self.year() - 1 } else { self.year() };
        let era = y.div_euclid(400);
        let year_of_era = y.rem_euclid(400);
        let day_of_year = (153 * ((m + 9) % 12) + 2) / 5 + i32::from(self.day) - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * 146_097 + day_of_era - 719_468
    }

    pub fn from_days_since_epoch(days: i32) -> Option<Self> {
        let z = days.checked_add(719_468)?;
        let era = z.div_euclid(146_097);
        let day_of_era = z.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let mp = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = year_of_era + era * 400 + i32::from(month <= 2);
        Self::new(year, u8::try_from(month).ok()?, u8::try_from(day).ok()?)
    }

    /// The date `days` later, or earlier when it is negative; `None` outside the years a budget may
    /// reach.
    pub fn plus_days(self, days: i32) -> Option<Self> {
        Self::from_days_since_epoch(self.days_since_epoch().checked_add(days)?)
    }

    pub fn weekday(self) -> Weekday {
        // 1970-01-01 was a Thursday.
        match (self.days_since_epoch() + 3).rem_euclid(7) {
            0 => Weekday::Monday,
            1 => Weekday::Tuesday,
            2 => Weekday::Wednesday,
            3 => Weekday::Thursday,
            4 => Weekday::Friday,
            5 => Weekday::Saturday,
            _ => Weekday::Sunday,
        }
    }
}

fn is_leap(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// `2026-12`.
impl fmt::Display for Month {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}", self.year(), self.number())
    }
}

/// `2026-12-15`.
impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{:02}", self.month, self.day)
    }
}

/// Digits only, of exactly this length: `+1` and ` 1` are not parts of a date.
fn digits(text: &str, length: usize) -> Option<i32> {
    (text.len() == length && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

fn parse_month(text: &str) -> Option<Month> {
    let (year, month) = text.split_once('-')?;
    Month::new(digits(year, 4)?, u8::try_from(digits(month, 2)?).ok()?)
}

impl FromStr for Month {
    type Err = NotADate;
    fn from_str(text: &str) -> Result<Self, NotADate> {
        parse_month(text).ok_or_else(|| NotADate(text.to_owned()))
    }
}

impl FromStr for Date {
    type Err = NotADate;
    fn from_str(text: &str) -> Result<Self, NotADate> {
        text.rsplit_once('-')
            .and_then(|(month, day)| {
                let month = parse_month(month)?;
                Self::new(
                    month.year(),
                    month.number(),
                    u8::try_from(digits(day, 2)?).ok()?,
                )
            })
            .ok_or_else(|| NotADate(text.to_owned()))
    }
}

macro_rules! as_text {
    ($($kind:ty),*) => {$(
        impl Serialize for $kind {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $kind {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = std::borrow::Cow::<'de, str>::deserialize(deserializer)?;
                text.parse().map_err(serde::de::Error::custom)
            }
        }
    )*};
}
as_text!(Date, Month);

#[cfg(feature = "schema")]
macro_rules! text_schema {
    ($($kind:ty, $name:literal, $pattern:literal, $description:literal;)*) => {$(
        impl schemars::JsonSchema for $kind {
            fn schema_name() -> std::borrow::Cow<'static, str> {
                $name.into()
            }
            fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
                schemars::json_schema!({
                    "type": "string",
                    "pattern": $pattern,
                    "description": $description,
                })
            }
        }
    )*};
}
#[cfg(feature = "schema")]
text_schema! {
    Date, "Date", r"^\d{4}-\d{2}-\d{2}$", "A day, as 2026-12-15.";
    Month, "Month", r"^\d{4}-\d{2}$", "A month, as 2026-12.";
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    pub fn date(text: &str) -> Date {
        text.parse().unwrap()
    }

    #[test]
    fn known_days() {
        assert_eq!(date("1970-01-01").days_since_epoch(), 0);
        assert_eq!(date("2000-03-01").days_since_epoch(), 11_017);
        assert_eq!(date("2026-12-15").weekday(), Weekday::Tuesday);
        assert_eq!(date("2028-02-29").month().days(), 29);
    }

    #[test]
    fn what_is_not_a_date_is_refused() {
        for text in [
            "",
            "2026-13-01",
            "2026-02-29",
            "2026-2-01",
            "2026-12-32",
            "12-15-2026",
            "2026-12",
            "2026-12-+1",
            "2026-12-15T10:00",
            "0000-01-01",
        ] {
            assert!(text.parse::<Date>().is_err(), "{text}");
        }
        for text in ["2026-00", "2026-13", "2026", "26-12", "2026-12-15"] {
            assert!(text.parse::<Month>().is_err(), "{text}");
        }
    }

    #[test]
    fn a_short_month_takes_its_last_day() {
        let february: Month = "2027-02".parse().unwrap();
        assert_eq!(february.day(31), date("2027-02-28"));
    }

    proptest! {
        #[test]
        fn a_day_count_and_a_date_are_the_same(days in -25_000i32..370_000) {
            let there = Date::from_days_since_epoch(days).unwrap();
            prop_assert_eq!(there.days_since_epoch(), days);
            let next = there.plus_days(1).unwrap();
            prop_assert!(next > there);
            prop_assert!(next.day() == there.day() + 1 || (next.day() == 1 && there == there.month().last_day()));
            prop_assert_eq!((there.weekday() as i32 + 1) % 7, next.weekday() as i32);
        }

        #[test]
        fn a_date_reads_back_what_it_writes(days in -25_000i32..370_000) {
            let there = Date::from_days_since_epoch(days).unwrap();
            prop_assert_eq!(there.to_string().parse::<Date>().unwrap(), there);
            prop_assert_eq!(there.month().to_string().parse::<Month>().unwrap(), there.month());
        }

        #[test]
        fn months_add_and_subtract(year in 1950i32..2500, month in 1u8..=12, by in -400i32..400) {
            let from = Month::new(year, month).unwrap();
            prop_assert_eq!(from.plus(by).since(from), by);
            prop_assert_eq!(from.plus(by).plus(-by), from);
        }
    }
}
