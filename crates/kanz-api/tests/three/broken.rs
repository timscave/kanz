//! Each rule of `docs/architecture/sync.md` that can be left out is left out once, to see that a run
//! notices. The runs were found with `KANZ_WITHOUT`, and made as short as they can be.

use kanz_store::Rule;

/// A rule that a run goes without.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Without {
    /// R12: a change is on the disk before it is sent, and before anybody is told that it waits. Without
    /// it, a machine that is killed knows nothing of what waited.
    Queueing,
    /// R13: a change is sent with its key.
    Key,
    /// One that the product can leave out by itself.
    Of(Rule),
}

const ALL: [Without; 7] = [
    Without::Queueing,
    Without::Key,
    Without::Of(Rule::ComparedAgain),
    Without::Of(Rule::NextVersion),
    Without::Of(Rule::WhenItWasMade),
    Without::Of(Rule::WhatWasSent),
    Without::Of(Rule::LostNumbers),
];

impl Without {
    pub fn of_the_product(self) -> Option<Rule> {
        match self {
            Self::Of(rule) => Some(rule),
            Self::Queueing | Self::Key => None,
        }
    }
}

/// The one that `KANZ_WITHOUT` names.
pub fn without() -> Option<Without> {
    let name = std::env::var("KANZ_WITHOUT").ok()?;
    let is_it = |one: &&Without| {
        format!("{one:?}") == name
            || one
                .of_the_product()
                .is_some_and(|rule| format!("{rule:?}") == name)
    };
    let one = ALL.iter().find(is_it).copied();
    Some(one.unwrap_or_else(|| panic!("no rule {name}, only {ALL:?}")))
}
