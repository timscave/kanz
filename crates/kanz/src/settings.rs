//! `kanz.toml`: the limits of scripts and of the assistant. No operation changes them, whoever asks.

use kanz_commands::{Limit, Limits};
use kanz_core::Format;
use kanz_ops::{AmountInput, Problem};
use serde::Deserialize;

use crate::place::Place;
use crate::stop::failed;

/// What the file is when it is made.
const DEFAULT: &str = "\
# The settings of the Kanz server. It reads them when it starts.

# What a script with a token of its own may do in one go. The app on this computer has no limits.
# Over one of these, the change has to be made in the app.
[limits]
# The most money one change may move, in units.
amount = 5000
# The most transactions and assignments one change may touch.
lines = 50
changes_an_hour = 120

# The assistant on this computer, which connects with `kanz mcp`, has no limits: every change it makes
# can be undone. To set one, take away the # in front of it.
[assistant]
# amount = 5000
# lines = 50
# changes_an_hour = 120
";

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Settings {
    limits: Written,
    assistant: Written,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Written {
    amount: Option<AmountInput>,
    lines: Option<u32>,
    changes_an_hour: Option<u32>,
}

impl Written {
    /// The limits of a section, with the usual ones for what it leaves out.
    fn over(self, section: &str, usual: Limit) -> Result<Limit, String> {
        let amount = self.amount.map(|amount| {
            amount
                .above_zero(Format::default())
                .map_err(|problem| format!("[{section}] amount: {}", problem.message))
        });
        Ok(Limit {
            amount: amount.transpose()?.or(usual.amount),
            lines: self.lines.or(usual.lines),
            changes_an_hour: self.changes_an_hour.or(usual.changes_an_hour),
        })
    }
}

fn read(text: &str) -> Result<Limits, String> {
    let written: Settings = toml::from_str(text).map_err(|error| error.to_string())?;
    let usual = Limits::default();
    Ok(Limits {
        scripts: written.limits.over("limits", usual.scripts)?,
        assistant: written.assistant.over("assistant", usual.assistant)?,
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
        let usual = Limits::default();
        let limits = read("[limits]\namount = 99.5").unwrap();
        assert_eq!(limits.scripts.amount, Some(Money::from_milli(99_500)));
        assert_eq!(limits.scripts.lines, usual.scripts.lines);
        let limits = read("[assistant]\nlines = 7").unwrap();
        assert_eq!(limits.scripts, usual.scripts);
        assert_eq!(limits.assistant.lines, Some(7));
        assert_eq!(limits.assistant.amount, None);
    }

    /// The file as 0.1.0 and 0.2.0 made it.
    #[test]
    fn a_file_from_before_holds_for_scripts_and_the_assistant_has_none() {
        let before = "[limits]\namount = 300\nlines = 5\nchanges_an_hour = 10\n";
        let limits = read(before).unwrap();
        let held = Limit {
            amount: Some(Money::units(300)),
            lines: Some(5),
            changes_an_hour: Some(10),
        };
        assert_eq!(limits.scripts, held);
        assert_eq!(limits.assistant, Limit::default());
    }

    #[test]
    fn the_limits_that_are_written_out_for_the_assistant_can_be_used() {
        let set = DEFAULT
            .replace("# amount", "amount")
            .replace("# lines", "lines")
            .replace("# changes_an_hour", "changes_an_hour");
        let limits = read(&set).unwrap();
        assert_eq!(limits.assistant, Limits::default().scripts);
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
