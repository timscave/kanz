//! `kanz.toml`: the limits of connected apps. An app cannot change them, whatever its token.

use kanz_commands::Limits;
use kanz_core::Format;
use kanz_ops::{AmountInput, Problem};
use serde::Deserialize;

use crate::place::Place;
use crate::stop::failed;

/// What the file is when it is made.
const DEFAULT: &str = "\
# The settings of the Kanz server. It reads them when it starts.

# What a connected app or an assistant may do in one go. The app on this computer has no limits.
# Over one of these, the change has to be made in the app.
[limits]
# The most money one change may move, in units.
amount = 5000
# The most transactions and assignments one change may touch.
lines = 50
changes_an_hour = 120
";

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Settings {
    limits: Written,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Written {
    amount: Option<AmountInput>,
    lines: Option<u32>,
    changes_an_hour: Option<u32>,
}

fn read(text: &str) -> Result<Limits, String> {
    let Written {
        amount,
        lines,
        changes_an_hour,
    } = toml::from_str::<Settings>(text)
        .map_err(|error| error.to_string())?
        .limits;
    let usual = Limits::default();
    let amount = match amount {
        Some(amount) => amount
            .above_zero(Format::default())
            .map_err(|problem| format!("amount: {}", problem.message))?,
        None => usual.amount,
    };
    Ok(Limits {
        amount,
        lines: lines.unwrap_or(usual.lines),
        changes_an_hour: changes_an_hour.unwrap_or(usual.changes_an_hour),
    })
}

/// The limits in effect. Writes the file when there is none, so that there is something to edit.
pub(crate) fn limits(place: &Place) -> Result<Limits, Problem> {
    let path = place.settings();
    if !path.exists() {
        std::fs::write(&path, DEFAULT)
            .map_err(|error| failed(format!("{} cannot be written", path.display()), error))?;
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|error| failed(format!("{} cannot be read", path.display()), error))?;
    read(&text).map_err(|error| {
        Problem::invalid(format!(
            "{} cannot be used. {}",
            path.display(),
            error.trim()
        ))
        .next("Correct it, or delete it to have the usual limits.")
    })
}

#[cfg(test)]
mod tests {
    use kanz_core::Money;

    use super::*;

    #[test]
    fn the_file_it_makes_has_the_usual_limits() {
        assert_eq!(read(DEFAULT).unwrap(), Limits::default());
        assert_eq!(read("").unwrap(), Limits::default());
    }

    #[test]
    fn each_limit_can_be_set_alone() {
        let limits = read("[limits]\namount = 99.5").unwrap();
        assert_eq!(limits.amount, Money::from_milli(99_500));
        assert_eq!(limits.lines, Limits::default().lines);
    }

    #[test]
    fn a_mistake_is_named() {
        assert!(
            read("[limits]\namounts = 5")
                .unwrap_err()
                .contains("amounts")
        );
        assert!(
            read("[limits]\namount = 0")
                .unwrap_err()
                .contains("above zero")
        );
        assert!(read("[limits]\nlines = -1").is_err());
    }
}
