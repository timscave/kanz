//! `kanz devices`: the other machines of the owner's, and the file that lets one in. The token is made
//! here and goes into that file. The server is told its hash, and nothing prints it.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use clap::{Arg, ArgMatches, Command};
use kanz_commands::{new_device_token, token_hash};
use kanz_ops::{Code, Problem};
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
        Self::of(whole, file)
    }

    /// A file that has nothing secret in it yet. It is taken only when nobody but its owner can read
    /// it: a disk may not keep what was asked of it.
    fn of(path: PathBuf, file: File) -> Result<Self, Problem> {
        let made = Self {
            path,
            file,
            keep: false,
        };
        let path = made.path.display();
        let metadata = (made.file.metadata())
            .map_err(|error| failed(format!("{path} cannot be written"), error))?;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(Problem::refused(format!(
                "Others could read {path}: its disk does not keep who may read a file."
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
    // What a server has counts, and it may have it from its command line.
    let here = near.network.as_ref();
    let Some(address) = here.map(|here| here.url.clone()).or(written) else {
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
    let added = ask(
        &near,
        "add_device",
        json!({"name": name, "token_hash": hash}),
    );
    let mut answer = added.map_err(|problem| match problem.code {
        // It may have been done, and only the answer was lost. The file for it is gone either way.
        Code::Internal => problem.next(format!(
            "The device may be in the list all the same, and nothing can use it. Look at kanz \
             devices list. If {} is there, revoke that one first. Then add it again.",
            name.trim()
        )),
        _ => problem,
    })?;
    made.keep = true;
    answer["address"] = json!(address);
    answer["address_open"] = json!(here.is_some_and(|here| here.open));
    answer["file"] = json!(made.path);
    let mut next = "The file opens the whole budget. Bring it to that machine, and delete it once \
                    the machine is connected."
        .to_owned();
    match here {
        Some(here) if here.open => {}
        Some(here) => {
            let why = here.why.as_deref().unwrap_or("it could not be opened");
            next = format!(
                "Kanz does not answer at {address} yet: {why}. Another program may, and a machine \
                 with this file would send it the token. So wait until kanz status says that the \
                 address is open. {next}"
            );
        }
        None if near.has_a_server() => {
            next.push_str(" The server that runs has no address on a network yet: start it again.");
        }
        None => next.push_str(" The address is closed now, and kanz serve opens it."),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_others_could_read_is_not_taken() {
        let folder = tempfile::tempdir().unwrap();
        for (mode, taken) in [
            (0o600, true),
            (0o400, true),
            (0o644, false),
            (0o640, false),
            (0o604, false),
            (0o620, false),
        ] {
            let path = folder.path().join(format!("{mode:o}"));
            let file = File::create(&path).unwrap();
            // As on a disk that gives every file the same mode, whatever was asked.
            file.set_permissions(std::fs::Permissions::from_mode(mode))
                .unwrap();
            let made = Made::of(path.clone(), file);
            assert_eq!(made.is_ok(), taken, "{mode:o}");
            drop(made);
            assert!(!path.exists(), "it was not kept");
        }
        let made = folder.path().join("laptop.kanz");
        assert!(Made::new(&made).is_ok());
        assert!(!made.exists(), "it was not kept");
    }
}
