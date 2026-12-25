//! Everything in the budget, to take away: one JSON file, or CSV files in one archive.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};

use kanz_core::{Budget, Counts, Id, Loan, Money, Transaction};
use kanz_ops::reads::Setup;
use kanz_ops::{Code, Problem};
use kanz_store::{TRANSACTION, log, read_transactions};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use zip::write::SimpleFileOptions;

use crate::commands::held;
use crate::{Caller, Commands, Who, problem};

/// How an export is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    #[default]
    Json,
    Csv,
}

/// The whole budget as one file.
pub struct Export {
    pub content: Vec<u8>,
    /// What to call it: `kanz-2026-12-15`.
    pub stem: String,
    pub ending: &'static str,
    /// Its format, in a sentence.
    word: &'static str,
}

/// The CSV files in one archive.
fn archive(files: Vec<(&'static str, Vec<u8>)>) -> zip::result::ZipResult<Vec<u8>> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, content) in files {
        archive.start_file(name, options)?;
        archive.write_all(&content)?;
    }
    Ok(archive.finish()?.into_inner())
}

impl Export {
    /// Notes in the admin log that it was taken out. Call it once it was.
    pub fn log(&self, commands: &Commands, who: Who) -> Result<(), Problem> {
        commands.log_admin(who, &format!("Exported everything as {}", self.word))
    }
}

/// Takes everything out.
pub fn everything(commands: &Commands, format: ExportFormat) -> Result<Export, Problem> {
    let (content, ending, word) = match format {
        ExportFormat::Json => (json(commands)?, "json", "JSON"),
        ExportFormat::Csv => {
            let content = archive(csv(commands)?)
                .map_err(|error| Problem::new(Code::Internal, error.to_string()))?;
            (content, "zip", "CSV")
        }
    };
    Ok(Export {
        content,
        stem: format!("kanz-{}", commands.clock().now().today),
        ending,
        word,
    })
}

struct Everything {
    transactions: Vec<Transaction>,
    changes: Vec<log::ChangeHead>,
}

fn read(commands: &Commands) -> Result<(std::sync::Arc<Budget>, Everything), Problem> {
    let mut everything = Everything {
        transactions: Vec::new(),
        changes: Vec::new(),
    };
    let budget = commands.reading(|reading| {
        everything.transactions = read_transactions(
            reading.sql,
            &format!("SELECT {TRANSACTION} FROM transactions t ORDER BY t.date, t.id"),
            [],
        )
        .map_err(problem)?;
        let listing = log::Listing {
            limit: u32::MAX,
            ..log::Listing::default()
        };
        everything.changes = log::list(reading.sql, &mut held(reading.words), &listing)
            .map_err(problem)?
            .0;
        Ok(commands.budget())
    })?;
    Ok((budget, everything))
}

/// Every record as it is, amounts in thousandths, and the change log.
pub fn json(commands: &Commands) -> Result<Vec<u8>, Problem> {
    let (budget, everything) = read(commands)?;
    let snapshot = budget.snapshot();
    let whole = json!({
        "app": "kanz",
        "app_version": env!("CARGO_PKG_VERSION"),
        "version": snapshot.version,
        "amounts": "thousandths of a unit",
        "settings": snapshot.settings,
        "accounts": snapshot.accounts,
        "groups": snapshot.groups,
        "categories": snapshot.categories,
        "loans": snapshot.loans,
        "targets": snapshot.targets,
        "notes": snapshot.notes,
        "months": snapshot.category_months.iter().map(|(category, month, carried, assigned, activity)| json!({
            "category": category, "month": month, "carried": carried, "assigned": assigned,
            "activity": activity,
        })).collect::<Vec<_>>(),
        "transactions": everything.transactions,
        "changes": everything.changes.iter().map(|one| json!({
            "id": one.id, "at": one.at, "did": one.did, "reason": one.reason, "applied": one.applied,
        })).collect::<Vec<_>>(),
    });
    serde_json::to_vec_pretty(&whole)
        .map_err(|error| Problem::new(Code::Internal, error.to_string()))
}

/// A decimal number any spreadsheet reads.
fn decimal(money: Money) -> String {
    let milli = money.abs().milli();
    let sign = if money.is_negative() { "-" } else { "" };
    let text = format!("{sign}{}.{:03}", milli / 1000, milli % 1000);
    text.strip_suffix('0').map_or(text.clone(), str::to_owned)
}

/// The word a record has on the wire.
fn word(value: &impl serde::Serialize) -> String {
    let value = serde_json::to_value(value).unwrap_or_default();
    value.as_str().unwrap_or_default().to_owned()
}

fn yes(is: bool) -> &'static str {
    if is { "yes" } else { "no" }
}

#[derive(Default)]
struct Table(String);

impl Table {
    fn row<const N: usize>(&mut self, cells: [&str; N]) {
        for (at, cell) in cells.into_iter().enumerate() {
            if at > 0 {
                self.0.push(',');
            }
            // A spreadsheet would run a text that starts like a formula.
            let guard = if cell.starts_with(['=', '+', '@', '\t', '\r'])
                || cell.starts_with('-') && cell.parse::<f64>().is_err()
            {
                "'"
            } else {
                ""
            };
            if guard.is_empty() && !cell.contains([',', '"', '\n', '\r']) {
                self.0.push_str(cell);
            } else {
                let _ = write!(self.0, "\"{guard}{}\"", cell.replace('"', "\"\""));
            }
        }
        self.0.push_str("\r\n");
    }
}

/// The tables, by the names of their files.
pub fn csv(commands: &Commands) -> Result<Vec<(&'static str, Vec<u8>)>, Problem> {
    let (budget, everything) = read(commands)?;
    let snapshot = budget.snapshot();
    let accounts: BTreeMap<Id, &str> = snapshot
        .accounts
        .iter()
        .map(|one| (one.id, one.name.as_str()))
        .collect();
    let groups: BTreeMap<Id, &str> = snapshot
        .groups
        .iter()
        .map(|one| (one.id, one.name.as_str()))
        .collect();
    let categories: BTreeMap<Id, (&str, &str)> = snapshot
        .categories
        .iter()
        .map(|one| {
            let group = groups.get(&one.group).copied().unwrap_or_default();
            (one.id, (group, one.name.as_str()))
        })
        .collect();

    let mut transactions = Table::default();
    transactions.row([
        "transaction",
        "date",
        "account",
        "title",
        "transfer_account",
        "group",
        "category",
        "note",
        "amount",
        "deleted",
    ]);
    for one in &everything.transactions {
        let whole = [kanz_core::Line {
            category: Counts::Uncategorised,
            amount: one.amount,
            memo: String::new(),
        }];
        let lines = if one.lines.is_empty() {
            &whole[..]
        } else {
            &one.lines
        };
        for line in lines {
            let (group, category) = match line.category {
                Counts::ReadyToAssign => ("", "Ready to assign"),
                Counts::Category(id) => categories.get(&id).copied().unwrap_or_default(),
                Counts::Uncategorised => ("", ""),
            };
            transactions.row([
                &one.id.to_string(),
                &one.date.to_string(),
                accounts.get(&one.account).copied().unwrap_or_default(),
                &one.title,
                one.transfer
                    .and_then(|other| accounts.get(&other.account).copied())
                    .unwrap_or_default(),
                group,
                category,
                &line.memo,
                &decimal(line.amount),
                &one.deleted.map(|date| date.to_string()).unwrap_or_default(),
            ]);
        }
    }

    let mut months = Table::default();
    months.row([
        "month",
        "group",
        "category",
        "assigned",
        "activity",
        "available",
    ]);
    for (category, month, carried, assigned, activity) in &snapshot.category_months {
        let (group, name) = categories.get(category).copied().unwrap_or_default();
        months.row([
            &month.to_string(),
            group,
            name,
            &decimal(*assigned),
            &decimal(*activity),
            &decimal(*carried + *assigned + *activity),
        ]);
    }

    let loans: BTreeMap<Id, &Loan> = snapshot
        .loans
        .iter()
        .map(|one| (one.account, one))
        .collect();
    let mut table = Table::default();
    table.row([
        "account",
        "name",
        "kind",
        "in_the_budget",
        "closed",
        "balance",
        "loan",
        "original",
        "rate_a_year",
        "payment",
        "payment_day",
        "paid_from",
        "who",
    ]);
    for one in &snapshot.accounts {
        let loan = loans.get(&one.id);
        let of_loan = |text: fn(&Loan) -> String| loan.map(|loan| text(loan)).unwrap_or_default();
        table.row([
            &one.id.to_string(),
            &one.name,
            &word(&one.kind),
            yes(one.on_budget),
            yes(one.closed),
            &decimal(budget.balance(one.id)),
            &of_loan(|loan| word(&loan.kind)),
            &of_loan(|loan| decimal(loan.original)),
            &of_loan(|loan| format!("{}.{:02}", loan.rate / 100, loan.rate % 100)),
            &of_loan(|loan| decimal(loan.payment)),
            &of_loan(|loan| {
                loan.payment_day
                    .map(|day| day.to_string())
                    .unwrap_or_default()
            }),
            loan.and_then(|loan| Some(categories.get(&loan.category?)?.1))
                .unwrap_or_default(),
            &of_loan(|loan| loan.who.clone()),
        ]);
    }

    // The targets are written in words, as the app has them.
    let setup: Setup = commands
        .call("get_setup", json!({}), Caller::OWNER)
        .and_then(kanz_ops::read_input)?;
    let mut names = Table::default();
    names.row([
        "category",
        "group",
        "name",
        "target",
        "note",
        "pinned",
        "hidden",
        "transactions",
    ]);
    for group in &setup.groups {
        for one in &group.categories {
            names.row([
                &one.id.to_string(),
                &group.name,
                &one.name,
                one.target.as_deref().unwrap_or_default(),
                &one.note,
                yes(one.pinned),
                yes(one.hidden || group.hidden),
                &one.uses.to_string(),
            ]);
        }
    }
    let mut notes = Table::default();
    notes.row(["month", "note"]);
    for one in &snapshot.notes {
        notes.row([&one.month.to_string(), &one.text]);
    }

    let mut changes = Table::default();
    changes.row(["change", "at", "did", "reason", "stands"]);
    for one in &everything.changes {
        changes.row([
            &one.id.to_string(),
            &one.at.to_string(),
            &one.did,
            one.reason.as_deref().unwrap_or_default(),
            yes(one.applied),
        ]);
    }
    Ok(vec![
        ("transactions.csv", transactions.0.into_bytes()),
        ("months.csv", months.0.into_bytes()),
        ("accounts.csv", table.0.into_bytes()),
        ("categories.csv", names.0.into_bytes()),
        ("notes.csv", notes.0.into_bytes()),
        ("changes.csv", changes.0.into_bytes()),
    ])
}
