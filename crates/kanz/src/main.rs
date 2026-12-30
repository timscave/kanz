//! The `kanz` binary: the server, the MCP server and the command line.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Arg, ArgAction, ArgMatches, Command};
use kanz_ops::Problem;
use serde_json::{Value, json};

mod admin;
mod assistant;
mod devices;
mod network;
mod operations;
mod place;
mod print;
mod program;
mod promote;
mod reach;
mod server;
mod service;
mod settings;
mod stop;
mod sync;
mod update;

use place::Place;
use reach::Near;
use stop::Stop;

const AFTER: &str = "\
Commands from init to seed are about the budget as a file. The others are the operations of the \
budget, the same as in the app and for an assistant: `kanz help get-month` says what one takes.

Exit codes: 0 done, 1 refused or failed, 2 not understood, 3 a server has the data directory, 4 the \
books do not add up.";

fn command_line() -> Command {
    Command::new("kanz")
        .version(env!("CARGO_PKG_VERSION"))
        .about("A personal budget where every amount gets a job")
        .after_help(AFTER)
        .subcommand_required(true)
        .arg_required_else_help(true)
        .arg(
            Arg::new("data-dir")
                .long("data-dir")
                .global(true)
                .value_name("FOLDER")
                .value_parser(clap::value_parser!(PathBuf))
                .help("Where the budget is. Without it: $KANZ_DATA_DIR, or ~/.local/share/kanz"),
        )
        .arg(
            Arg::new("json")
                .long("json")
                .global(true)
                .action(ArgAction::SetTrue)
                .help("Answer in JSON"),
        )
        .subcommands(admin::commands())
        .subcommands(sync::commands())
        .subcommands(operations::commands())
}

/// How `kanz serve` was asked to run. With `--host` the port is the one there.
fn asked_for(given: &ArgMatches) -> Result<server::Asked, Problem> {
    let port = given.get_one::<u16>("port").copied();
    let allowed = given.get_flag("allow-remote");
    let network = given
        .get_one::<String>("host")
        .map(|host| network::address(host, port, allowed, "add --allow-remote"))
        .transpose()?;
    Ok(server::Asked {
        port: if network.is_some() { None } else { port }.unwrap_or(0),
        network,
        quit_when_unused: given.get_flag("quit-when-unused"),
        as_service: given
            .get_flag("as-service")
            .then(|| given.get_one("look-every").copied().unwrap_or(60))
            .map(Duration::from_secs),
    })
}

/// What a command answers. `None` when it has written it already.
fn run(given: &ArgMatches) -> Result<Option<Value>, Stop> {
    let place = Place::find(given.get_one::<PathBuf>("data-dir").map(PathBuf::as_path))?;
    let Some((name, given)) = given.subcommand() else {
        return Ok(None);
    };
    match name {
        "serve" => {
            return server::serve(&place, &asked_for(given)?).map(|()| None);
        }
        "mcp" => return assistant::serve(place).map(|()| None),
        _ => {}
    }
    if let Some(answer) = admin::run(&place, name, given)? {
        return Ok(answer);
    }
    let operation = operations::find(name)
        .ok_or_else(|| Problem::invalid(format!("There is no command {name}.")))?;
    let input = operations::input(operation, given);
    let answer = Near::reach(&place)?
        .client
        .run(&operation.definition, input)?;
    Ok(Some(answer))
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

fn say(answer: &Value, as_json: bool) {
    let text = if as_json {
        pretty(answer) + "\n"
    } else {
        print::answer(answer)
    };
    // A reader that left, like `head`, is no failure.
    let _ = std::io::stdout().write_all(text.as_bytes());
}

fn main() -> ExitCode {
    let given = command_line().get_matches();
    let as_json = given.get_flag("json");
    match run(&given) {
        Ok(None) => ExitCode::SUCCESS,
        Ok(Some(answer)) => {
            say(&answer, as_json);
            ExitCode::SUCCESS
        }
        Err(stop) => {
            let code = stop.code();
            match stop {
                Stop::Problem(problem) if as_json => eprintln!("{}", pretty(&json!(problem))),
                Stop::Problem(problem) => eprint!("{}", print::problem(&problem)),
                Stop::Asks(asks) if as_json => {
                    let (problem, about) = *asks;
                    let mut said = json!(problem);
                    said["about"] = about;
                    eprintln!("{}", pretty(&said));
                }
                Stop::Asks(asks) => eprint!("{}", print::problem(&asks.0)),
                Stop::InUse(who) if as_json => {
                    eprintln!("{}", pretty(&json!({"code": "in_use", "message": who})));
                }
                Stop::InUse(who) => eprintln!("{who}"),
                Stop::BooksWrong(checked) => say(&checked, as_json),
            }
            ExitCode::from(code)
        }
    }
}
