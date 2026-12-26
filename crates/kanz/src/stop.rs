//! Why a command ended without doing what it was asked, and the exit code that says so.

use kanz_ops::{Code, Problem};

/// The exit codes of `kanz`. 2 is for a command line that cannot be read.
pub(crate) mod exit {
    pub(crate) const REFUSED: u8 = 1;
    pub(crate) const USAGE: u8 = 2;
    pub(crate) const IN_USE: u8 = 3;
    pub(crate) const BOOKS_WRONG: u8 = 4;
}

#[derive(Debug)]
pub(crate) enum Stop {
    /// The budget refused, or something failed.
    Problem(Problem),
    /// A person has to say yes to it first, and what they have to know for that.
    Asks(Box<(Problem, serde_json::Value)>),
    /// Another server has the data directory.
    InUse(String),
    /// The books do not add up: the answer of the check.
    BooksWrong(serde_json::Value),
}

impl Stop {
    pub(crate) fn code(&self) -> u8 {
        match self {
            Self::Problem(problem) if problem.code == Code::InvalidInput => exit::USAGE,
            Self::Problem(_) | Self::Asks(_) => exit::REFUSED,
            Self::InUse(_) => exit::IN_USE,
            Self::BooksWrong(_) => exit::BOOKS_WRONG,
        }
    }
}

impl From<Problem> for Stop {
    fn from(problem: Problem) -> Self {
        Self::Problem(problem)
    }
}

/// A file or the network failed at `what`.
pub(crate) fn failed(what: impl std::fmt::Display, error: impl std::fmt::Display) -> Problem {
    Problem::new(Code::Internal, format!("{what}: {error}."))
}
