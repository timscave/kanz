//! The commands about the budget as a file: making it, checking it, backups, who may connect.

use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use clap::{Arg, ArgAction, ArgMatches, Command};
use jiff::tz::TimeZone;
use kanz_commands::{Commands, backups_in, restore, sample};
use kanz_core::Date;
use kanz_ops::{Code, Problem};
use serde_json::{Map, Value, json};

use crate::place::Place;
use crate::reach::Near;
use crate::stop::{Stop, failed};
use crate::{devices, promote, server, service, settings, sync, update};

pub(crate) fn commands() -> Vec<Command> {
    let needs_one = |command: Command| {
        command
            .subcommand_required(true)
            .arg_required_else_help(true)
    };
    let revoke = Command::new("revoke")
        .about("Cut a connected app off, at once")
        .arg(Arg::new("connection").required(true).help("Its number"));
    let list = |what: &'static str| Command::new("list").about(what);
    vec![
        Command::new("init").about("Make a data directory with an empty budget and kanz.toml"),
        Command::new("serve")
            .about("Run the server")
            .arg(
                Arg::new("port")
                    .long("port")
                    .value_parser(clap::value_parser!(u16))
                    .help(
                        "The port on this computer, any that is free without it. With --host the \
                         port there, 4765 without it",
                    ),
            )
            .arg(Arg::new("host").long("host").value_name("ADDRESS").help(
                "An address of this computer on a private network, for your own devices. \
                         Kanz answers there too",
            ))
            .arg(
                Arg::new("allow-remote")
                    .long("allow-remote")
                    .action(ArgAction::SetTrue)
                    .requires("host")
                    .help("Let your devices in there. The network has to encrypt what passes"),
            )
            .arg(
                Arg::new("quit-when-unused")
                    .long("quit-when-unused")
                    .action(ArgAction::SetTrue)
                    .help("Stop after ten minutes without a request"),
            )
            .arg(
                Arg::new("as-service")
                    .long("as-service")
                    .action(ArgAction::SetTrue)
                    .hide(true)
                    .help("How the unit of kanz service runs it"),
            )
            .arg(
                Arg::new("look-every")
                    .long("look-every")
                    .value_name("SECONDS")
                    .value_parser(clap::value_parser!(u64).range(1..))
                    .requires("as-service")
                    .hide(true)
                    .help("How often the service looks for an update of its program"),
            ),
        service::command(),
        update::command(),
        Command::new("mcp").about("The budget for an assistant on this computer, over MCP"),
        Command::new("status")
            .about("The file, the server, the connected apps, the last check and the backups"),
        Command::new("migrate").about("Bring the budget file to this version of Kanz"),
        Command::new("check")
            .about("Work every month out again, and compare. Exits with 4 if wrong"),
        Command::new("limits").about("What a script and the assistant may do in one go"),
        needs_one(Command::new("tokens").about("Tokens for scripts"))
            .subcommand(
                Command::new("create")
                    .about("Make a token. It is shown once")
                    .arg(Arg::new("name").required(true).help("What to call it")),
            )
            .subcommand(list("The tokens and when each was last used"))
            .subcommand(revoke.clone()),
        needs_one(Command::new("connections").about("The apps on this computer that may connect"))
            .subcommand(list(
                "The connected apps and when each was last used. Your other machines are under \
                 kanz devices",
            ))
            .subcommand(revoke)
            .subcommand(
                Command::new("assistant")
                    .about("Connect the assistant on this computer, again if it was revoked"),
            ),
        devices::command(),
        promote::command(),
        Command::new("export")
            .about("Write everything to a file")
            .arg(
                Arg::new("format")
                    .long("format")
                    .value_parser(["json", "csv"])
                    .default_value("json")
                    .help("csv is a zip with a file for each kind of record"),
            )
            .arg(
                Arg::new("to").long("to").value_name("FILE").help(
                    "Where. Without it, kanz-<date> in this folder. - is the standard output",
                ),
            ),
        Command::new("log")
            .about("The changes to the budget, newest first")
            .arg(
                Arg::new("limit")
                    .long("limit")
                    .value_parser(clap::value_parser!(u32))
                    .default_value("20"),
            )
            .arg(
                Arg::new("admin")
                    .long("admin")
                    .action(ArgAction::SetTrue)
                    .help("What was done to the file and the connections instead"),
            ),
        needs_one(Command::new("backups").about("The backups made each day"))
            .subcommand(list("The backups, newest first"))
            .subcommand(Command::new("make").about("Make today's backup again"))
            .subcommand(Command::new("open").about("Open their folder in the file manager"))
            .subcommand(
                Command::new("restore")
                    .about("Restore a backup. The budget it replaces is kept")
                    .arg(
                        Arg::new("backup")
                            .required(true)
                            .help("Its date, like 2026-12-15, or a file"),
                    ),
            ),
        Command::new("seed")
            .about("Make the sample budget, in a data directory that has none")
            .arg(
                Arg::new("large")
                    .long("large")
                    .action(ArgAction::SetTrue)
                    .help("Five years and 30 000 transactions, for measuring"),
            ),
    ]
}

/// One of the owner's operations, by its name.
pub(crate) fn ask(near: &Near, name: &str, input: Value) -> Result<Value, Problem> {
    let admin = kanz_commands::admin::admin(name)
        .ok_or_else(|| Problem::new(Code::Internal, format!("There is no {name}.")))?;
    let input = match input {
        Value::Object(fields) => fields,
        _ => Map::new(),
    };
    near.client.run(&admin.definition, input)
}

/// The connected apps that are not cut off.
fn connected(near: &Near, only: Option<&str>) -> Result<Value, Problem> {
    let mut all = ask(near, "get_status", Value::Null)?["connections"].take();
    if let Some(all) = all.as_array_mut() {
        all.retain(|one| only.is_none_or(|kind| one["kind"] == kind));
    }
    Ok(all)
}

fn revoke(near: &Near, given: &ArgMatches) -> Result<Value, Problem> {
    let number = given.get_one::<String>("connection");
    let number: i64 = number
        .and_then(|number| number.parse().ok())
        .ok_or_else(|| {
            Problem::invalid("A connection is named by its number.")
                .next("kanz connections list has them.")
        })?;
    ask(near, "revoke_connection", json!({"connection": number}))
}

fn status(near: &Near, place: &Place) -> Result<Value, Problem> {
    let mut status = ask(near, "get_status", Value::Null)?;
    status["server"] = match place.server() {
        Some(address) => {
            let mut server = json!({
                "url": address.url, "process": address.pid, "version": address.version,
            });
            if let Some(network) = address.network {
                server["network"] = json!(network);
            }
            server
        }
        None => json!("not running"),
    };
    Ok(status)
}

fn export(near: &Near, given: &ArgMatches) -> Result<Option<Value>, Problem> {
    let format = given.get_one::<String>("format").map_or("json", |one| one);
    let path = format!("/v1/admin/export?format={format}");
    let content = near.client.ask("GET", &path, Vec::new())?;
    let to = given.get_one::<String>("to").cloned();
    if to.as_deref() == Some("-") {
        std::io::stdout()
            .write_all(&content)
            .map_err(|error| failed("The export cannot be written", error))?;
        return Ok(None);
    }
    let to = match to {
        Some(to) => to,
        None => {
            let ending = if format == "csv" { "zip" } else { "json" };
            format!("kanz-{}.{ending}", server::clock()?.now().today)
        }
    };
    // Never over a file that is there.
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&to)
        .and_then(|mut file| file.write_all(&content))
        .map_err(|error| failed(format!("{to} cannot be written"), error))?;
    Ok(Some(json!({"did": format!("Wrote everything to {to}")})))
}

fn init(place: &Place) -> Result<Value, Stop> {
    place.make()?;
    let _lock = place.lock()?;
    let there = place.has_a_budget();
    let limits = settings::read(place)?.limits;
    let commands = Commands::open(&place.budget(), server::clock()?, limits)?;
    if !commands.has_a_budget() {
        return Err(kanz_commands::not_here(None).into());
    }
    let folder = place.folder().display();
    Ok(if there {
        json!({"did": format!("There is a budget in {folder} already. It was left as it is.")})
    } else {
        json!({
            "did": format!("Made an empty budget in {folder}"),
            "next": "Open the app, or start it with kanz start-budget --currency MAD",
        })
    })
}

fn migrate(place: &Place) -> Result<Value, Stop> {
    place.needs_a_budget()?;
    let version = || -> Result<usize, Problem> {
        let reader = kanz_store::open_reader(&place.budget()).map_err(kanz_commands::problem)?;
        kanz_store::file_version(&reader).map_err(kanz_commands::problem)
    };
    let _lock = place.lock()?;
    // There is none while a restored backup only has to take its place.
    let before = place.budget().exists().then(version).transpose()?;
    let limits = settings::read(place)?.limits;
    let commands = Commands::open(&place.budget(), server::clock()?, limits)?;
    if !commands.has_a_budget() {
        return Err(kanz_commands::not_here(None).into());
    }
    drop(commands);
    let after = version()?;
    let before = before.unwrap_or(after);
    Ok(if before == after {
        json!({"did": format!("The budget file is at version {after} already")})
    } else {
        json!({
            "did": format!("Brought the budget file from version {before} to version {after}"),
            "next": if before < kanz_store::WITH_IDENTITY {
                "A backup of it is beside it, without the connected apps and the admin log. Those \
                 are in queue.db now, and the apps get in as before"
            } else {
                "A backup of it as it was is beside it"
            },
        })
    })
}

fn seed(place: &Place, large: bool) -> Result<Value, Stop> {
    place.make()?;
    let _lock = place.lock()?;
    settings::read(place)?;
    let today = if large {
        sample::seed_large(&place.budget(), TimeZone::system())?;
        sample::LARGE_TODAY
    } else {
        sample::seed(&place.budget(), TimeZone::system())?;
        sample::TODAY
    };
    Ok(json!({
        "did": format!("Made the sample budget in {}", place.folder().display()),
        "next": format!("Set KANZ_TODAY={today} to see it on its own day"),
    }))
}

fn put_back(place: &Place, which: &str) -> Result<Value, Stop> {
    let backup = match which.parse::<Date>() {
        Ok(date) => place.backups().join(format!("kanz-{date}.db")),
        Err(_) => Path::new(which).to_owned(),
    };
    if !backup.is_file() {
        return Err(Problem::new(
            Code::NotFound,
            format!("There is no backup {}.", backup.display()),
        )
        .next("kanz backups list has them.")
        .into());
    }
    // On a machine where Kanz was never opened too.
    place.make()?;
    let _lock = place.lock()?;
    let restored = restore(&place.budget(), &backup, server::clock()?.now())?;
    Ok(json!({
        "did": format!("Put back {}", backup.display()),
        "replaced": restored.kept,
    }))
}

/// Runs an admin command. `None` when the name is not one of them.
pub(crate) fn run(
    place: &Place,
    name: &str,
    given: &ArgMatches,
) -> Result<Option<Option<Value>>, Stop> {
    let near = || Near::reach(place);
    let within = given.subcommand();
    let answer = match (name, within) {
        ("init", _) => init(place)?,
        ("migrate", _) => migrate(place)?,
        ("seed", _) => seed(place, given.get_flag("large"))?,
        ("status", _) => status(&near()?, place)?,
        ("limits", _) => {
            let mut status = ask(&near()?, "get_status", Value::Null)?;
            let mut limits = status["limits"].take();
            let own = status["assistant_limits"].take();
            let none = own
                .as_object()
                .is_none_or(|all| all.values().all(Value::is_null));
            limits["assistant"] = if none { json!("no limits") } else { own };
            limits["file"] = json!(place.settings());
            limits
        }
        ("check", _) => {
            let checked = ask(&near()?, "check_books", Value::Null)?;
            if checked["fine"] != true {
                return Err(Stop::BooksWrong(checked));
            }
            checked
        }
        ("export", _) => return Ok(Some(export(&near()?, given)?)),
        ("log", _) if given.get_flag("admin") => {
            ask(&near()?, "get_admin_log", Value::Null)?["entries"].take()
        }
        ("log", _) => {
            let list = kanz_commands::operation("list_changes")
                .ok_or_else(|| Problem::new(Code::Internal, "There is no list_changes."))?;
            let limit = given.get_one::<u32>("limit").copied().unwrap_or(20);
            let input = Map::from_iter([("limit".to_owned(), json!(limit))]);
            near()?.client.run(&list.definition, input)?
        }
        ("tokens", Some(("create", given))) => {
            let name = given.get_one::<String>("name");
            ask(&near()?, "add_connection", json!({"name": name}))?
        }
        ("tokens", Some(("list", _))) => connected(&near()?, Some("token"))?,
        ("connections", Some(("list", _))) => connected(&near()?, None)?,
        ("tokens" | "connections", Some(("revoke", given))) => revoke(&near()?, given)?,
        ("devices", _) => return Ok(devices::run(place, given)?.map(Some)),
        ("promote", _) => promote::run(place, given)?,
        ("service", _) => return Ok(service::run(place, given)?.map(Some)),
        ("update", _) => update::run(place, given)?,
        ("connect" | "disconnect" | "sync" | "conflicts", _) => {
            return Ok(sync::run(place, name, given)?.map(Some));
        }
        ("connections", Some(("assistant", _))) => ask(&near()?, "connect_assistant", Value::Null)?,
        // The files themselves: a budget that was lost has its backups still.
        ("backups", Some(("list", _))) => json!(backups_in(&place.backups())),
        ("backups", Some(("make", _))) => ask(&near()?, "make_backup", Value::Null)?,
        ("backups", Some(("open", _))) => ask(&near()?, "open_backups", Value::Null)?,
        ("backups", Some(("restore", given))) => {
            let which = given.get_one::<String>("backup").map_or("", |one| one);
            put_back(place, which)?
        }
        _ => return Ok(None),
    };
    Ok(Some(Some(answer)))
}
