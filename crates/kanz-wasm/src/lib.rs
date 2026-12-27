//! The rules in the page: [`kanz_core`] and [`kanz_ops`], compiled to WebAssembly, on a budget the
//! page holds.
//!
//! The page asks in JSON and is answered in JSON: it writes an [`Ask`] where `kanz_input` says,
//! calls `kanz_call`, and reads the [`Answer`] from there.

use std::cell::RefCell;

use kanz_core::{
    Date, Month, list_day, month_and_year, month_in_year, short_day, short_month,
    short_month_and_year,
};
use kanz_ops::{Amount, AmountInput, Problem};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod at_hand;
mod page;
mod plan;
#[cfg(feature = "stand-in")]
mod stand_in;

pub use page::{Page, Published, Start};
pub use plan::WriteResult;

/// What the page asks.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// The budget to hold, as the server gives it, and its `Kanz-Opened`.
    Load {
        #[serde(default)]
        opened: String,
        start: Box<Start>,
    },
    /// A change from the event stream.
    Event(Published),
    Day {
        today: Date,
    },
    /// A write a person made. It waits, and shows, until the server has answered. `opened` is the
    /// file its form was opened on, when that is not the one that is shown.
    Write {
        key: String,
        #[serde(default)]
        opened: Option<String>,
        call: Call,
    },
    /// The input to send for a write that waits.
    Send {
        key: String,
    },
    /// The server did it, on the file that `opened` names. The patch is left out when it is of more
    /// than one version.
    Answer {
        key: String,
        #[serde(default)]
        opened: String,
        version: u64,
        #[serde(default)]
        patch: Option<Vec<kanz_core::Change>>,
    },
    /// The server refused it.
    Refused {
        key: String,
    },
    /// The input of a call to the server that is no write of the page.
    Real {
        input: Value,
    },
    Read(Call),
    /// What a write would do.
    Preview(Call),
    /// Reads what a person typed as an amount.
    Amount {
        text: String,
    },
    /// Names a day.
    DateText {
        date: Date,
    },
    /// Names a month and the ones beside it. This month when none is given.
    Month {
        #[serde(default)]
        month: Option<Month>,
    },
    /// Names months in a row, for a calendar or a list to choose from. From this month when none is
    /// given.
    Months {
        #[serde(default)]
        from: Option<Month>,
        count: u16,
    },
    /// The whole budget as it is shown.
    Snapshot,
    #[cfg(feature = "stand-in")]
    StandIn(stand_in::Ask),
}

/// An operation and its input.
#[derive(Clone, Debug, Deserialize)]
pub struct Call {
    pub name: String,
    #[serde(default)]
    pub input: Value,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Ok(Value),
    Problem(Problem),
    /// It takes something the page does not have. The server knows.
    Unknown,
}

impl From<Result<Value, Problem>> for Answer {
    fn from(result: Result<Value, Problem>) -> Self {
        match result {
            Ok(value) => Self::Ok(value),
            Err(problem) => Self::Problem(problem),
        }
    }
}

fn value(answer: &impl Serialize) -> Answer {
    serde_json::to_value(answer)
        .map_err(|error| Problem::new(kanz_ops::Code::Internal, error.to_string()))
        .into()
}

#[derive(Default)]
struct State {
    page: Option<Page>,
    #[cfg(feature = "stand-in")]
    server: Option<stand_in::StandIn>,
}

impl State {
    fn answer(&mut self, ask: Ask) -> Answer {
        #[cfg(feature = "stand-in")]
        let ask = match ask {
            Ask::StandIn(ask) => return stand_in::answer(&mut self.server, ask),
            other => other,
        };
        if let Ask::Load { opened, start } = ask {
            let page = match &mut self.page {
                Some(page) => {
                    page.load(*start, opened);
                    page
                }
                none => none.insert(Page::new(*start, opened)),
            };
            return value(&page.status());
        }
        let Some(page) = &mut self.page else {
            return Answer::Problem(Problem::new(
                kanz_ops::Code::Internal,
                "The budget is not loaded yet.",
            ));
        };
        match ask {
            Ask::Event(published) => page.event(published),
            Ask::Day { today } => page.day(today),
            Ask::Write { key, opened, call } => {
                let predicted = page.write(key, call, opened.as_deref());
                return value(&json!({"predicted": predicted, "status": page.status()}));
            }
            Ask::Send { key } => return page.send(&key).into(),
            Ask::Answer {
                key,
                opened,
                version,
                patch,
            } => page.answered(&key, &opened, version, patch),
            Ask::Refused { key } => page.refused(&key),
            Ask::Real { input } => return page.real(input).into(),
            Ask::Read(call) => return page.read(call),
            Ask::Preview(call) => return page.preview(&call),
            Ask::Amount { text } => {
                let format = page.budget().format();
                let read = AmountInput::Text(text).read(format);
                return match read {
                    Ok(money) => value(&Amount::new(money, format)),
                    Err(problem) => Answer::Problem(problem),
                };
            }
            Ask::DateText { date } => {
                return value(&json!({
                    "date": date,
                    "text": list_day(date, page.today()),
                    "short": short_day(date, page.today()),
                    "full": page.budget().format().date(date),
                }));
            }
            Ask::Month { month } => {
                let month = month.unwrap_or_else(|| page.today().month());
                return value(&json!({
                    "month": month,
                    "title": month_and_year(month),
                    "name": month_in_year(month, page.today()),
                    "previous": month.previous(),
                    "next": month.next(),
                }));
            }
            Ask::Months { from, count } => {
                let from = from.unwrap_or_else(|| page.today().month());
                let name = |month: Month| {
                    json!({
                        "month": month,
                        "text": short_month_and_year(month),
                        "name": short_month(month),
                        "year": month.year(),
                        "first": month.number() == 1,
                    })
                };
                let last = from.plus(i32::from(count) - 1);
                return value(&from.through(last).map(name).collect::<Vec<_>>());
            }
            Ask::Snapshot => return value(&page.budget().snapshot()),
            _ => {}
        }
        value(&page.status())
    }
}

/// Answers one question, both in JSON.
fn call(state: &mut State, question: &[u8]) -> Vec<u8> {
    let answer = match serde_json::from_slice(question) {
        Ok(ask) => state.answer(ask),
        Err(error) => Answer::Problem(Problem::invalid(format!("It cannot be read: {error}."))),
    };
    serde_json::to_vec(&answer).unwrap_or_default()
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
    /// What the page writes its question in, and after the call the answer to it.
    static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// The three functions the page calls. They hand out where the buffer is and never read an
/// address, so none of them has an unsafe block: only their names have to be exported.
#[allow(unsafe_code)]
mod exported {
    use super::{BUFFER, STATE, call};

    /// Makes room for a question of this many bytes, and says where to write it.
    // SAFETY: nothing else in the module has this name.
    #[unsafe(no_mangle)]
    pub extern "C" fn kanz_input(length: usize) -> *mut u8 {
        BUFFER.with_borrow_mut(|buffer| {
            buffer.clear();
            buffer.resize(length, 0);
            buffer.as_mut_ptr()
        })
    }

    /// Answers the question in the buffer, and says where the answer is. It stays there until the
    /// next question.
    // SAFETY: nothing else in the module has this name.
    #[unsafe(no_mangle)]
    pub extern "C" fn kanz_call() -> *const u8 {
        BUFFER.with_borrow_mut(|buffer| {
            *buffer = STATE.with_borrow_mut(|state| call(state, buffer));
            buffer.as_ptr()
        })
    }

    /// How many bytes the answer has.
    // SAFETY: nothing else in the module has this name.
    #[unsafe(no_mangle)]
    pub extern "C" fn kanz_length() -> usize {
        BUFFER.with_borrow(Vec::len)
    }
}
