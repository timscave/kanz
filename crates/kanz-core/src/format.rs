//! How amounts and dates are written for a person: one formatter for the server's sentences and for
//! the page. The page runs this same code.

use serde::{Deserialize, Serialize};

use crate::{Date, Money, Month};

/// U+202F, a narrow space that a line never breaks at.
const NARROW_SPACE: char = '\u{202F}';
/// U+2212, the minus sign: as wide as a digit, where a hyphen is not.
const MINUS: char = '\u{2212}';

/// How numbers are written, named by an example.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum NumberFormat {
    /// 1 234.56
    #[default]
    #[serde(rename = "1 234.56")]
    SpaceDot,
    /// 1 234,56
    #[serde(rename = "1 234,56")]
    SpaceComma,
    /// 1,234.56
    #[serde(rename = "1,234.56")]
    CommaDot,
    /// 1.234,56
    #[serde(rename = "1.234,56")]
    DotComma,
}

/// How a full date is written, named by an example.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum DateFormat {
    /// 15 Dec 2026
    #[default]
    #[serde(rename = "15 Dec 2026")]
    DayMonthName,
    /// 15/12/2026
    #[serde(rename = "15/12/2026")]
    DayMonthYear,
    /// 12/15/2026
    #[serde(rename = "12/15/2026")]
    MonthDayYear,
    /// 2026-12-15
    #[serde(rename = "2026-12-15")]
    YearMonthDay,
}

/// The formats a person chose in Settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Format {
    pub numbers: NumberFormat,
    pub dates: DateFormat,
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

impl NumberFormat {
    pub const ALL: [Self; 4] = [
        Self::SpaceDot,
        Self::SpaceComma,
        Self::CommaDot,
        Self::DotComma,
    ];

    /// The mark between thousands, and the one before the decimals.
    fn marks(self) -> (char, char) {
        match self {
            Self::SpaceDot => (NARROW_SPACE, '.'),
            Self::SpaceComma => (NARROW_SPACE, ','),
            Self::CommaDot => (',', '.'),
            Self::DotComma => ('.', ','),
        }
    }
}

impl DateFormat {
    pub const ALL: [Self; 4] = [
        Self::DayMonthName,
        Self::DayMonthYear,
        Self::MonthDayYear,
        Self::YearMonthDay,
    ];
}

impl Format {
    /// `1 234.56`, with two decimals and no currency. Half a hundredth rounds away from zero.
    pub fn money(self, amount: Money) -> String {
        let (thousands, decimal) = self.numbers.marks();
        let hundredths = (amount.milli().unsigned_abs() + 5) / 10;
        let units = (hundredths / 100).to_string();
        let mut out = String::with_capacity(units.len() * 2 + 6);
        if amount.is_negative() && hundredths != 0 {
            out.push(MINUS);
        }
        for (index, digit) in units.char_indices() {
            if index > 0 && (units.len() - index).is_multiple_of(3) {
                out.push(thousands);
            }
            out.push(digit);
        }
        let rest = hundredths % 100;
        out.push(decimal);
        out.push(char::from(
            b'0' + u8::try_from(rest / 10).expect("one digit"),
        ));
        out.push(char::from(
            b'0' + u8::try_from(rest % 10).expect("one digit"),
        ));
        out
    }

    /// A full date: `15 Dec 2026`.
    pub fn date(self, date: Date) -> String {
        let (year, month, day) = (date.year(), date.month().number(), date.day());
        match self.dates {
            DateFormat::DayMonthName => format!("{day} {} {year}", short_month(date.month())),
            DateFormat::DayMonthYear => format!("{day:02}/{month:02}/{year}"),
            DateFormat::MonthDayYear => format!("{month:02}/{day:02}/{year}"),
            DateFormat::YearMonthDay => date.to_string(),
        }
    }
}

/// A rate kept in hundredths of a percent: `6.5%`.
pub fn percent(basis_points: i64) -> String {
    let sign = if basis_points < 0 { "\u{2212}" } else { "" };
    let all = basis_points.unsigned_abs();
    let decimals = format!("{:02}", all % 100);
    let decimals = decimals.trim_end_matches('0');
    if decimals.is_empty() {
        format!("{sign}{}%", all / 100)
    } else {
        format!("{sign}{}.{decimals}%", all / 100)
    }
}

/// `December`.
pub fn month_name(month: Month) -> &'static str {
    MONTHS[usize::from(month.number() - 1)]
}

/// `Dec`.
pub fn short_month(month: Month) -> &'static str {
    &month_name(month)[..3]
}

/// `December 2026`.
pub fn month_and_year(month: Month) -> String {
    format!("{} {}", month_name(month), month.year())
}

/// `Dec 2026`.
pub fn short_month_and_year(month: Month) -> String {
    format!("{} {}", short_month(month), month.year())
}

/// `15 Dec`.
pub fn day_and_month(date: Date) -> String {
    format!("{} {}", date.day(), short_month(date.month()))
}

/// `5 Dec`, and the year when it is not the one of today: `5 Dec 2025`.
pub fn short_day(date: Date, today: Date) -> String {
    if date.year() == today.year() {
        day_and_month(date)
    } else {
        format!("{} {}", day_and_month(date), date.year())
    }
}

/// A day of the month as it is said: `1st`, `5th`, `22nd`.
pub fn ordinal(day: u8) -> String {
    let end = match (day % 10, day % 100) {
        (1, teen) if teen != 11 => "st",
        (2, teen) if teen != 12 => "nd",
        (3, teen) if teen != 13 => "rd",
        _ => "th",
    };
    format!("{day}{end}")
}

/// `Tuesday 15 December`.
pub fn long_day(date: Date) -> String {
    let weekday = WEEKDAYS[date.weekday() as usize];
    format!("{weekday} {} {}", date.day(), month_name(date.month()))
}

/// `December`, and `December 2025` when it is of another year than today.
pub fn month_in_year(month: Month, today: Date) -> String {
    if month.year() == today.year() {
        month_name(month).to_owned()
    } else {
        month_and_year(month)
    }
}

/// The day of a line under a heading that names the month: `Today`, `Yesterday` or `Sun 13`.
pub fn month_day(date: Date, today: Date) -> String {
    match today.days_since_epoch() - date.days_since_epoch() {
        0 => "Today".to_owned(),
        1 => "Yesterday".to_owned(),
        _ => {
            let weekday = &WEEKDAYS[date.weekday() as usize][..3];
            format!("{weekday} {}", date.day())
        }
    }
}

/// The day of a line in a list, as a person says it: `Today`, `Yesterday`, `Sun 13` within the
/// month of today, `Sun 13 Dec` in another month and `Sun 13 Dec 2025` in another year.
pub fn list_day(date: Date, today: Date) -> String {
    let days = today.days_since_epoch() - date.days_since_epoch();
    if (0..=1).contains(&days) || date.month() == today.month() {
        return month_day(date, today);
    }
    let weekday = &WEEKDAYS[date.weekday() as usize][..3];
    let day = day_and_month(date);
    if date.year() == today.year() {
        format!("{weekday} {day}")
    } else {
        format!("{weekday} {day} {}", date.year())
    }
}

/// The day of a change in History: `Today`, `Yesterday`, `Sun 13 Dec`, and the year when it is
/// another one.
pub fn history_day(date: Date, today: Date) -> String {
    let days = today.days_since_epoch() - date.days_since_epoch();
    if (0..=1).contains(&days) {
        return list_day(date, today);
    }
    let weekday = &WEEKDAYS[date.weekday() as usize][..3];
    let day = day_and_month(date);
    if date.year() == today.year() {
        format!("{weekday} {day}")
    } else {
        format!("{weekday} {day} {}", date.year())
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::read_amount;

    fn date(text: &str) -> Date {
        text.parse().unwrap()
    }

    #[test]
    fn an_amount_in_each_format() {
        let amount = Money::from_milli(-1_234_560);
        let texts = NumberFormat::ALL.map(|numbers| {
            Format {
                numbers,
                ..Format::default()
            }
            .money(amount)
        });
        assert_eq!(
            texts,
            [
                "−1\u{202F}234.56",
                "−1\u{202F}234,56",
                "−1,234.56",
                "−1.234,56"
            ]
        );
        let format = Format::default();
        assert_eq!(format.money(Money::ZERO), "0.00");
        assert_eq!(
            format.money(Money::units(1_000_000)),
            "1\u{202F}000\u{202F}000.00"
        );
        assert_eq!(format.money(Money::from_milli(5)), "0.01");
        // Less than half a hundredth is nothing, and nothing has no sign.
        assert_eq!(format.money(Money::from_milli(-4)), "0.00");
    }

    #[test]
    fn dates_as_the_mocks_write_them() {
        let day = date("2026-12-15");
        let texts = DateFormat::ALL.map(|dates| {
            Format {
                dates,
                ..Format::default()
            }
            .date(day)
        });
        assert_eq!(
            texts,
            ["15 Dec 2026", "15/12/2026", "12/15/2026", "2026-12-15"]
        );
        assert_eq!(long_day(day), "Tuesday 15 December");
        assert_eq!(month_and_year(day.month()), "December 2026");
        assert_eq!(month_in_year(day.month(), day), "December");
        assert_eq!(
            month_in_year(date("2025-12-31").month(), day),
            "December 2025"
        );
        assert_eq!(month_day(date("2026-12-14"), day), "Yesterday");
        assert_eq!(month_day(date("2025-12-31"), day), "Wed 31");
        assert_eq!(list_day(day, day), "Today");
        assert_eq!(list_day(date("2026-12-14"), day), "Yesterday");
        assert_eq!(list_day(date("2026-12-13"), day), "Sun 13");
        assert_eq!(list_day(date("2026-11-30"), day), "Mon 30 Nov");
        assert_eq!(list_day(date("2025-12-31"), day), "Wed 31 Dec 2025");
        assert_eq!(list_day(date("2026-12-16"), day), "Wed 16");
        assert_eq!(short_day(date("2026-11-05"), day), "5 Nov");
        assert_eq!(short_day(date("2025-11-05"), day), "5 Nov 2025");
    }

    #[test]
    fn a_day_of_the_month_as_it_is_said() {
        let said = [1, 2, 3, 4, 11, 12, 13, 21, 22, 23, 30, 31].map(ordinal);
        assert_eq!(
            said.join(" "),
            "1st 2nd 3rd 4th 11th 12th 13th 21st 22nd 23rd 30th 31st"
        );
    }

    #[test]
    fn a_rate_has_no_idle_zeros() {
        assert_eq!(
            [percent(650), percent(600), percent(625), percent(5)],
            ["6.5%", "6%", "6.25%", "0.05%"]
        );
    }

    proptest! {
        /// In every format, what is written reads back as the same amount.
        #[test]
        fn an_amount_reads_back(
            hundredths in -100_000_000_000_000i64..=100_000_000_000_000,
            numbers in proptest::sample::select(NumberFormat::ALL.to_vec()),
        ) {
            let amount = Money::from_milli(hundredths * 10);
            let format = Format { numbers, ..Format::default() };
            prop_assert_eq!(read_amount(&format.money(amount), numbers), Ok(amount));
        }
    }
}
