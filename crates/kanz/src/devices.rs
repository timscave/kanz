//! `kanz devices`: the other machines of the owner's, and the file that lets one in. The token is made
//! here and goes into that file. The server is told its hash, and nothing prints it.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use clap::{Arg, ArgMatches, Command};
use kanz_commands::{new_device_token, token_hash};
use kanz_ops::Problem;
use serde_json::{Value, json};

use crate::admin::ask;
use crate::network;
use crate::place::Place;
use crate::reach::Near;
use crate::settings;
use crate::stop::{Stop, failed};

pub(crate) fn command() -> Command {
    Command::new("devices")
        .about("Your other machines, which reach the budget over a private network")
        .subcommand_required(true)
        .arg_required_else_help(true)
        .subcommand(
            Command::new("add")
                .about("Let a machine in, with a file that it gets")
                .long_about(
                    "Lets a machine in, with a file that it gets. The file has the address of this \
                     budget and a token that opens all of it, so only you can read it. The token \
                     is never shown",
                )
                .arg(Arg::new("name").required(true).help("What to call it"))
                .arg(
                    Arg::new("to")
                        .long("to")
                        .value_name("FILE")
                        .required(true)
                        .value_parser(clap::value_parser!(PathBuf))
                        .help("The file to write. Never over one that is there"),
                ),
        )
        .subcommand(Command::new("list").about("The machines and when each was last used"))
        .subcommand(
            Command::new("revoke")
                .about("Cut a machine off, at once")
                .arg(Arg::new("device").required(true).help("Its number")),
        )
}

/// The file for a device, which goes again when it was of no use.
struct Made {
    path: PathBuf,
    file: File,
    keep: bool,
}

impl Made {
    fn new(path: &Path) -> Result<Self, Problem> {
        let fault = |error| failed(format!("{} cannot be written", path.display()), error);
        let whole = std::path::absolute(path).map_err(fault)?;
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&whole)
            .map_err(fault)?;
        let made = Self {
            path: whole,
            file,
            keep: false,
        };
        // Looked at before anything secret is in it.
        let mode = made.file.metadata().map_err(fault)?.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(Problem::refused(format!(
                "Others could read {}: its disk does not keep who may read a file.",
                path.display()
            ))
            .next("Write it in your home folder, and move it from there."));
        }
        Ok(made)
    }

    fn write(&mut self, content: &Value) -> Result<(), Problem> {
        let text = format!("{content}\n");
        self.file
            .write_all(text.as_bytes())
            .and_then(|()| self.file.sync_all())
            .map_err(|error| failed(format!("{} cannot be written", self.path.display()), error))
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn add(place: &Place, name: &str, to: &Path) -> Result<Value, Stop> {
    let near = Near::reach(place)?;
    let written = settings::read(place)?.network.map(network::url);
    // What a server has opened counts, and it may have it from its command line.
    let opened = near.network.clone();
    let Some(address) = opened.clone().or(written) else {
        return Err(Problem::refused(
            "This budget has no address on a network yet, so no device could reach it.",
        )
        .next(format!(
            "Set one under [network] in {}, start the server again, and try again.",
            place.settings().display()
        ))
        .into());
    };
    let mut made = Made::new(to)?;
    let token = new_device_token();
    let hash = token_hash(&token);
    made.write(&json!({
        "kanz": "device", "name": name.trim(), "address": address, "token": token,
    }))?;
    let mut answer = ask(
        &near,
        "add_device",
        json!({"name": name, "token_hash": hash}),
    )?;
    made.keep = true;
    answer["address"] = json!(address);
    answer["file"] = json!(made.path);
    let mut next = "The file opens the whole budget. Bring it to that machine, and delete it once \
                    the machine is connected."
        .to_owned();
    if near.has_a_server() && opened.is_none() {
        next.push_str(" The server that runs has no address on a network yet: start it again.");
    }
    answer["next"] = json!(next);
    Ok(answer)
}

pub(crate) fn run(place: &Place, given: &ArgMatches) -> Result<Option<Value>, Stop> {
    Ok(Some(match given.subcommand() {
        Some(("add", given)) => {
            let name = given.get_one::<String>("name").map_or("", |one| one);
            let to = given.get_one::<PathBuf>("to").cloned().unwrap_or_default();
            add(place, name, &to)?
        }
        Some(("list", _)) => {
            ask(&Near::reach(place)?, "list_devices", Value::Null)?["devices"].take()
        }
        Some(("revoke", given)) => {
            let number = given.get_one::<String>("device");
            let number: i64 = number
                .and_then(|number| number.parse().ok())
                .ok_or_else(|| {
                    Problem::invalid("A device is named by its number.")
                        .next("kanz devices list has them.")
                })?;
            ask(
                &Near::reach(place)?,
                "revoke_device",
                json!({"device": number}),
            )?
        }
        _ => return Ok(None),
    }))
}
