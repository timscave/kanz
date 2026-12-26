//! `kanz check`: works everything out again and compares.

use std::collections::BTreeMap;

use kanz_core::{Budget, Change, Id, Snapshot, Transaction, work_out};

use crate::records::{self, TRANSACTION};
use crate::whole::unreadable;
use crate::{Result, Store, log};

/// What a check found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Each in a sentence. None when everything adds up.
    pub problems: Vec<String>,
    pub transactions: usize,
    pub months: usize,
    /// How many times a change was applied, undone or redone.
    pub applications: usize,
}

impl Store {
    /// Replays the change log from the start and compares it with every record and every total,
    /// then checks what the log cannot say: the file itself and the two sides of each transfer.
    pub fn check(&self) -> Result<Report> {
        let mut report = Report::default();
        let sql = &self.connection;
        for (pragma, fine) in [("integrity_check", Some("ok")), ("foreign_key_check", None)] {
            let mut statement = sql.prepare(&format!("PRAGMA {pragma}"))?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let line = row
                    .get_ref(0)?
                    .as_str()
                    .unwrap_or("a broken reference")
                    .to_owned();
                if let Some(code) = unanswered(&line) {
                    let why = rusqlite::ffi::Error::new(code);
                    return Err(rusqlite::Error::SqliteFailure(why, Some(line)).into());
                }
                if Some(line.as_str()) != fine {
                    report.problems.push(format!("The file: {line}."));
                }
            }
        }

        // Without one, two histories could not be compared (R6).
        let mut unstamped = sql.prepare("SELECT version FROM applications WHERE stamp = ''")?;
        let mut rows = unstamped.query([])?;
        while let Some(row) = rows.next()? {
            let version: i64 = row.get(0)?;
            report
                .problems
                .push(format!("Version {version} has no stamp."));
        }

        for version in unreadable(sql)? {
            report
                .problems
                .push(format!("Version {version} of the history cannot be read."));
        }

        let mut budget = Budget::default();
        let mut replayed: BTreeMap<Id, Transaction> = BTreeMap::new();
        let mut broken = None;
        let replay = log::applications(sql, |application| {
            report.applications += 1;
            for change in &application.changes {
                if let Change::Transaction(delta) = change
                    && replayed.get(&change.id()) != delta.before.as_ref()
                {
                    broken.get_or_insert(format!(
                        "Version {} did not find transaction {} as the log left it.",
                        application.version,
                        change.id()
                    ));
                }
                if let Change::Transaction(delta) = change {
                    match &delta.after {
                        Some(after) => replayed.insert(change.id(), after.clone()),
                        None => replayed.remove(&change.id()),
                    };
                }
            }
            if broken.is_none()
                && let Err(error) = budget.replay(&application.changes)
            {
                broken = Some(format!(
                    "Version {} does not replay: {error}.",
                    application.version
                ));
            }
            budget.version = application.version;
            Ok(())
        });
        match replay {
            // There is nothing to compare the rest with.
            Err(error) if error.is_damage() => {
                report.problems.push(format!(
                    "The history cannot be read after version {}.",
                    budget.version
                ));
                return Ok(report);
            }
            replay => replay?,
        }
        report.problems.extend(broken);

        // The records and the totals in the file, against those of the log.
        let kept = Budget::from(records::load(sql)?);
        let differ = differences(&kept, &budget);
        let kept = kept.snapshot();
        report
            .problems
            .extend(differ.map(|what| format!("The {what} are not what the log says.")));

        let stored = records::read_transactions(
            sql,
            &format!("SELECT {TRANSACTION} FROM transactions t ORDER BY t.id"),
            [],
        )?;
        report.transactions = stored.len();
        report.months = kept.months.len();
        let stored: BTreeMap<Id, Transaction> = stored
            .into_iter()
            .map(|transaction| (transaction.id, transaction))
            .collect();
        if stored != replayed {
            let odd = stored
                .keys()
                .chain(replayed.keys())
                .find(|id| stored.get(id) != replayed.get(id))
                .copied()
                .unwrap_or_default();
            report
                .problems
                .push(format!("Transaction {odd} is not what the log says."));
        }

        // The months once more, from nothing but the transactions and what was assigned.
        let live = || {
            stored
                .values()
                .filter(|transaction| transaction.deleted.is_none())
        };
        let lines = live().flat_map(|one| {
            one.lines
                .iter()
                .map(|line| (one.date.month(), line.category, line.amount))
        });
        let assigned = kept
            .category_months
            .iter()
            .map(|&(category, month, _, assigned, _)| (month, category, assigned));
        let truth = work_out(lines, assigned);
        for month in truth
            .flows
            .keys()
            .chain(kept.months.iter().map(|(month, _)| month))
        {
            for category in &kept.categories {
                if budget.category_month(category.id, *month) != truth.category(*month, category.id)
                {
                    report.problems.push(format!(
                        "{} in {month} is not what its transactions add up to.",
                        category.name
                    ));
                }
            }
            if budget.ready_to_assign(*month) != truth.ready_to_assign(*month) {
                report
                    .problems
                    .push(format!("Ready to assign in {month} does not add up."));
            }
            let identity = budget.identity(*month);
            if !identity.holds() {
                report.problems.push(format!(
                    "The accounts and the budget differ by {:?} at the end of {month}.",
                    identity.difference()
                ));
            }
        }

        for transaction in live() {
            let Some(transfer) = transaction.transfer else {
                continue;
            };
            let linked = stored.get(&transfer.transaction).is_some_and(|other| {
                other.deleted.is_none()
                    && other.account == transfer.account
                    && other.date == transaction.date
                    && other.amount == -transaction.amount
                    && other.transfer.is_some_and(|back| {
                        back.transaction == transaction.id && back.account == transaction.account
                    })
            });
            if !linked {
                report.problems.push(format!(
                    "Transfer {} does not match its other side.",
                    transaction.id
                ));
            }
        }
        report.problems.dedup();
        Ok(report)
    }
}

/// What is not the same in two states of a budget. **This is the one list of what counts**: everything
/// but what [`Snapshot::facts`] leaves out.
pub(crate) fn differences(
    one: &Budget,
    other: &Budget,
) -> impl Iterator<Item = &'static str> + use<> {
    let [one, other] = [one, other].map(|budget| budget.snapshot().facts());
    macro_rules! differ {
        ($($field:ident $what:literal),* $(,)?) => {{
            // A field that is new in the budget has to be named here.
            let Snapshot { $($field),* } = &one;
            [$(($field != &other.$field, $what)),*]
        }};
    }
    let all = differ!(
        version "versions",
        settings "settings",
        accounts "accounts",
        groups "groups",
        categories "categories",
        loans "loans",
        targets "targets",
        notes "notes",
        category_months "kept totals of the categories",
        months "kept totals of the months",
        account_months "kept totals of the accounts",
        balances "balances",
        needs_category "transactions that need a category",
        last_uses "suggestions",
        uses "counts of what names an account or a category",
    );
    all.into_iter()
        .filter_map(|(differs, what)| differs.then_some(what))
}

/// Why a page could not be read, when that is no fault of what is in it. SQLite has it in the words of a
/// check, among what is wrong with the file.
fn unanswered(line: &str) -> Option<i32> {
    let (_, code) = line.split_once("unable to get the page. error code=")?;
    let code = code.trim_end().parse().ok()?;
    (code & 0xff != rusqlite::ffi::SQLITE_CORRUPT).then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StoreError;

    #[test]
    fn a_page_that_the_disk_does_not_give_is_no_damage() {
        let says = |code| format!("Tree 3 page 7: unable to get the page. error code={code}");
        let read_failed = rusqlite::ffi::SQLITE_IOERR_READ;
        assert_eq!(unanswered(&says(read_failed)), Some(read_failed));
        let why = rusqlite::ffi::Error::new(read_failed);
        let why = StoreError::from(rusqlite::Error::SqliteFailure(why, None));
        assert!(!why.is_damage());
        assert_eq!(unanswered(&says(rusqlite::ffi::SQLITE_CORRUPT)), None);
        assert_eq!(
            unanswered("Tree 3 page 7: btreeInitPage() returns error code 11"),
            None
        );
    }
}
