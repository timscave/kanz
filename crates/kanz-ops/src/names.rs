//! Finding a record from what a person types, or from its number.
//!
//! A name is compared without case and accents. One that matches a single record is taken; one that
//! matches several, or nearly matches, comes back with the candidates. A guess is never made.

use kanz_core::{Account, Budget, Category, Group, Id, Payee, READY_TO_ASSIGN, fold};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Candidate, Code, Problem};

/// A record, by its number or its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Named {
    Id(Id),
    Name(String),
}

impl From<Id> for Named {
    fn from(id: Id) -> Self {
        Self::Id(id)
    }
}

impl From<&str> for Named {
    fn from(name: &str) -> Self {
        Self::Name(name.to_owned())
    }
}

/// Where money can be: in a category, or not given a job yet.
#[derive(Clone, Copy, Debug)]
pub enum Place<'a> {
    ReadyToAssign,
    Category(&'a Category),
}

impl Place<'_> {
    pub fn name(&self) -> &str {
        match self {
            Self::ReadyToAssign => "Ready to assign",
            Self::Category(category) => &category.name,
        }
    }

    pub fn id(&self) -> Id {
        match self {
            Self::ReadyToAssign => READY_TO_ASSIGN,
            Self::Category(category) => category.id,
        }
    }
}

/// A record that can be found by name.
struct Entry<'a, T> {
    record: &'a T,
    id: Id,
    name: &'a str,
    within: Option<&'a str>,
    /// Hidden or closed: found only by its whole name.
    away: bool,
}

/// How well a name fits what was typed, best first; `None` when it does not.
pub fn fit(name: &str, typed: &str) -> Option<u8> {
    if name == typed {
        Some(0)
    } else if name.starts_with(typed) {
        Some(1)
    } else if name
        .split([' ', '\'', '-'])
        .any(|word| word.starts_with(typed))
    {
        Some(2)
    } else if name.contains(typed) {
        Some(3)
    } else {
        None
    }
}

/// The least number of letters to change to get from one to the other.
fn distance(from: &str, to: &str) -> usize {
    let to: Vec<char> = to.chars().collect();
    let mut row: Vec<usize> = (0..=to.len()).collect();
    for (i, a) in from.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, &b) in to.iter().enumerate() {
            let change = corner + usize::from(a != b);
            corner = row[j + 1];
            row[j + 1] = change.min(corner + 1).min(row[j] + 1);
        }
    }
    row[to.len()]
}

fn find<'a, T>(what: &str, given: &Named, entries: Vec<Entry<'a, T>>) -> Result<&'a T, Problem> {
    let candidate = |entry: &Entry<'_, T>| Candidate {
        id: entry.id,
        name: entry.name.to_owned(),
        within: entry.within.map(str::to_owned),
    };
    let name = match given {
        Named::Id(id) => {
            return entries
                .iter()
                .find(|entry| entry.id == *id)
                .map(|entry| entry.record)
                .ok_or_else(|| Problem::new(Code::NotFound, format!("There is no {what} {id}.")));
        }
        Named::Name(name) => name,
    };
    let typed = fold(name);
    if typed.is_empty() {
        return Err(Problem::invalid(format!("Name the {what}.")));
    }
    // "Goals: Vacation" says which Vacation.
    let (group, typed) = match typed.split_once(':') {
        Some((group, rest)) if !rest.trim().is_empty() => {
            (Some(group.trim().to_owned()), rest.trim().to_owned())
        }
        _ => (None, typed),
    };
    let mut fits: Vec<(u8, &Entry<'_, T>)> = entries
        .iter()
        .filter(|entry| {
            group
                .as_ref()
                .is_none_or(|group| entry.within.is_some_and(|one| fold(one) == *group))
        })
        .filter_map(|entry| Some((fit(&fold(entry.name), &typed)?, entry)))
        .filter(|(fit, entry)| *fit == 0 || !entry.away)
        .collect();
    // A whole name wins over a part of one, and a visible record over a hidden one of that name.
    if fits.iter().any(|(fit, _)| *fit == 0) {
        fits.retain(|(fit, _)| *fit == 0);
        if fits.iter().any(|(_, entry)| !entry.away) {
            fits.retain(|(_, entry)| !entry.away);
        }
    }
    fits.sort_by_key(|(fit, _)| *fit);
    match fits.as_slice() {
        [(_, only)] => Ok(only.record),
        [] => {
            let mut near: Vec<(usize, &Entry<'_, T>)> = entries
                .iter()
                .filter(|entry| !entry.away)
                .map(|entry| (distance(&typed, &fold(entry.name)), entry))
                .filter(|(far, _)| *far <= typed.chars().count().div_ceil(2))
                .collect();
            near.sort_by_key(|(far, _)| *far);
            near.truncate(3);
            let names: Vec<_> = near.iter().map(|(_, entry)| entry.name).collect();
            let mut problem = Problem::new(
                Code::NotFound,
                format!("There is no {what} called \"{name}\"."),
            );
            if !names.is_empty() {
                problem = problem.next(format!("The closest: {}.", names.join(", ")));
            }
            problem.candidates = near.iter().map(|(_, entry)| candidate(entry)).collect();
            Err(problem)
        }
        several => {
            let mut problem = Problem::new(
                Code::Ambiguous,
                format!("\"{name}\" can be {} {}.", several.len(), plural(what)),
            )
            .next("Say which one, by its name or its number.");
            problem.candidates = several
                .iter()
                .take(10)
                .map(|(_, entry)| candidate(entry))
                .collect();
            Err(problem)
        }
    }
}

fn plural(what: &str) -> String {
    match what.strip_suffix('y') {
        Some(stem) => format!("{stem}ies"),
        None => format!("{what}s"),
    }
}

pub fn category<'a>(budget: &'a Budget, given: &Named) -> Result<&'a Category, Problem> {
    let entries = budget
        .categories()
        .into_iter()
        .map(|category| {
            let group = budget.group(category.group);
            Entry {
                record: category,
                id: category.id,
                name: &category.name,
                within: group.map(|group| group.name.as_str()),
                away: category.hidden || group.is_some_and(|group| group.hidden),
            }
        })
        .collect();
    find("category", given, entries)
}

/// A category, or Ready to assign by its name or as 0.
pub fn place<'a>(budget: &'a Budget, given: &Named) -> Result<Place<'a>, Problem> {
    let ready = match given {
        Named::Id(id) => *id == READY_TO_ASSIGN,
        Named::Name(name) => fold(name).replace('_', " ") == "ready to assign",
    };
    if ready {
        Ok(Place::ReadyToAssign)
    } else {
        category(budget, given).map(Place::Category)
    }
}

pub fn group<'a>(budget: &'a Budget, given: &Named) -> Result<&'a Group, Problem> {
    let entries = budget
        .groups()
        .into_iter()
        .map(|group| Entry {
            record: group,
            id: group.id,
            name: &group.name,
            within: None,
            away: group.hidden,
        })
        .collect();
    find("group", given, entries)
}

pub fn account<'a>(budget: &'a Budget, given: &Named) -> Result<&'a Account, Problem> {
    let entries = budget
        .accounts()
        .into_iter()
        .map(|account| Entry {
            record: account,
            id: account.id,
            name: &account.name,
            within: None,
            away: account.closed,
        })
        .collect();
    find("account", given, entries)
}

/// A payee that is there already.
pub fn payee<'a>(budget: &'a Budget, given: &Named) -> Result<&'a Payee, Problem> {
    let entries = budget
        .payees()
        .map(|payee| Entry {
            record: payee,
            id: payee.id,
            name: &payee.name,
            within: None,
            away: payee.hidden,
        })
        .collect();
    find("payee", given, entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_well_a_name_fits() {
        assert_eq!(fit("car insurance", "car"), Some(1));
        assert_eq!(fit("car insurance", "ins"), Some(2));
        assert_eq!(fit("kids' clothes", "clothes"), Some(2));
        assert_eq!(fit("groceries", "cer"), Some(3));
        assert_eq!(fit("groceries", "grocr"), None);
    }

    #[test]
    fn how_far_two_names_are() {
        assert_eq!(distance("grocries", "groceries"), 1);
        assert_eq!(distance("", "abc"), 3);
        assert_eq!(distance("rent", "rent"), 0);
    }
}
