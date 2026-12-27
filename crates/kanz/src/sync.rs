//! `kanz connect`, `kanz disconnect`, `kanz sync` and `kanz conflicts`: what this computer has to do with a
//! main server. Each is an operation of the server, the same as in the app and for an assistant.

use std::path::PathBuf;

use clap::{Arg, ArgAction, ArgMatches, Command};
use kanz_commands::sync::syncing;
use kanz_ops::{Code, Problem};
use serde_json::{Value, json};

use crate::place::Place;
use crate::reach::Near;
use crate::stop::{Stop, failed};

pub(crate) fn commands() -> [Command; 4] {
    [
        Command::new("connect")
            .about("Have a copy of the budget of another computer here, which follows it")
            .long_about(
                "Makes this computer a copy of the main server that wrote the file, with `kanz \
                 devices add`. The copy gets every change by itself for as long as `kanz serve` or the \
                 service runs. What only this computer has of the same budget comes into the list of \
                 conflicts, for you to choose about. Another budget is only replaced with --replace. The \
                 one that was here is kept in backups/",
            )
            .arg(
                Arg::new("file")
                    .required(true)
                    .value_name("FILE")
                    .value_parser(clap::value_parser!(PathBuf))
                    .help("The file that `kanz devices add` wrote on the main server"),
            )
            .arg(
                Arg::new("replace")
                    .long("replace")
                    .action(ArgAction::SetTrue)
                    .help("Put the budget of the main server in the place of another one that is here"),
            ),
        Command::new("disconnect")
            .about("Stop following the main server. This computer goes on by itself")
            .arg(
                Arg::new("even-if-queued")
                    .long("even-if-queued")
                    .action(ArgAction::SetTrue)
                    .help("Also when changes wait to be sent to the main server"),
            ),
        Command::new("sync")
            .about("How far the copy on this computer is")
            .subcommand_required(true)
            .arg_required_else_help(true)
            .subcommand(Command::new("status").about("The state, and what to do about it"))
            .subcommand(Command::new("now").about("Try at once, and say how it went")),
        Command::new("conflicts")
            .about("Changes of this computer that are in no budget, and what to do about each")
            .subcommand_required(true)
            .arg_required_else_help(true)
            .subcommand(
                Command::new("list")
                    .about("What was done here, what was done there, and the choices there are"),
            )
            .subcommand(
                Command::new("settle")
                    .about("Keep one of the two")
                    .long_about(
                        "Keep mine makes the change on top of the budget as it is, with those that wait \
                         for it. Keep theirs goes on without them. What was left out can still be kept \
                         later, by its number",
                    )
                    .arg(
                        Arg::new("conflict")
                            .required(true)
                            .value_name("NUMBER")
                            .value_parser(clap::value_parser!(i64))
                            .help("The number that `kanz conflicts list` shows"),
                    )
                    .arg(
                        Arg::new("keep")
                            .long("keep")
                            .required(true)
                            .value_name("WHICH")
                            .value_parser(["mine", "theirs"])
                            .help("Your change, or the budget without it"),
                    )
                    .arg(
                        Arg::new("based-on")
                            .long("based-on")
                            .value_name("VERSION")
                            .value_parser(clap::value_parser!(u64))
                            .help(
                                "The version of the list you looked at. Nothing is done when the other side \
                                 changed since",
                            ),
                    ),
            ),
    ]
}

fn ask(near: &Near, name: &str, input: Value) -> Result<Value, Stop> {
    let one = syncing(name)
        .ok_or_else(|| Problem::new(Code::Internal, format!("There is no {name}.")))?;
    let input = input.as_object().cloned().unwrap_or_default();
    // What to say yes to has another name here than in a request.
    near.client.run(&one.definition, input).map_err(|problem| {
        let next = problem.next.as_ref();
        let next = next.map(|next| {
            let next = next.replace("`replace`", "`--replace`");
            next.replace("`even_if_queued`", "`--even-if-queued`")
        });
        Problem { next, ..problem }.into()
    })
}

fn connect(place: &Place, given: &ArgMatches) -> Result<Value, Stop> {
    let file = given
        .get_one::<PathBuf>("file")
        .cloned()
        .unwrap_or_default();
    // The server was started in another folder.
    let file = std::path::absolute(&file)
        .map_err(|error| failed(format!("{} cannot be used", file.display()), error))?;
    let file = file.to_str().ok_or_else(|| {
        Problem::invalid("The name of the file has characters that cannot be sent.")
            .next("Give it another name.")
    })?;
    let input = json!({"file": file, "replace": given.get_flag("replace")});
    // The first thing that Kanz does on a new computer may be this.
    ask(&Near::reach_or_make(place)?, "connect_main", input)
}

fn choice(given: &ArgMatches) -> Value {
    let mut input = json!({
        "conflict": given.get_one::<i64>("conflict"),
        "keep": given.get_one::<String>("keep"),
    });
    if let Some(version) = given.get_one::<u64>("based-on") {
        input["based_on"] = json!(version);
    }
    input
}

/// Runs one of these. `None` when the name is of another command.
pub(crate) fn run(place: &Place, name: &str, given: &ArgMatches) -> Result<Option<Value>, Stop> {
    Ok(Some(match (name, given.subcommand_name()) {
        ("connect", _) => connect(place, given)?,
        ("disconnect", _) => {
            let input = json!({"even_if_queued": given.get_flag("even-if-queued")});
            ask(&Near::reach(place)?, "disconnect_main", input)?
        }
        ("sync", Some("status")) => ask(&Near::reach(place)?, "get_sync", Value::Null)?,
        ("sync", Some("now")) => ask(&Near::reach(place)?, "sync_now", Value::Null)?,
        ("conflicts", Some("list")) => ask(&Near::reach(place)?, "list_conflicts", Value::Null)?,
        ("conflicts", Some("settle")) => match given.subcommand() {
            Some((_, given)) => ask(&Near::reach(place)?, "settle_conflict", choice(given))?,
            None => return Ok(None),
        },
        _ => return Ok(None),
    }))
}
