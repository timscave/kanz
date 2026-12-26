//! Amounts on the wire.

use kanz_core::{AmountError, Format, Money, NumberFormat, read_amount};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Number;

use crate::Problem;

/// An amount in a result: exact, and as a person reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Amount {
    /// In thousandths of a unit: 120000 is 120.00.
    pub milli: i64,
    /// Written in the format of the settings.
    pub text: String,
}

impl Amount {
    pub fn new(money: Money, format: Format) -> Self {
        Self {
            milli: money.milli(),
            text: format.money(money),
        }
    }

    pub fn money(&self) -> Money {
        Money::from_milli(self.milli)
    }
}

/// An amount as it is given: a number, or a text that may be a sum.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum AmountInput {
    /// In units: 120.5 is 120.50.
    Number(Number),
    /// As a person types it, a sum included: "120+35.50".
    Text(String),
}

impl From<Money> for AmountInput {
    fn from(money: Money) -> Self {
        if money.milli() % 1000 == 0 {
            return Self::Number((money.milli() / 1000).into());
        }
        let (sign, milli) = (
            if money.is_negative() { "-" } else { "" },
            money.abs().milli(),
        );
        let text = format!("{sign}{}.{:03}", milli / 1000, milli % 1000);
        Self::Number(text.parse().expect("a decimal number"))
    }
}

impl AmountInput {
    /// The same amount as a number, which no format reads otherwise.
    pub fn exact(&self, format: Format) -> Result<Self, Problem> {
        self.read(format).map(Self::from)
    }

    /// The amount, whatever its sign.
    pub fn read(&self, format: Format) -> Result<Money, Problem> {
        let read = match self {
            // The digits as they were sent: a float would round them.
            Self::Number(number) => read_amount(&number.to_string(), NumberFormat::SpaceDot),
            Self::Text(text) => read_amount(text, format.numbers),
        };
        read.map_err(|error| match error {
            AmountError::Empty => Problem::invalid("Enter an amount."),
            AmountError::NotAnAmount => {
                Problem::invalid(format!("\"{}\" is not an amount.", self.shown()))
                    .next("Write it like 120.50, or as a sum like 120+35.50.")
            }
            other => Problem::invalid(format!("{other}.")),
        })
    }

    /// The amount, when it is above zero.
    pub fn above_zero(&self, format: Format) -> Result<Money, Problem> {
        let amount = self.read(format)?;
        if amount.is_positive() {
            Ok(amount)
        } else {
            Err(Problem::invalid("Enter an amount above zero."))
        }
    }

    fn shown(&self) -> String {
        match self {
            Self::Number(number) => number.to_string(),
            Self::Text(text) => text.clone(),
        }
    }
}
