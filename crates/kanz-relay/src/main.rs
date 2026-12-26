//! `kanz-relay <at> <to>`: a bad network between two computers. What it does is told on its standard
//! input, one line for each:
//!
//! ```text
//! cut-after 1000 /v1/copy/file
//! silent-after 0 /v1/copy/log
//! wait 200
//! late 2000 /v1/assign
//! lose /v1/assign
//! rules
//! cut
//! close
//! hold
//! open
//! ```
//!
//! `cut-after`, `silent-after`, `wait` and `late` take the bytes or the milliseconds, and then a text that
//! the first line of the request has to have. `wait` is for each part of the answer, and `late` for the
//! request. `lose` takes the text alone: such a request gets nowhere. Each
//! one is added to those before. `rules` forgets them all.

use std::io::BufRead;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Duration;

use kanz_relay::{Does, Relay, Rule};

const USAGE: &str = "kanz-relay <address to listen at> <address of the main server>";

/// A rule as it is written on a line.
fn rule(line: &str) -> Option<Rule> {
    let mut words = line.split_whitespace();
    let what = words.next()?;
    let mut number = || words.next()?.parse().ok();
    let does = match what {
        "cut-after" => Does::CutsAfter(number()?),
        "silent-after" => Does::IsSilentAfter(number()?),
        "wait" => Does::Waits(Duration::from_millis(number()?)),
        "late" => Does::ComesLate(Duration::from_millis(number()?)),
        "lose" => Does::Loses,
        _ => return None,
    };
    let of = words.next().unwrap_or_default();
    words.next().is_none().then(|| Rule::always(of, does))
}

fn main() -> ExitCode {
    let all: Vec<_> = std::env::args().skip(1).collect();
    let read = |text: &String| text.parse::<SocketAddr>().ok();
    let [at, to] = all.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let (Some(at), Some(to)) = (read(at), read(to)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let relay = match Relay::start_at(at, to) {
        Ok(relay) => relay,
        Err(error) => {
            eprintln!("{at} cannot be used: {error}.");
            return ExitCode::FAILURE;
        }
    };
    println!("{}", relay.address());
    let mut rules = Vec::new();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        match line.trim() {
            "" => {}
            "cut" => relay.cut(),
            "close" => relay.close(),
            "hold" => relay.hold(),
            "open" => relay.open(),
            "rules" => {
                rules.clear();
                relay.set([]);
            }
            line => match rule(line) {
                Some(rule) => {
                    rules.push(rule);
                    relay.set(rules.clone());
                }
                None => eprintln!("This is no line it knows: {line}"),
            },
        }
    }
    ExitCode::SUCCESS
}
