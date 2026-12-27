//! Every operation once. The doors are made from this list, and a test holds it against
//! `docs/parity.json`.

use std::sync::{LazyLock, Mutex};

use kanz_ops::{Context, Definition, Door, Kind, Method, Problem};
use kanz_store::log::Words;
use rusqlite::Connection;
use schemars::Schema;
use serde_json::Value;

use crate::envelope::Envelope;
use crate::register::Register;
use crate::transactions::{FindTransactionsInput, Found, find_transactions};
use crate::{Clock, WriteResult, log};

/// What a read of the file works from: the budget and the file as they were at one version.
pub struct Reading<'a> {
    pub context: Context<'a>,
    pub sql: &'a Connection,
    pub register: &'a Register,
    /// Behind the file or ahead of it: they catch up when a text is looked for.
    pub words: &'a Mutex<Words>,
    pub clock: &'a Clock,
}

/// How an operation is run.
#[derive(Clone, Copy)]
pub enum Run {
    /// From the budget in memory.
    Read(fn(Value, &Context<'_>) -> Result<Value, Problem>),
    /// From the file.
    Look(fn(Value, &Reading<'_>) -> Result<Value, Problem>),
    /// From the change log, with what an undo would do.
    GetChange,
    /// Planned from the budget in memory, then written.
    Write(fn(Value, &Context<'_>) -> Result<kanz_ops::Planned, Problem>),
    Undo,
    Redo,
}

#[derive(Clone, Copy)]
pub struct Operation {
    pub definition: Definition,
    pub run: Run,
}

impl Operation {
    pub fn name(&self) -> &'static str {
        self.definition.name
    }

    pub fn writes(&self) -> bool {
        self.definition.kind != Kind::Read
    }

    /// The schema of what it takes, the envelope of a write included.
    pub fn input_schema(&self) -> Value {
        let mut schema = (self.definition.input)().to_value();
        if self.writes() {
            let envelope = schemars::schema_for!(Envelope).to_value();
            let own = schema
                .as_object_mut()
                .expect("an input is an object")
                .entry("properties")
                .or_insert_with(|| Value::Object(serde_json::Map::new()));
            if let (Some(own), Some(fields)) =
                (own.as_object_mut(), envelope["properties"].as_object())
            {
                own.extend(fields.clone());
            }
        }
        schema
    }

    /// The schema of what it answers.
    pub fn output_schema(&self) -> Value {
        let output = self
            .definition
            .output
            .unwrap_or(|| schemars::schema_for!(WriteResult));
        output().to_value()
    }
}

/// Defines an operation that needs the file.
macro_rules! from_the_file {
    ($name:literal, $method:ident $path:literal, $kind:ident, $run:expr,
     $input:ty $(=> $output:ty)?, $title:literal, $description:literal
     $(, not at $door:ident: $why:literal)*) => {
        Operation {
            definition: Definition {
                name: $name,
                method: Method::$method,
                path: $path,
                kind: Kind::$kind,
                title: $title,
                description: $description,
                not_at: &[$((Door::$door, $why)),*],
                input: || schemars::schema_for!($input),
                output: from_the_file!(@output $($output)?),
            },
            run: $run,
        }
    };
    (@output) => { None };
    (@output $output:ty) => { Some((|| schemars::schema_for!($output)) as fn() -> Schema) };
}

fn answer<T: serde::Serialize>(answer: Result<T, Problem>) -> Result<Value, Problem> {
    serde_json::to_value(answer?)
        .map_err(|error| Problem::new(kanz_ops::Code::Internal, error.to_string()))
}

fn from_the_file() -> Vec<Operation> {
    vec![
        from_the_file!(
            "find_transactions",
            Get "/transactions",
            Read,
            Run::Look(|input, reading| {
                answer(find_transactions(kanz_ops::read_input(input)?, reading))
            }),
            FindTransactionsInput => Found,
            "Find transactions",
            "Transactions, newest first, by text, account, category, dates or state, a page at a \
             time. With how many there are and what they add up to."
        ),
        from_the_file!(
            "list_changes",
            Get "/changes",
            Read,
            Run::Look(|input, reading| {
                answer(log::list_changes(kanz_ops::read_input(input)?, reading))
            }),
            log::ListChangesInput => log::ChangeList,
            "History",
            "Every change to the budget, newest first, with whether it stands or is undone."
        ),
        from_the_file!(
            "get_change",
            Get "/changes/{change}",
            Read,
            Run::GetChange,
            log::GetChangeInput => log::ChangeDetail,
            "One change",
            "What a change did, before and after, and what undoing it would do."
        ),
        from_the_file!(
            "explain",
            Get "/explain",
            Read,
            Run::Look(|input, reading| answer(log::explain(kanz_ops::read_input(input)?, reading))),
            log::ExplainInput => log::Explained,
            "Explain a figure",
            "Breaks a figure into what it is made of: Ready to assign, a category's Available or an \
             account's balance, with the transactions and the changes behind it.",
            not at App: "A screen has the transactions and the changes beside each figure."
        ),
        from_the_file!(
            "undo",
            Post "/undo",
            Write,
            Run::Undo,
            log::UndoInput,
            "Undo",
            "Takes a change back, the latest one when none is named. When later changes depend on \
             it, the refusal lists them: then choose `undo_later` or `balance`. An undo can be \
             redone."
        ),
        from_the_file!(
            "redo",
            Post "/redo",
            Write,
            Run::Redo,
            log::RedoInput,
            "Redo",
            "Puts back a change that was undone, the last one undone when none is named."
        ),
    ]
}

/// Every operation: reads first, then writes.
pub static ALL: LazyLock<Vec<Operation>> = LazyLock::new(|| {
    let reads = kanz_ops::reads::ALL.iter().map(|read| Operation {
        definition: read.definition,
        run: Run::Read(read.answer),
    });
    let writes = kanz_ops::writes::ALL.iter().map(|write| Operation {
        definition: write.definition,
        run: Run::Write(write.plan),
    });
    let (file_reads, file_writes): (Vec<_>, Vec<_>) =
        from_the_file().into_iter().partition(|one| !one.writes());
    reads
        .chain(file_reads)
        .chain(writes)
        .chain(file_writes)
        .collect()
});

pub fn operation(name: &str) -> Option<&'static Operation> {
    ALL.iter().find(|operation| operation.name() == name)
}
