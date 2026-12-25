//! The transactions of the file, for the operations that ask for some.

use kanz_core::{Id, Transaction};
use kanz_ops::{Ledger, Problem, Which};
use kanz_store::{TRANSACTION, log, read_transactions, transaction};
use rusqlite::{Connection, params};

use crate::problem;

pub struct SqlLedger<'a>(pub &'a Connection);

/// The most a list inside another result has.
const LATEST: u32 = 200;

impl Ledger for SqlLedger<'_> {
    fn transaction(&self, id: Id) -> Result<Option<Transaction>, Problem> {
        transaction(self.0, id).map_err(problem)
    }

    fn select(&self, which: Which) -> Result<Option<Vec<Transaction>>, Problem> {
        let some = |rest: &str, params: &[&dyn rusqlite::ToSql]| {
            read_transactions(
                self.0,
                &format!("SELECT {TRANSACTION} FROM transactions t {rest}"),
                params,
            )
        };
        let found = match which {
            Which::Naming(id) => some(
                "WHERE t.id IN (
                     SELECT id FROM transactions WHERE account_id = ?1
                         OR transfer_account_id = ?1
                     UNION SELECT transaction_id FROM transaction_lines WHERE category_id = ?1)
                 ORDER BY t.date DESC, t.id DESC",
                params![id],
            ),
            Which::InCategory(category, month) => some(
                "WHERE t.id IN (SELECT transaction_id FROM transaction_lines
                     WHERE category_id = ?1 AND date BETWEEN ?2 AND ?3)
                 ORDER BY t.date DESC, t.id DESC LIMIT ?4",
                params![
                    category,
                    month.first_day().to_string(),
                    month.last_day().to_string(),
                    LATEST
                ],
            ),
            Which::InAccount(account) => some(
                "WHERE t.account_id = ?1 AND t.deleted IS NULL
                 ORDER BY t.date DESC, t.id DESC LIMIT ?2",
                params![account, LATEST],
            ),
            Which::AddedInterest(account, month) => some(
                "WHERE t.account_id = ?1 AND t.deleted IS NULL AND t.date > ?2
                     AND t.kind = 'interest'
                 ORDER BY t.date DESC, t.id DESC",
                params![account, month.last_day().to_string()],
            )
            .and_then(|found| {
                let mut untouched = Vec::new();
                for one in found {
                    if log::added_by_itself(self.0, one.id)?.as_ref() == Some(&one) {
                        untouched.push(one);
                    }
                }
                Ok(untouched)
            }),
        };
        found.map(Some).map_err(problem)
    }
}
