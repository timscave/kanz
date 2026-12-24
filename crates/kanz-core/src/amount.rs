//! Reading an amount as a person types it: `45`, `1 234.56`, `120+35.50`, `3*12,50`.

use std::fmt;

use crate::{Money, NumberFormat};

/// Why a text is not an amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AmountError {
    Empty,
    NotAnAmount,
    TooLarge,
    DividedByZero,
}

impl fmt::Display for AmountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "Type an amount",
            Self::NotAnAmount => "That is not an amount. Type a number, or a sum like 120+35.50",
            Self::TooLarge => "That amount is too large",
            Self::DividedByZero => "An amount cannot be divided by zero",
        })
    }
}

impl std::error::Error for AmountError {}

/// Reads an amount or a sum of amounts, rounded to a hundredth.
///
/// `+`, `-`, `*` (`x`, `×`) and `/` (`÷`) work as on paper. Spaces are ignored. Either mark works
/// for the decimals whatever the format, as keyboards differ: a mark followed by exactly three
/// digits separates thousands only when the format uses it for that.
pub fn read_amount(text: &str, numbers: NumberFormat) -> Result<Money, AmountError> {
    let text: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    if text.is_empty() {
        return Err(AmountError::Empty);
    }
    let mut reader = Reader {
        text: &text,
        at: 0,
        numbers,
    };
    let total = reader.sum()?;
    if reader.at != text.len() {
        return Err(AmountError::NotAnAmount);
    }
    let milli = round(total.over, total.under * 10)?
        .checked_mul(10)
        .and_then(|milli| i64::try_from(milli).ok())
        .ok_or(AmountError::TooLarge)?;
    let amount = Money::from_milli(milli);
    if amount.within_limit() {
        Ok(amount)
    } else {
        Err(AmountError::TooLarge)
    }
}

/// An exact fraction, in milliunits, so `10/3*3` is 10.
#[derive(Clone, Copy)]
struct Fraction {
    over: i128,
    under: i128,
}

/// `over / under`, rounded half away from zero.
fn round(over: i128, under: i128) -> Result<i128, AmountError> {
    let half = under / 2;
    let shifted = if over >= 0 {
        over.checked_add(half)
    } else {
        over.checked_sub(half)
    };
    Ok(shifted.ok_or(AmountError::TooLarge)? / under)
}

impl Fraction {
    fn new(over: i128, under: i128) -> Self {
        let divisor = gcd(over.unsigned_abs(), under.unsigned_abs()).max(1);
        let divisor = i128::try_from(divisor).unwrap_or(1);
        Self {
            over: over / divisor,
            under: under / divisor,
        }
    }

    fn add(self, other: Self, sign: i128) -> Option<Self> {
        let over = self
            .over
            .checked_mul(other.under)?
            .checked_add(other.over.checked_mul(self.under)?.checked_mul(sign)?)?;
        Some(Self::new(over, self.under.checked_mul(other.under)?))
    }

    /// Both are in milliunits, so one factor of a thousand goes.
    fn times(self, other: Self) -> Option<Self> {
        let under = self.under.checked_mul(other.under)?.checked_mul(1000)?;
        Some(Self::new(self.over.checked_mul(other.over)?, under))
    }

    fn divided_by(self, other: Self) -> Option<Self> {
        let over = self.over.checked_mul(other.under)?.checked_mul(1000)?;
        let under = self.under.checked_mul(other.over)?;
        Some(if under < 0 {
            Self::new(-over, -under)
        } else {
            Self::new(over, under)
        })
    }
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

struct Reader<'t> {
    text: &'t [char],
    at: usize,
    numbers: NumberFormat,
}

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn sum(&mut self) -> Result<Fraction, AmountError> {
        let mut total = self.product()?;
        while let Some(sign) = self.peek() {
            let sign = match sign {
                '+' => 1,
                '-' | '−' | '–' => -1,
                _ => break,
            };
            self.at += 1;
            let next = self.product()?;
            total = total.add(next, sign).ok_or(AmountError::TooLarge)?;
        }
        Ok(total)
    }

    fn product(&mut self) -> Result<Fraction, AmountError> {
        let mut total = self.signed()?;
        while let Some(operator) = self.peek() {
            match operator {
                '*' | 'x' | 'X' | '×' => {
                    self.at += 1;
                    let next = self.signed()?;
                    total = total.times(next).ok_or(AmountError::TooLarge)?;
                }
                '/' | '÷' => {
                    self.at += 1;
                    let next = self.signed()?;
                    if next.over == 0 {
                        return Err(AmountError::DividedByZero);
                    }
                    total = total.divided_by(next).ok_or(AmountError::TooLarge)?;
                }
                _ => break,
            }
        }
        Ok(total)
    }

    fn signed(&mut self) -> Result<Fraction, AmountError> {
        let negative = match self.peek() {
            Some('-' | '−' | '–') => true,
            Some('+') => false,
            _ => return self.number(),
        };
        self.at += 1;
        let number = self.number()?;
        Ok(if negative {
            Fraction {
                over: -number.over,
                ..number
            }
        } else {
            number
        })
    }

    fn number(&mut self) -> Result<Fraction, AmountError> {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_digit() || c == '.' || c == ',')
        {
            self.at += 1;
        }
        let written = &self.text[start..self.at];
        let marks: Vec<usize> = (0..written.len())
            .filter(|&at| matches!(written[at], '.' | ','))
            .collect();
        // The mark before the decimals, if there is one: the last mark, unless it separates
        // thousands.
        let decimal = marks.last().copied().filter(|&last| {
            let digits_after = written.len() - last - 1;
            let same_before = marks
                .iter()
                .any(|&at| at != last && written[at] == written[last]);
            !same_before
                && !(digits_after == 3 && last > 0 && self.separates_thousands(written[last]))
        });
        let whole = &written[..decimal.unwrap_or(written.len())];
        if !whole_is_well_formed(whole) {
            return Err(AmountError::NotAnAmount);
        }
        let decimals = decimal.map_or(&[][..], |at| &written[at + 1..]);
        let mut digits = whole
            .iter()
            .chain(decimals)
            .filter_map(|c| c.to_digit(10))
            .peekable();
        if digits.peek().is_none() {
            return Err(AmountError::NotAnAmount);
        }
        let mut over: i128 = 0;
        for digit in digits {
            over = over
                .checked_mul(10)
                .and_then(|over| over.checked_add(i128::from(digit)))
                .ok_or(AmountError::TooLarge)?;
        }
        let places = u32::try_from(decimals.len()).map_err(|_| AmountError::TooLarge)?;
        let under = 10i128.checked_pow(places).ok_or(AmountError::TooLarge)?;
        Ok(Fraction::new(
            over.checked_mul(1000).ok_or(AmountError::TooLarge)?,
            under,
        ))
    }

    fn separates_thousands(&self, mark: char) -> bool {
        match self.numbers {
            NumberFormat::CommaDot => mark == ',',
            NumberFormat::DotComma => mark == '.',
            NumberFormat::SpaceDot | NumberFormat::SpaceComma => false,
        }
    }
}

/// Whether the marks left in the whole part cut it in thousands: `1,234,567`, never `12,34`.
fn whole_is_well_formed(whole: &[char]) -> bool {
    let groups: Vec<&[char]> = whole.split(|c| matches!(c, '.' | ',')).collect();
    let marks: Vec<char> = whole
        .iter()
        .copied()
        .filter(|c| matches!(c, '.' | ','))
        .collect();
    marks.windows(2).all(|pair| pair[0] == pair[1])
        && (groups.len() == 1
            || ((1..=3).contains(&groups[0].len())
                && groups[1..].iter().all(|group| group.len() == 3)))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn read(text: &str) -> Result<Money, AmountError> {
        read_amount(text, NumberFormat::SpaceDot)
    }

    #[test]
    fn what_people_type() {
        for (text, milli) in [
            ("45", 45_000),
            ("45.5", 45_500),
            ("45,50", 45_500),
            (".5", 500),
            ("12.", 12_000),
            ("1 234.56", 1_234_560),
            ("1\u{202F}234.56", 1_234_560),
            ("120+35.50", 155_500),
            ("120 + 35,50", 155_500),
            ("-20", -20_000),
            ("−20", -20_000),
            ("100-2*3", 94_000),
            ("3x12.5", 37_500),
            ("10/4", 2_500),
            ("10/3*3", 10_000),
            ("10/3", 3_330),
            ("0.005", 10),
            ("1,234.56", 1_234_560),
            ("1.234.567", 1_234_567_000),
            ("1.234", 1_230),
        ] {
            assert_eq!(read(text), Ok(Money::from_milli(milli)), "{text}");
        }
    }

    #[test]
    fn a_mark_with_three_digits_follows_the_format() {
        let one_thousand = Ok(Money::units(1234));
        assert_eq!(read_amount("1,234", NumberFormat::CommaDot), one_thousand);
        assert_eq!(read_amount("1.234", NumberFormat::DotComma), one_thousand);
        assert_eq!(
            read_amount("1.234", NumberFormat::CommaDot),
            Ok(Money::from_milli(1230))
        );
    }

    #[test]
    fn what_is_not_an_amount() {
        for text in [
            "abc",
            "12+",
            "+",
            "1..2",
            "12,34,56",
            "4 dollars",
            "(1+2)",
            "--5",
            ".",
        ] {
            assert_eq!(read(text), Err(AmountError::NotAnAmount), "{text}");
        }
        assert_eq!(read("  "), Err(AmountError::Empty));
        assert_eq!(read("5/0"), Err(AmountError::DividedByZero));
        assert_eq!(read("9999999999999"), Err(AmountError::TooLarge));
        assert_eq!(read(&"9".repeat(400)), Err(AmountError::TooLarge));
        assert_eq!(
            read(&format!("1.{}", "0".repeat(400))),
            Err(AmountError::TooLarge)
        );
    }

    proptest! {
        #[test]
        fn a_sum_is_the_sum_of_its_parts(parts in prop::collection::vec(0i64..1_000_000_000, 1..8)) {
            let text: Vec<String> =
                parts.iter().map(|cents| format!("{}.{:02}", cents / 100, cents % 100)).collect();
            let total: i64 = parts.iter().sum();
            prop_assert_eq!(read(&text.join("+")), Ok(Money::from_milli(total * 10)));
        }

        #[test]
        fn no_text_makes_it_panic(text in "[-+*/x0-9., ]{0,60}") {
            let _ = read(&text);
        }

        #[test]
        fn nor_any_other_text(text in ".{0,20}") {
            let _ = read(&text);
        }
    }
}
