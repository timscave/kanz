//! Every transaction in short, in memory, so that searching 30 000 of them takes no time. The
//! records themselves stay in the file.

use kanz_core::{Change, Cleared, Counts, Date, Id, Money, READY_TO_ASSIGN, Transaction, fold};
use kanz_store::{Result, TRANSACTION, read_transactions};
use rusqlite::Connection;

/// What a transaction is found by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub date: Date,
    pub id: Id,
    pub account: Id,
    pub payee: Option<Id>,
    /// The account on the other side of a transfer.
    pub transfer: Option<Id>,
    pub amount: Money,
    pub cleared: Cleared,
    pub deleted: bool,
    pub categories: Box<[Id]>,
    /// The memos, folded.
    pub memo: Box<str>,
}

impl Row {
    fn of(transaction: &Transaction) -> Self {
        let mut memo = fold(&transaction.memo);
        for line in transaction
            .lines
            .iter()
            .filter(|line| !line.memo.is_empty())
        {
            memo.push('\n');
            memo.push_str(&fold(&line.memo));
        }
        Self {
            date: transaction.date,
            id: transaction.id,
            account: transaction.account,
            payee: transaction.payee,
            transfer: transaction.transfer.map(|other| other.account),
            amount: transaction.amount,
            cleared: transaction.cleared,
            deleted: transaction.deleted.is_some(),
            categories: transaction
                .lines
                .iter()
                .filter_map(|line| match line.category {
                    Counts::ReadyToAssign => Some(READY_TO_ASSIGN),
                    Counts::Category(id) => Some(id),
                    Counts::Uncategorised => None,
                })
                .collect(),
            memo: memo.into(),
        }
    }
}

/// In the order of their days, and of their numbers in a day.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Register(Vec<Row>);

impl Register {
    pub fn load(sql: &Connection) -> Result<Self> {
        let all = read_transactions(
            sql,
            &format!("SELECT {TRANSACTION} FROM transactions t ORDER BY t.date, t.id"),
            [],
        )?;
        Ok(Self(all.iter().map(Row::of).collect()))
    }

    pub fn newest_first(&self) -> impl Iterator<Item = &Row> {
        self.0.iter().rev()
    }

    fn place(&self, transaction: &Transaction) -> std::result::Result<usize, usize> {
        let key = (transaction.date, transaction.id);
        self.0.binary_search_by_key(&key, |row| (row.date, row.id))
    }

    pub fn apply(&mut self, changes: &[Change]) {
        for change in changes {
            let Change::Transaction(delta) = change else {
                continue;
            };
            if let Some(Ok(at)) = delta.before.as_ref().map(|before| self.place(before)) {
                self.0.remove(at);
            }
            if let Some(after) = &delta.after {
                match self.place(after) {
                    Ok(at) => self.0[at] = Row::of(after),
                    Err(at) => self.0.insert(at, Row::of(after)),
                }
            }
        }
    }
}
