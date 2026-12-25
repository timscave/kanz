//! What is about the file and who may connect: taking everything out, checking the books, backups,
//! the connected apps. It is no change to the budget, so it is not in History and cannot be undone.
//! The owner may do it, and the assistant on the owner's computer what is at its door. A script
//! never. The routes under `/v1/admin`, the MCP tools and the admin commands are made from [`ADMIN`].

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::sync::LazyLock;

use kanz_core::{Date, Format, Id, history_day};
use kanz_ops::{Amount, Code, Definition, Door, Kind, Method, Problem};
use kanz_store::{Connected, admin_log, connections, file_version};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::export::{self, ExportFormat};
use crate::{Commands, Limit, Who, backups, new_token, problem, token_hash};

/// How a log line about a check starts, which is also how the last one is found.
const CHECKED: &str = "Checked the books";

/// The folder of the exports, beside the budget.
const EXPORTS: &str = "exports";

pub struct Admin {
    pub definition: Definition,
    pub run: fn(Value, &Commands, Who) -> Result<Value, Problem>,
}

impl Admin {
    pub fn name(&self) -> &'static str {
        self.definition.name
    }

    pub fn input_schema(&self) -> Value {
        (self.definition.input)().to_value()
    }

    /// The schema of what it answers.
    pub fn output_schema(&self) -> Value {
        let output = self.definition.output;
        output.map_or(Value::Null, |output| output().to_value())
    }
}

/// One of [`ADMIN`], by its name.
pub fn admin(name: &str) -> Option<&'static Admin> {
    ADMIN.iter().find(|one| one.name() == name)
}

/// A moment, as a sentence has it: "today at 09:12", "yesterday at 19:30", "2 Dec at 08:00".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Moment {
    /// Seconds since 1970.
    pub at: i64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Connection {
    pub id: Id,
    pub name: String,
    /// `mcp` for an assistant, `token` for a script.
    pub kind: String,
    pub created: Moment,
    pub last_used: Option<Moment>,
    /// When it was cut off. It cannot come back: connect it again.
    pub revoked: Option<Moment>,
}

/// What an app may do in one go. What is null has no limit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LimitsView {
    /// The most money one change may move.
    pub amount: Option<Amount>,
    /// The most transactions and assignments one change may touch.
    pub lines: Option<u32>,
    pub changes_an_hour: Option<u32>,
}

impl LimitsView {
    fn new(limit: Limit, format: Format) -> Self {
        Self {
            amount: limit.amount.map(|amount| Amount::new(amount, format)),
            lines: limit.lines,
            changes_an_hour: limit.changes_an_hour,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Checked {
    pub when: Moment,
    pub fine: bool,
    /// "Checked today at 09:00, everything adds up".
    pub text: String,
    /// What is wrong, each in a sentence.
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Backup {
    /// The name of the file.
    pub name: String,
    pub date: Date,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Backups {
    pub folder: String,
    /// How many are kept.
    pub kept: u32,
    /// The newest first.
    pub files: Vec<Backup>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LogEntry {
    pub when: Moment,
    pub did: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AdminLog {
    /// The newest first.
    pub entries: Vec<LogEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Status {
    /// Of Kanz.
    pub version: String,
    pub file: String,
    pub bytes: u64,
    /// Of the file's tables.
    pub file_version: u32,
    /// How many times the budget changed.
    pub changes: u64,
    /// The latest change, in a sentence.
    pub last_change: Option<String>,
    /// The newest first, revoked ones included.
    pub connections: Vec<Connection>,
    /// For the connected apps that are scripts.
    pub limits: LimitsView,
    /// For the assistant on this computer. It has none, unless `kanz.toml` sets some.
    pub assistant_limits: LimitsView,
    /// The last check of the books. A backup is checked each day.
    pub checked: Option<Checked>,
    pub backups: Backups,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddConnectionInput {
    /// What to call it: "Spreadsheet script".
    name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewConnection {
    pub id: Id,
    pub name: String,
    /// Shown this once: the budget keeps only its hash.
    pub token: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RevokeConnectionInput {
    /// Its number.
    connection: Id,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Done {
    pub did: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ExportBudgetInput {
    /// `json` is one file. `csv` is a zip with a table for each kind of record. Without it, `json`.
    #[serde(default)]
    format: ExportFormat,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Exported {
    pub did: String,
    /// Where it is, on the computer that has the budget.
    pub file: String,
    pub bytes: u64,
}

/// Defines an operation of the owner's.
macro_rules! admin {
    ($function:ident($input:ty) -> $output:ty, $method:ident $path:literal, $kind:ident,
     $title:literal, $description:literal $(, not at $door:ident: $why:literal)*) => {
        Admin {
            definition: Definition {
                name: stringify!($function),
                method: Method::$method,
                path: $path,
                kind: Kind::$kind,
                title: $title,
                description: $description,
                not_at: &[$((Door::$door, $why)),*],
                input: || schemars::schema_for!($input),
                output: Some(|| schemars::schema_for!($output)),
            },
            run: |input, commands, who| {
                let answer: $output = $function(kanz_ops::read_input(input)?, commands, who)?;
                serde_json::to_value(answer)
                    .map_err(|error| Problem::new(Code::Internal, error.to_string()))
            },
        }
    };
}

pub static ADMIN: LazyLock<Vec<Admin>> = LazyLock::new(|| {
    vec![
        admin!(get_status(Nothing) -> Status, Get "/admin/status", Read, "Status",
            "The file, the connected apps, the limits, the last check and the backups."),
        admin!(add_connection(AddConnectionInput) -> NewConnection, Post "/admin/connections",
            Write, "Connect an app",
            "Makes a token for a script or an app. It is shown once. A script has the limits, and \
             cannot do what is under /v1/admin."),
        admin!(connect_assistant(Nothing) -> Done, Post "/admin/assistant", Write,
            "Connect the assistant on this computer",
            "Lets `kanz mcp` in, with a token of its own. An earlier one stops working.",
            not at Mcp: "An assistant that asks is connected, and one that was cut off must not let \
                         itself in again."),
        admin!(revoke_connection(RevokeConnectionInput) -> Done,
            Delete "/admin/connections/{connection}", Destructive, "Revoke",
            "Cuts a connected app off at once. It cannot be undone: the app has to be connected again. \
             What it changed stays, and that can be undone. get_status has the apps with their \
             numbers."),
        admin!(check_books(Nothing) -> Checked, Post "/admin/check", Write, "Check the books",
            "Works every month out again from the change log, and compares."),
        admin!(make_backup(Nothing) -> Backups, Post "/admin/backups", Write, "Back up the budget now",
            "Makes today's backup of the budget again, and checks it. Answers with the folder and the \
             backups in it.",
            not at App: "A backup is made each day by itself."),
        admin!(export_budget(ExportBudgetInput) -> Exported, Post "/admin/export", Write,
            "Export everything",
            "Writes every record to a new file on the computer that has the budget, and answers \
             with where it is. The budget itself is not in the answer."),
        admin!(open_backups(Nothing) -> Done, Post "/admin/backups/open", Write,
            "Open the folder of the backups",
            "Opens the folder in the file manager of the computer that has the budget."),
        admin!(get_admin_log(Nothing) -> AdminLog, Get "/admin/log", Read, "Admin log",
            "What was done to the file and the connected apps, newest first. It is apart from \
             History and cannot be undone.",
            not at App: "Settings has what stands now: the apps, the last check and the backups."),
    ]
});

impl Commands {
    fn moment(&self, at: i64) -> Moment {
        let clock = self.clock();
        let day = history_day(clock.date(at), clock.now().today);
        // "Sun 13 Dec" in a list, "13 Dec" in a sentence.
        let day = match day.as_str() {
            "Today" | "Yesterday" => day.to_lowercase(),
            _ => day
                .split_once(' ')
                .map_or(day.clone(), |(_, rest)| rest.to_owned()),
        };
        Moment {
            at,
            text: format!("{day} at {}", clock.time(at)),
        }
    }

    fn connection(&self, one: Connected) -> Connection {
        Connection {
            id: one.id,
            name: one.name,
            kind: one.kind,
            created: self.moment(one.created),
            last_used: one.last_used.map(|at| self.moment(at)),
            revoked: one.revoked.map(|at| self.moment(at)),
        }
    }

    /// Writes a line of the admin log.
    pub fn log_admin(&self, did: &str) -> Result<(), Problem> {
        let at = self.clock().now().at;
        self.store().log_admin(at, did).map_err(problem)
    }

    fn logged(&self, limit: u32) -> Result<Vec<LogEntry>, Problem> {
        let entries = admin_log(self.store().connection(), limit).map_err(problem)?;
        Ok(entries
            .into_iter()
            .map(|entry| LogEntry {
                when: self.moment(entry.at),
                did: entry.did,
            })
            .collect())
    }

    /// Makes a connection with a new token.
    pub fn connect(&self, name: &str, kind: &str) -> Result<NewConnection, Problem> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Problem::invalid("Give it a name."));
        }
        let token = new_token();
        let at = self.clock().now().at;
        let id = self
            .store()
            .add_connection(name, kind, &token_hash(&token), at)
            .map_err(problem)?;
        self.log_admin(&format!("Connected {name}"))?;
        Ok(NewConnection {
            id,
            name: name.to_owned(),
            token,
        })
    }

    /// Notes what a check found, and says it.
    pub(crate) fn note_check(&self, problems: Vec<String>) -> Result<Checked, Problem> {
        let outcome = outcome(problems.len());
        self.log_admin(&format!("{CHECKED}: {outcome}"))?;
        let when = self.moment(self.clock().now().at);
        Ok(Checked {
            text: format!("Checked {}, {outcome}", when.text),
            when,
            fine: problems.is_empty(),
            problems,
        })
    }
}

fn outcome(problems: usize) -> String {
    match problems {
        0 => "everything adds up".to_owned(),
        1 => "one thing is wrong".to_owned(),
        many => format!("{many} things are wrong"),
    }
}

fn get_status(_: Nothing, commands: &Commands, who: Who) -> Result<Status, Problem> {
    let (connections, file_version, last_change) = commands.reading(|reading| {
        Ok((
            connections(reading.sql).map_err(problem)?,
            file_version(reading.sql).map_err(problem)?,
            kanz_store::log::latest(reading.sql, true).map_err(problem)?,
        ))
    })?;
    let budget = commands.budget();
    let limits = commands.limits();
    let last = commands
        .logged(1000)?
        .into_iter()
        .find(|entry| entry.did.starts_with(CHECKED));
    Ok(Status {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        file: commands.path().display().to_string(),
        bytes: std::fs::metadata(commands.path()).map_or(0, |file| file.len()),
        file_version: u32::try_from(file_version).unwrap_or(u32::MAX),
        changes: budget.version,
        last_change: last_change.map(|head| head.did),
        connections: connections
            .into_iter()
            .filter(|one| who.reaches(&one.kind))
            .map(|one| commands.connection(one))
            .collect(),
        limits: LimitsView::new(limits.scripts, budget.format()),
        assistant_limits: LimitsView::new(limits.assistant, budget.format()),
        checked: last.map(|entry| {
            let found = entry.did[CHECKED.len()..]
                .trim_start_matches(": ")
                .to_owned();
            Checked {
                text: format!("Checked {}, {found}", entry.when.text),
                fine: found == outcome(0),
                when: entry.when,
                problems: Vec::new(),
            }
        }),
        backups: backups::list(commands)?,
    })
}

fn add_connection(
    input: AddConnectionInput,
    commands: &Commands,
    _: Who,
) -> Result<NewConnection, Problem> {
    commands.connect(&input.name, "token")
}

/// The name in Settings, and the file where `kanz mcp` finds its token.
const ASSISTANT: &str = "Assistant on this computer";
pub const ASSISTANT_FILE: &str = "assistant.json";

fn connect_assistant(_: Nothing, commands: &Commands, _: Who) -> Result<Done, Problem> {
    let all = connections(commands.store().connection()).map_err(problem)?;
    let earlier = all
        .into_iter()
        .filter(|one| one.kind == "mcp" && one.revoked.is_none());
    for one in earlier {
        let at = commands.clock().now().at;
        commands
            .store()
            .revoke_connection(one.id, at)
            .map_err(problem)?;
    }
    let made = commands.connect(ASSISTANT, "mcp")?;
    let kept = json!({"connection": made.id, "token": made.token}).to_string();
    write_private(&commands.path().with_file_name(ASSISTANT_FILE), &kept)
        .map_err(|error| problem(error.into()))?;
    Ok(Done {
        did: format!("Connected {ASSISTANT}"),
    })
}

/// Writes a file that only the owner of the budget can read, whole or not at all.
pub fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let making = path.with_extension("making");
    let _ = std::fs::remove_file(&making);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&making)?
        .write_all(text.as_bytes())?;
    std::fs::rename(making, path)
}

fn revoke_connection(
    input: RevokeConnectionInput,
    commands: &Commands,
    who: Who,
) -> Result<Done, Problem> {
    let id = input.connection;
    let all = connections(commands.store().connection()).map_err(problem)?;
    let mut reached = all.into_iter().filter(|one| who.reaches(&one.kind));
    let named = reached.find(|one| one.id == id).ok_or_else(|| {
        Problem::new(Code::NotFound, format!("There is no connection {id}."))
            .next("get_status has the connections with their numbers.")
    })?;
    let at = commands.clock().now().at;
    let cut = commands
        .store()
        .revoke_connection(id, at)
        .map_err(problem)?;
    if !cut {
        return Err(Problem::refused(format!(
            "{} is revoked already.",
            named.name
        )));
    }
    let did = format!("Revoked {}", named.name);
    commands.log_admin(&did)?;
    Ok(Done { did })
}

fn check_books(_: Nothing, commands: &Commands, _: Who) -> Result<Checked, Problem> {
    commands.note_check(commands.check()?)
}

fn make_backup(_: Nothing, commands: &Commands, _: Who) -> Result<Backups, Problem> {
    backups::make(commands, true)?;
    backups::list(commands)
}

fn open_backups(_: Nothing, commands: &Commands, _: Who) -> Result<Done, Problem> {
    let folder = backups::folder(commands);
    std::fs::create_dir_all(&folder)
        .and_then(|()| {
            std::process::Command::new("xdg-open")
                .arg(&folder)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
        })
        .map_err(|_| {
            Problem::refused("The folder could not be opened here.")
                .next(format!("It is {}.", folder.display()))
        })?;
    Ok(Done {
        did: format!("Opened {}", folder.display()),
    })
}

fn export_budget(
    input: ExportBudgetInput,
    commands: &Commands,
    _: Who,
) -> Result<Exported, Problem> {
    let export = export::everything(commands, input.format)?;
    let folder = commands.path().with_file_name(EXPORTS);
    let fault = |error: std::io::Error| {
        let place = folder.display();
        Problem::new(
            Code::Internal,
            format!("The export cannot be written in {place}: {error}."),
        )
    };
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)
        .map_err(fault)?;
    let bytes = u64::try_from(export.content.len()).unwrap_or(u64::MAX);
    let (stem, ending) = (&export.stem, export.ending);
    // Never over an export that is there.
    for number in 1.. {
        let file = folder.join(match number {
            1 => format!("{stem}.{ending}"),
            _ => format!("{stem}-{number}.{ending}"),
        });
        let made = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file);
        let mut made = match made {
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            made => made.map_err(fault)?,
        };
        let written = made.write_all(&export.content).map_err(fault);
        if let Err(problem) = written.and_then(|()| export.log(commands)) {
            // A part of a budget is no export, and neither is one that the log does not have.
            let _ = std::fs::remove_file(&file);
            return Err(problem);
        }
        let file = file.display().to_string();
        return Ok(Exported {
            did: format!("Wrote everything to {file}"),
            file,
            bytes,
        });
    }
    Err(Problem::new(
        Code::Internal,
        "There is no name left for it.",
    ))
}

fn get_admin_log(_: Nothing, commands: &Commands, _: Who) -> Result<AdminLog, Problem> {
    commands.logged(500).map(|entries| AdminLog { entries })
}
