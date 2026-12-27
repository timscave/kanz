//! `kanz promote`: this computer takes the place of its main server. It works on the files, with no server on
//! them, like `kanz backups restore`. It is no operation of the server and no tool of an assistant, since no
//! token may make a second main server.

use clap::{Arg, ArgAction, ArgMatches, Command};
use kanz_commands::Commands;
use kanz_sync::promote::{Promotion, Yes, promote};
use serde_json::Value;

use crate::place::Place;
use crate::server;
use crate::settings;
use crate::stop::{Stop, failed};

pub(crate) fn command() -> Command {
    let says_yes = |name: &'static str, help: &'static str| {
        Arg::new(name)
            .long(name)
            .action(ArgAction::SetTrue)
            .help(help)
    };
    Command::new("promote")
        .about("Make this copy the main server, in the place of one that is lost")
        .long_about(
            "Makes this computer the main server, with the budget as it has it. Without --yes it changes \
             nothing, and says when this copy was last synced and what waits here. No server may run here \
             meanwhile. The old main server stops once this one reaches it",
        )
        .arg(says_yes("yes", "Do it"))
        .arg(says_yes(
            "even-if-it-answers",
            "With --yes, also when the main server answers",
        ))
}

pub(crate) fn run(place: &Place, given: &ArgMatches) -> Result<Value, Stop> {
    place.needs_a_budget()?;
    let _lock = place.lock()?;
    let limits = settings::read(place)?.limits;
    let commands = Commands::open(&place.budget(), server::clock()?, limits)?;
    let yes = Yes {
        yes: given.get_flag("yes"),
        even_if_it_answers: given.get_flag("even-if-it-answers"),
    };
    let done = server::runtime()?.block_on(promote(&commands, kanz_sync::computer(), yes))?;
    let to_value = |answer: serde_json::Result<Value>| {
        answer.map_err(|error| failed("The answer cannot be written", error))
    };
    match done {
        Promotion::Done(promoted) => Ok(to_value(serde_json::to_value(promoted))?),
        Promotion::Asks(about, problem) => {
            let about = to_value(serde_json::to_value(about))?;
            Err(Stop::Asks(Box::new((problem, about))))
        }
    }
}
