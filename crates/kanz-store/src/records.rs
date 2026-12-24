//! The records and the kept totals, in and out of their tables.

use kanz_core::{
    AccountMonth, Balance, Budget, Change, Entity, Id, LastUse, Line, Money, MonthFlow, Snapshot,
    Touched, Transaction, Transfer, fold, from_number, to_number,
};
use rusqlite::types::{Value as Sql, ValueRef};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::{Result, StoreError};

/// How a field is kept. Everything else in a record is a whole number or a text.
#[derive(Clone, Copy, PartialEq)]
enum Kept {
    Plain,
    /// As 0 or 1.
    Flag,
}
use Kept::{Flag, Plain};

/// The table of a kind of record: its key, then each field with its column.
struct Table {
    name: &'static str,
    key: &'static [&'static str],
    columns: &'static [(&'static str, &'static str, Kept)],
}

/// Every kind but transactions, which have their lines in a table of their own.
fn table(entity: Entity) -> Option<Table> {
    Some(match entity {
        Entity::Settings => Table {
            name: "settings",
            key: &["id"],
            columns: &[
                ("id", "id", Plain),
                ("currency", "currency", Plain),
                ("numbers", "numbers", Plain),
                ("dates", "dates", Plain),
                ("week_starts", "week_starts", Plain),
                ("began", "began", Plain),
            ],
        },
        Entity::Account => Table {
            name: "accounts",
            key: &["id"],
            columns: &[
                ("id", "id", Plain),
                ("name", "name", Plain),
                ("kind", "kind", Plain),
                ("on_budget", "on_budget", Flag),
                ("position", "position", Plain),
                ("closed", "closed", Flag),
                ("reconciled", "reconciled", Plain),
            ],
        },
        Entity::Group => Table {
            name: "category_groups",
            key: &["id"],
            columns: &[
                ("id", "id", Plain),
                ("name", "name", Plain),
                ("colour", "colour", Plain),
                ("position", "position", Plain),
                ("hidden", "hidden", Flag),
            ],
        },
        Entity::Category => Table {
            name: "categories",
            key: &["id"],
            columns: &[
                ("id", "id", Plain),
                ("group", "group_id", Plain),
                ("name", "name", Plain),
                ("position", "position", Plain),
                ("hidden", "hidden", Flag),
                ("pinned", "pinned", Plain),
                ("note", "note", Plain),
            ],
        },
        Entity::Payee => Table {
            name: "payees",
            key: &["id"],
            columns: &[
                ("id", "id", Plain),
                ("name", "name", Plain),
                ("hidden", "hidden", Flag),
            ],
        },
        Entity::Loan => Table {
            name: "loans",
            key: &["account_id"],
            columns: &[
                ("account", "account_id", Plain),
                ("kind", "kind", Plain),
                ("original", "original", Plain),
                ("rate", "rate", Plain),
                ("payment", "payment", Plain),
                ("payment_day", "payment_day", Plain),
                ("category", "category_id", Plain),
                ("who", "who", Plain),
                ("interest_through", "interest_through", Plain),
            ],
        },
        Entity::Target => Table {
            name: "targets",
            key: &["category_id"],
            columns: &[
                ("category", "category_id", Plain),
                ("kind", "kind", Plain),
                ("amount", "amount", Plain),
                ("by", "by_month", Plain),
                ("yearly", "yearly", Flag),
                ("loan", "loan_id", Plain),
                ("paused", "paused", Flag),
                ("since", "since", Plain),
            ],
        },
        Entity::Assignment => Table {
            name: "assignments",
            key: &["category_id", "month"],
            columns: &[
                ("category", "category_id", Plain),
                ("month", "month", Plain),
                ("amount", "amount", Plain),
            ],
        },
        Entity::Note => Table {
            name: "notes",
            key: &["month"],
            columns: &[("month", "month", Plain), ("text", "text", Plain)],
        },
        Entity::Transaction => return None,
    })
}

fn to_sql(value: Option<&Value>) -> Result<Sql> {
    Ok(match value {
        None | Some(Value::Null) => Sql::Null,
        Some(Value::Bool(flag)) => Sql::Integer(i64::from(*flag)),
        Some(Value::String(text)) => Sql::Text(text.clone()),
        Some(Value::Number(number)) if number.is_i64() => {
            Sql::Integer(number.as_i64().unwrap_or_default())
        }
        Some(other) => return Err(StoreError::Unreadable(format!("a field with {other}"))),
    })
}

fn object<T: Serialize>(record: &T) -> Result<Map<String, Value>> {
    match serde_json::to_value(record)? {
        Value::Object(fields) => Ok(fields),
        other => Err(StoreError::Unreadable(format!("a record that is {other}"))),
    }
}

impl Table {
    fn read<T: DeserializeOwned>(&self, connection: &Connection) -> Result<Vec<T>> {
        let columns: Vec<_> = self.columns.iter().map(|&(_, column, _)| column).collect();
        let mut statement = connection.prepare_cached(&format!(
            "SELECT {} FROM {} ORDER BY {}",
            columns.join(", "),
            self.name,
            self.key.join(", "),
        ))?;
        let mut rows = statement.query([])?;
        let mut records = Vec::new();
        while let Some(row) = rows.next()? {
            let mut fields = Map::new();
            for (index, &(field, _, kept)) in self.columns.iter().enumerate() {
                let value = match row.get_ref(index)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(number) if kept == Flag => Value::Bool(number != 0),
                    ValueRef::Integer(number) => Value::from(number),
                    ValueRef::Text(text) => Value::from(String::from_utf8_lossy(text)),
                    _ => {
                        return Err(StoreError::Unreadable(format!(
                            "neither a number nor a text in {}.{field}",
                            self.name
                        )));
                    }
                };
                fields.insert(field.to_owned(), value);
            }
            records.push(serde_json::from_value(Value::Object(fields))?);
        }
        Ok(records)
    }

    fn write(&self, connection: &Connection, mut fields: Map<String, Value>) -> Result<()> {
        // The record of settings has no number of its own.
        fields.entry("id").or_insert(Value::from(1));
        let columns: Vec<_> = self.columns.iter().map(|&(_, column, _)| column).collect();
        let marks: Vec<_> = (1..=columns.len())
            .map(|index| format!("?{index}"))
            .collect();
        let updates: Vec<_> = columns
            .iter()
            .filter(|column| !self.key.contains(column))
            .map(|column| format!("{column} = excluded.{column}"))
            .collect();
        let values: Vec<Sql> = self
            .columns
            .iter()
            .map(|&(field, _, _)| to_sql(fields.get(field)))
            .collect::<Result<_>>()?;
        connection
            .prepare_cached(&format!(
                "INSERT INTO {} ({}) VALUES ({}) ON CONFLICT ({}) DO UPDATE SET {}",
                self.name,
                columns.join(", "),
                marks.join(", "),
                self.key.join(", "),
                updates.join(", "),
            ))?
            .execute(rusqlite::params_from_iter(values))?;
        Ok(())
    }

    fn delete(&self, connection: &Connection, mut fields: Map<String, Value>) -> Result<()> {
        fields.entry("id").or_insert(Value::from(1));
        let mut keys = Vec::new();
        let mut values = Vec::new();
        for (index, &key) in self.key.iter().enumerate() {
            let field = self.columns.iter().find(|&&(_, column, _)| column == key);
            keys.push(format!("{key} = ?{}", index + 1));
            values.push(to_sql(field.and_then(|&(field, _, _)| fields.get(field)))?);
        }
        connection
            .prepare_cached(&format!(
                "DELETE FROM {} WHERE {}",
                self.name,
                keys.join(" AND ")
            ))?
            .execute(rusqlite::params_from_iter(values))?;
        Ok(())
    }
}

/// Writes the new state of one record.
pub fn write(connection: &Connection, change: &Change) -> Result<()> {
    macro_rules! plain {
        ($delta:expr) => {{
            let table = table(change.entity()).expect("a kind with one table");
            match (&$delta.after, &$delta.before) {
                (Some(after), _) => table.write(connection, object(after)?),
                (None, Some(before)) => table.delete(connection, object(before)?),
                (None, None) => Ok(()),
            }
        }};
    }
    match change {
        Change::Settings(delta) => plain!(delta),
        Change::Account(delta) => plain!(delta),
        Change::Group(delta) => plain!(delta),
        Change::Category(delta) => plain!(delta),
        Change::Payee(delta) => plain!(delta),
        Change::Loan(delta) => plain!(delta),
        Change::Target(delta) => plain!(delta),
        Change::Assignment(delta) => plain!(delta),
        Change::Note(delta) => plain!(delta),
        Change::Transaction(delta) => match (&delta.after, &delta.before) {
            (Some(after), before) => write_transaction(connection, after, before.as_ref()),
            (None, Some(before)) => {
                connection
                    .prepare_cached("DELETE FROM transaction_lines WHERE transaction_id = ?1")?
                    .execute([before.id])?;
                connection
                    .prepare_cached("DELETE FROM transactions WHERE id = ?1")?
                    .execute([before.id])?;
                Ok(())
            }
            (None, None) => Ok(()),
        },
    }
}

/// An enum of the core as the word it is written with.
fn word<T: Serialize>(value: &T) -> Result<String> {
    match serde_json::to_value(value)? {
        Value::String(word) => Ok(word),
        other => Err(StoreError::Unreadable(format!("no word for {other}"))),
    }
}

fn read_word<T: DeserializeOwned>(word: String) -> Result<T> {
    Ok(serde_json::from_value(Value::String(word))?)
}

fn read_text<T: std::str::FromStr>(text: &str) -> Result<T>
where
    T::Err: std::fmt::Display,
{
    text.parse()
        .map_err(|error: T::Err| StoreError::Unreadable(error.to_string()))
}

fn write_transaction(
    connection: &Connection,
    transaction: &Transaction,
    before: Option<&Transaction>,
) -> Result<()> {
    let memos: Vec<&str> = std::iter::once(transaction.memo.as_str())
        .chain(transaction.lines.iter().map(|line| line.memo.as_str()))
        .filter(|memo| !memo.is_empty())
        .collect();
    let search = (!memos.is_empty()).then(|| fold(&memos.join(" ")));
    connection
        .prepare_cached(
            "INSERT INTO transactions (id, date, account_id, payee_id, memo, amount, cleared, kind,
                 transfer_id, transfer_account_id, deleted, search)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT (id) DO UPDATE SET date = excluded.date, account_id = excluded.account_id,
                 payee_id = excluded.payee_id, memo = excluded.memo, amount = excluded.amount,
                 cleared = excluded.cleared, kind = excluded.kind,
                 transfer_id = excluded.transfer_id,
                 transfer_account_id = excluded.transfer_account_id, deleted = excluded.deleted,
                 search = excluded.search",
        )?
        .execute(params![
            transaction.id,
            transaction.date.to_string(),
            transaction.account,
            transaction.payee,
            transaction.memo,
            transaction.amount.milli(),
            word(&transaction.cleared)?,
            word(&transaction.kind)?,
            transaction.transfer.map(|other| other.transaction),
            transaction.transfer.map(|other| other.account),
            transaction.deleted.map(|date| date.to_string()),
            search,
        ])?;
    let same_lines = before.is_some_and(|before| {
        before.lines == transaction.lines
            && before.date == transaction.date
            && before.deleted.is_some() == transaction.deleted.is_some()
    });
    if same_lines {
        return Ok(());
    }
    if before.is_some() {
        connection
            .prepare_cached("DELETE FROM transaction_lines WHERE transaction_id = ?1")?
            .execute([transaction.id])?;
    }
    let date = transaction
        .deleted
        .is_none()
        .then(|| transaction.date.to_string());
    let mut insert = connection.prepare_cached(
        "INSERT INTO transaction_lines (transaction_id, position, category_id, amount, memo, date)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for (position, line) in transaction.lines.iter().enumerate() {
        insert.execute(params![
            transaction.id,
            i64::try_from(position).unwrap_or(i64::MAX),
            to_number(line.category),
            line.amount.milli(),
            line.memo,
            date,
        ])?;
    }
    Ok(())
}

/// The columns [`read_transaction`] expects, of a table called `t`.
pub const TRANSACTION: &str = "t.id, t.date, t.account_id, t.payee_id, t.memo, t.amount, t.cleared,
     t.kind, t.transfer_id, t.transfer_account_id, t.deleted";

/// A transaction from a row of [`TRANSACTION`], with its lines.
pub fn read_transaction(connection: &Connection, row: &Row<'_>) -> Result<Transaction> {
    let id: Id = row.get(0)?;
    let transfer: (Option<Id>, Option<Id>) = (row.get(8)?, row.get(9)?);
    let mut lines = connection.prepare_cached(
        "SELECT category_id, amount, memo FROM transaction_lines WHERE transaction_id = ?1
         ORDER BY position",
    )?;
    let lines = lines
        .query_map([id], |row| {
            Ok(Line {
                category: from_number(row.get(0)?),
                amount: Money::from_milli(row.get(1)?),
                memo: row.get(2)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(Transaction {
        id,
        date: read_text(row.get_ref(1)?.as_str().unwrap_or_default())?,
        account: row.get(2)?,
        payee: row.get(3)?,
        memo: row.get(4)?,
        amount: Money::from_milli(row.get(5)?),
        cleared: read_word(row.get(6)?)?,
        kind: read_word(row.get(7)?)?,
        transfer: match transfer {
            (Some(transaction), Some(account)) => Some(Transfer {
                transaction,
                account,
            }),
            _ => None,
        },
        deleted: row
            .get::<_, Option<String>>(10)?
            .map(|date| read_text(&date))
            .transpose()?,
        lines,
    })
}

/// Transactions from a query that selects [`TRANSACTION`].
pub fn read_transactions(
    connection: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<Transaction>> {
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query(params)?;
    let mut transactions = Vec::new();
    while let Some(row) = rows.next()? {
        transactions.push(read_transaction(connection, row)?);
    }
    Ok(transactions)
}

pub fn transaction(connection: &Connection, id: Id) -> Result<Option<Transaction>> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT {TRANSACTION} FROM transactions t WHERE t.id = ?1"
    ))?;
    let mut rows = statement.query([id])?;
    rows.next()?
        .map(|row| read_transaction(connection, row))
        .transpose()
}

/// Writes the kept totals that changed.
pub fn write_totals(connection: &Connection, budget: &Budget, touched: &Touched) -> Result<()> {
    for &(category, month) in &touched.category_months {
        match budget.kept(category, month) {
            Some(cell) => connection
                .prepare_cached(
                    "INSERT OR REPLACE INTO category_months VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )?
                .execute(params![
                    category,
                    month.to_string(),
                    cell.carried.milli(),
                    cell.assigned.milli(),
                    cell.activity.milli(),
                    cell.available.milli(),
                ])?,
            None => connection
                .prepare_cached(
                    "DELETE FROM category_months WHERE category_id = ?1 AND month = ?2",
                )?
                .execute(params![category, month.to_string()])?,
        };
    }
    for &month in &touched.months {
        let flow = budget.flow(month);
        if flow == MonthFlow::default() {
            connection
                .prepare_cached("DELETE FROM months WHERE month = ?1")?
                .execute([month.to_string()])?;
        } else {
            connection
                .prepare_cached("INSERT OR REPLACE INTO months VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?
                .execute(params![
                    month.to_string(),
                    flow.income.milli(),
                    flow.assigned.milli(),
                    flow.activity.milli(),
                    flow.overspent.milli(),
                    flow.uncategorised.milli(),
                ])?;
        }
    }
    for &(account, month) in &touched.account_months {
        let through = budget.account_month(account, month);
        if through == AccountMonth::default() {
            connection
                .prepare_cached("DELETE FROM account_months WHERE account_id = ?1 AND month = ?2")?
                .execute(params![account, month.to_string()])?;
        } else {
            connection
                .prepare_cached("INSERT OR REPLACE INTO account_months VALUES (?1, ?2, ?3, ?4)")?
                .execute(params![
                    account,
                    month.to_string(),
                    through.money_in.milli(),
                    through.money_out.milli(),
                ])?;
        }
    }
    for &account in &touched.balances {
        let balance = budget.balance(account);
        if balance == Balance::default() {
            connection
                .prepare_cached("DELETE FROM balances WHERE account_id = ?1")?
                .execute([account])?;
        } else {
            connection
                .prepare_cached("INSERT OR REPLACE INTO balances VALUES (?1, ?2, ?3, ?4, ?5)")?
                .execute(params![
                    account,
                    balance.working.milli(),
                    balance.cleared.milli(),
                    balance.uncleared,
                    balance.to_reconcile,
                ])?;
        }
    }
    Ok(())
}

/// Reads the whole budget but its transactions.
pub fn load(connection: &Connection) -> Result<Snapshot> {
    fn all<T: DeserializeOwned>(connection: &Connection, entity: Entity) -> Result<Vec<T>> {
        table(entity)
            .expect("a kind with one table")
            .read(connection)
    }
    let money = |row: &Row<'_>, index: usize| row.get(index).map(Money::from_milli);
    let version: Option<i64> = connection
        .query_row("SELECT max(version) FROM applications", [], |row| {
            row.get(0)
        })
        .optional()?
        .flatten();

    let mut category_months = Vec::new();
    let mut statement = connection
        .prepare("SELECT category_id, month, carried, assigned, activity FROM category_months")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let month = read_text(row.get_ref(1)?.as_str().unwrap_or_default())?;
        category_months.push((
            row.get(0)?,
            month,
            money(row, 2)?,
            money(row, 3)?,
            money(row, 4)?,
        ));
    }

    let mut months = Vec::new();
    let mut statement = connection.prepare(
        "SELECT month, income, assigned, activity, overspent, uncategorised FROM months",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        months.push((
            read_text(row.get_ref(0)?.as_str().unwrap_or_default())?,
            MonthFlow {
                income: money(row, 1)?,
                assigned: money(row, 2)?,
                activity: money(row, 3)?,
                overspent: money(row, 4)?,
                uncategorised: money(row, 5)?,
            },
        ));
    }

    let mut account_months = Vec::new();
    let mut statement =
        connection.prepare("SELECT account_id, month, money_in, money_out FROM account_months")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        account_months.push((
            row.get(0)?,
            read_text(row.get_ref(1)?.as_str().unwrap_or_default())?,
            AccountMonth {
                money_in: money(row, 2)?,
                money_out: money(row, 3)?,
            },
        ));
    }

    let balances = connection
        .prepare("SELECT account_id, working, cleared, uncleared, to_reconcile FROM balances")?
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                Balance {
                    working: money(row, 1)?,
                    cleared: money(row, 2)?,
                    uncleared: row.get(3)?,
                    to_reconcile: row.get(4)?,
                },
            ))
        })?
        .collect::<Result<_, _>>()?;

    let payees: Vec<kanz_core::Payee> = all(connection, Entity::Payee)?;
    Ok(Snapshot {
        version: version
            .and_then(|version| u64::try_from(version).ok())
            .unwrap_or(0),
        settings: all(connection, Entity::Settings)?.pop(),
        accounts: all(connection, Entity::Account)?,
        groups: all(connection, Entity::Group)?,
        categories: all(connection, Entity::Category)?,
        loans: all(connection, Entity::Loan)?,
        targets: all(connection, Entity::Target)?,
        notes: all(connection, Entity::Note)?,
        category_months,
        months,
        account_months,
        balances,
        needs_category: read_transactions(
            connection,
            &format!(
                "SELECT DISTINCT {TRANSACTION} FROM transaction_lines l
                 JOIN transactions t ON t.id = l.transaction_id
                 WHERE l.category_id IS NULL AND l.date IS NOT NULL ORDER BY t.id"
            ),
            [],
        )?,
        last_uses: last_uses(connection, &payees)?,
        payees,
        uses: connection
            .prepare(
                "SELECT account_id, count(*) FROM transactions GROUP BY account_id
                 UNION ALL
                 SELECT payee_id, count(*) FROM transactions WHERE payee_id IS NOT NULL
                 GROUP BY payee_id
                 UNION ALL
                 SELECT category_id, count(*) FROM transaction_lines WHERE category_id > 0
                 GROUP BY category_id",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?,
    })
}

/// The last transaction of each payee that has one category.
fn last_uses(connection: &Connection, payees: &[kanz_core::Payee]) -> Result<Vec<(Id, LastUse)>> {
    let mut latest = connection.prepare(
        "SELECT t.date, t.id, max(l.category_id) FROM transactions t
         JOIN transaction_lines l ON l.transaction_id = t.id
         WHERE t.payee_id = ?1 AND t.deleted IS NULL
         GROUP BY t.date, t.id HAVING count(*) = 1 AND max(l.category_id) IS NOT NULL
         ORDER BY t.date DESC, t.id DESC LIMIT 1",
    )?;
    let mut uses = Vec::new();
    for payee in payees {
        let last = latest
            .query_row([payee.id], |row| {
                Ok((row.get::<_, String>(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()?;
        if let Some((date, transaction, category)) = last {
            uses.push((
                payee.id,
                LastUse {
                    date: read_text(&date)?,
                    transaction,
                    category,
                },
            ));
        }
    }
    Ok(uses)
}
