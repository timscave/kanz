//! `kanz promote`: a copy takes the place of its main server ("Making a copy the main server" in
//! `docs/architecture/sync.md`). It works on the files, with no server on them, and never without a person
//! who said so.

use std::sync::Arc;

use kanz_commands::sync::Synced;
use kanz_commands::{Commands, DATA_FORMAT, Heard, Hello, Holds, is_possible, problem};
use kanz_ops::{Code, Problem};
use kanz_store::{Last, Waiting};
use serde::Serialize;

use crate::around::Around;
use crate::client::Trouble;
use crate::follower::client;
use crate::join::{count, many, says};
use crate::old;

/// What the person said.
#[derive(Clone, Copy, Debug, Default)]
pub struct Yes {
    pub yes: bool,
    /// The main server answers, and they want it all the same.
    pub even_if_it_answers: bool,
}

/// What a person has to know before they say yes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct About {
    /// The main server that this copy follows. Nothing on one that another machine took the place of.
    pub main: Option<Main>,
    /// When this copy last had everything the main server had.
    pub synced: Option<Synced>,
    /// How many changes came from the main server and are not in the budget here, as after a power cut (R10).
    /// It may have more.
    pub missing: u64,
    /// How many changes wait here. They are made in the budget here.
    pub queued: u32,
    pub conflicts: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Main {
    pub address: String,
    pub answers: bool,
    /// How many changes it has that are not here. Nothing when nobody knows.
    pub not_here: Option<u64>,
}

/// The old main server, when there is one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Old {
    /// It is none any more, and knows it.
    Stopped,
    /// It has nothing to do with this budget any more.
    Elsewhere,
    /// It answers, and does not take this computer any more. So nobody can tell it.
    Refuses,
    /// It was not reached. This computer tells it once it answers.
    NotToldYet,
    /// It is a main server of the same budget too. A person has to choose.
    StillOne,
    /// A person made it the main server again after this one. So this one just stopped.
    TookItBack,
}

/// What was done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Promoted {
    pub did: String,
    /// The backup from right before.
    pub kept: Option<String>,
    pub old: Option<Old>,
    /// How many changes still wait here, such as for room on the disk.
    pub queued: u32,
    pub conflicts: u32,
    /// What to do next, in order.
    pub steps: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Promotion {
    Done(Promoted),
    /// Nothing was changed. The person has to say yes to this first.
    Asks(About, Problem),
}

/// How the main server that this copy follows is.
enum There {
    Silent,
    /// It has as many changes that are not here.
    Has(u64),
    /// It answers, and is no main server of the history here, or nobody can know.
    Other(&'static str),
}

fn waiting(commands: &Commands) -> Result<Waiting, Problem> {
    commands.machine().how_many_wait().map_err(problem)
}

/// Makes this machine the main server of the budget that it has. Nobody else may have the budget.
pub async fn promote(
    commands: &Commands,
    around: Arc<dyn Around>,
    yes: Yes,
) -> Result<Promotion, Problem> {
    let holds = commands.holds()?;
    if holds.follows.is_none() && !holds.standing.was_replaced() {
        let done = is_already(commands, around, yes.yes).await;
        return done.map(Promotion::Done);
    }
    if !holds.is_here {
        return Err(not_here(commands, &holds)?);
    }
    let (hello, answers) = match &holds.follows {
        Some(follows) => match client(Arc::clone(&around), &follows.main) {
            // Both versions that the machine had (R42).
            Ok(client) => {
                let (last, known) = (holds.last.as_ref(), holds.last_known());
                let says = says(&holds);
                client.hello_of_anything(&says, last, known.as_ref()).await
            }
            Err(trouble) => (Err(trouble), false),
        },
        None => (Err(Trouble::Silent), false),
    };
    let there = how_it_is(&holds, &hello, answers);
    let before = waiting(commands)?;
    let asked = About {
        main: holds.follows.as_ref().map(|follows| Main {
            address: follows.main.address.clone(),
            answers: !matches!(there, There::Silent),
            not_here: match there {
                There::Has(count) => Some(count),
                There::Silent | There::Other(_) => None,
            },
        }),
        synced: Option::zip(holds.last.as_ref(), holds.synced_at).map(|(last, at)| Synced {
            version: last.version,
            when: commands.moment(at),
        }),
        missing: missing(&holds),
        queued: before.queued,
        conflicts: before.conflicts,
    };
    let is_silent = matches!(there, There::Silent);
    if !(yes.yes && (is_silent || yes.even_if_it_answers)) {
        let problem = asks(&asked, &there);
        return Ok(Promotion::Asks(asked, problem));
    }
    let above = hello.as_ref().map_or(0, |hello| known_of(hello, &holds));
    let did = match &asked.main {
        Some(main) => format!("Became the main server, in the place of {}", main.address),
        None => "Became the main server again".to_owned(),
    };
    let kept = commands.take_over(above, &did)?;
    let address = asked.main.as_ref().map(|main| main.address.as_str());
    let old = match address {
        Some(_) => Some(tell(commands, around, false).await?),
        None => None,
    };
    let after = waiting(commands)?;
    Ok(Promotion::Done(Promoted {
        did: did_it(old, before, after),
        kept: Some(kept.display().to_string()),
        old,
        queued: after.queued,
        conflicts: after.conflicts,
        steps: steps(address, old, after),
    }))
}

/// `queue.db` has the last version that came before `kanz.db` gets it, and a power cut can come in between.
fn missing(holds: &Holds) -> u64 {
    let version = |last: Option<&Last>| last.map_or(0, |last| last.version);
    let came = version(holds.follows.as_ref().and_then(|one| one.last.as_ref()));
    came.saturating_sub(version(holds.last.as_ref()))
}

/// The count that the main server named, when it is one of the budget here.
fn known_of(hello: &Hello, holds: &Holds) -> i64 {
    let is_its_budget = holds.standing.budget.as_deref() == Some(hello.budget.as_str());
    match is_its_budget && is_possible(hello.replaced, count(holds)) {
        true => hello.replaced,
        false => 0,
    }
}

/// One that was cut after it became the main server does what is left, and says what to do next. On any
/// other main server nothing is left. `stays` is whether the person says that this one stays, where another
/// one is a main server too.
async fn is_already(
    commands: &Commands,
    around: Arc<dyn Around>,
    stays: bool,
) -> Result<Promoted, Problem> {
    let before = waiting(commands)?;
    // What cannot be made is counted.
    let _ = commands.make_what_waits();
    let after = waiting(commands)?;
    let told = commands.whom_to_tell()?.map(|told| told.old.main.address);
    let old = match told {
        Some(_) => Some(tell(commands, around, stays).await?),
        None => None,
    };
    let is_it = match old {
        Some(Old::TookItBack) => STOPPED,
        _ => "This computer is the main server already.",
    };
    Ok(Promoted {
        did: format!("{is_it}{}", made(before, after)),
        kept: None,
        old,
        queued: after.queued,
        conflicts: after.conflicts,
        steps: match &told {
            Some(address) => steps(Some(address), old, after),
            None => Vec::new(),
        },
    })
}

fn not_here(commands: &Commands, holds: &Holds) -> Result<Problem, Problem> {
    let problem = Problem::new(
        Code::NoBudget,
        "The budget is not on this computer, so it cannot be the main server.",
    );
    if holds.follows.is_none() {
        return Ok(problem.next("Restore a backup on the computer that is the main server now."));
    }
    let lost = commands
        .lost()?
        .map_or(String::new(), |lost| format!("{} ", lost.says()));
    Ok(problem.next(format!(
        "{lost}If the main server is lost, promote another copy, or restore a backup of it in an empty folder \
         with `kanz --data-dir <folder> backups restore <file>`."
    )))
}

const NO_MAIN_SERVER: &str = "answers, and is not the main server any more. If another computer is, connect to \
     that one instead";

fn how_it_is(holds: &Holds, hello: &Result<Hello, Trouble>, answers: bool) -> There {
    let hello = match hello {
        Ok(hello) => hello,
        Err(Trouble::Silent) if !answers => return There::Silent,
        // It may be busy, or something else is there.
        Err(Trouble::Silent) => {
            return There::Other(
                "answers, and not as a main server does, so nobody knows what it has that is not here",
            );
        }
        Err(Trouble::Unauthorized) => {
            return There::Other(
                "answers, and does not take this computer any more. So nobody knows what it has that is not \
                 here, and it cannot be told. It may go on as a main server until you connect it to this one \
                 or turn it off",
            );
        }
        Err(Trouble::Replaced) => return There::Other(NO_MAIN_SERVER),
        Err(Trouble::Full) => {
            return There::Other(
                "answers that its disk is full, so nobody knows what it has that is not here",
            );
        }
    };
    if holds.standing.budget.as_deref() != Some(hello.budget.as_str()) {
        return There::Other("answers, and has another budget");
    }
    if !hello.current || hello.replaced < count(holds) {
        return There::Other(NO_MAIN_SERVER);
    }
    if !hello.known || hello.format != DATA_FORMAT {
        return There::Other("answers, and has changes that this computer cannot get from it");
    }
    let here = holds.last.as_ref().map_or(0, |last| last.version);
    There::Has(hello.version.saturating_sub(here))
}

fn sentence(queued: u32, conflicts: u32) -> String {
    let mut text = String::new();
    match queued {
        0 => {}
        1 => text.push_str(" 1 change is queued, and is made here."),
        queued => text.push_str(&format!(" {queued} changes are queued, and are made here.")),
    }
    match conflicts {
        0 => {}
        1 => text.push_str(" 1 conflict stays in the list."),
        conflicts => text.push_str(&format!(" {conflicts} conflicts stay in the list.")),
    }
    text
}

/// What the person has to say yes to.
fn asks(asked: &About, there: &There) -> Problem {
    let waits = sentence(asked.queued, asked.conflicts);
    let Some(main) = &asked.main else {
        return Problem::new(
            Code::NeedsChoice,
            format!(
                "This computer was the main server until another one took its place. It would be the main \
                 server again, with the budget as it is here. What was changed on the other one since is not \
                 here.{waits}"
            ),
        )
        .next(
            "To go on with the budget of the other one, make a file there with `kanz devices add` and \
             connect to it. To make this one the main server all the same, run `kanz promote --yes`.",
        );
    };
    let address = &main.address;
    let synced = match &asked.synced {
        Some(synced) => format!("This copy was last synced {}.", synced.when.text),
        None => "Nobody knows when this copy was last synced.".to_owned(),
    };
    let there_is = match there {
        There::Silent => format!(
            "The main server at {address} does not answer. What was changed there since is not here."
        ),
        There::Has(0) => {
            format!("The main server at {address} answers, and has nothing that is not here.")
        }
        There::Has(count) => {
            let count = usize::try_from(*count).unwrap_or(usize::MAX);
            let (is, that) = match count {
                1 => ("is", "it"),
                _ => ("are", "them"),
            };
            format!(
                "The main server at {address} answers, and has {} that {is} not here. `kanz sync now` gets \
                 {that}.",
                many(count, "change")
            )
        }
        There::Other(how) => format!("The computer at {address} {how}."),
    };
    let missing = match (there, asked.missing) {
        // They are among those that it has.
        (There::Has(_), _) | (_, 0) => String::new(),
        (_, 1) => {
            " 1 change that came from it before is not in the budget here, as after a power cut."
                .to_owned()
        }
        (_, missing) => format!(
            " {missing} changes that came from it before are not in the budget here, as after a power cut."
        ),
    };
    let next = match there {
        There::Silent => {
            "To make this computer the main server, run `kanz promote --yes`. The old one stops once this one \
             reaches it."
        }
        There::Has(_) => {
            "There can be one main server. To make it this computer all the same, run `kanz promote --yes \
             --even-if-it-answers`. The other one stops then. What only it has comes into its list of \
             conflicts once you connect it to this one."
        }
        There::Other(_) => {
            "To make this computer the main server all the same, run `kanz promote --yes \
             --even-if-it-answers`. What only the other one has comes into its list of conflicts once \
             you connect it to this one."
        }
    };
    Problem::new(
        Code::NeedsChoice,
        format!("{synced} {there_is}{missing}{waits}"),
    )
    .next(next)
}

/// What became of the changes that waited.
fn made(before: Waiting, after: Waiting) -> String {
    let refused = after.conflicts.saturating_sub(before.conflicts);
    let made = before.queued.saturating_sub(after.queued + refused);
    let mut text = String::new();
    match made {
        0 => {}
        1 => text.push_str(" 1 change that was queued is in the budget."),
        made => text.push_str(&format!(
            " {made} changes that were queued are in the budget."
        )),
    }
    match refused {
        0 => {}
        1 => text.push_str(" 1 did not fit, and is in the list of conflicts."),
        refused => text.push_str(&format!(
            " {refused} did not fit, and are in the list of conflicts."
        )),
    }
    match after.queued {
        0 => {}
        1 => text
            .push_str(" 1 could not be made now. It is kept, and the next start tries it again."),
        queued => text.push_str(&format!(
            " {queued} could not be made now. They are kept, and the next start tries them again."
        )),
    }
    text
}

const STOPPED: &str = "This computer is not the main server any more. The old one was made the main server again \
     after it, and goes on.";

fn did_it(old: Option<Old>, before: Waiting, after: Waiting) -> String {
    let is_it = match old {
        Some(Old::TookItBack) => STOPPED,
        _ => "This computer is the main server now.",
    };
    format!("{is_it}{}", made(before, after))
}

/// Tells the old main server at once, so that the two are never main servers together for longer than
/// that takes. `stays` is whether the person says that this one stays when the other one is one too.
async fn tell(commands: &Commands, around: Arc<dyn Around>, stays: bool) -> Result<Old, Problem> {
    // Once more when the count here went above the one there.
    for _ in 0..2 {
        let Some(told) = commands.whom_to_tell()? else {
            return Ok(Old::Stopped);
        };
        let hello = match old::asks(Arc::clone(&around), &told).await {
            Ok(hello) => hello,
            Err(trouble) => {
                return Ok(match old::of_none(trouble) {
                    Heard::Refuses => Old::Refuses,
                    _ => Old::NotToldYet,
                });
            }
        };
        match commands.old_main_said(&told, &hello)? {
            Heard::Knows => return Ok(Old::Stopped),
            Heard::Elsewhere => return Ok(Old::Elsewhere),
            Heard::Refuses => return Ok(Old::Refuses),
            Heard::Two if stays && commands.stays_the_main_server(&hello)? => {}
            Heard::Two => return Ok(Old::StillOne),
            Heard::Raised => {}
            Heard::Stopped => return Ok(Old::TookItBack),
            Heard::NotYet => return Ok(Old::NotToldYet),
        }
    }
    Ok(Old::NotToldYet)
}

fn steps(old_address: Option<&str>, old: Option<Old>, after: Waiting) -> Vec<String> {
    let mut steps = match (old_address, old) {
        (Some(address), Some(Old::TookItBack)) => vec![format!(
            "You can look at the budget here, and change nothing. To go on with the main server at {address}, \
             make a file there with `kanz devices add`, and run `kanz connect <file>` here. To make this \
             computer the main server all the same, run `kanz promote --yes` here once more."
        )],
        (address, old) => of_the_main_server(address, old),
    };
    if after.conflicts > 0 {
        steps.push("`kanz conflicts list` has the changes that you still choose about.".to_owned());
    }
    steps
}

fn of_the_main_server(old_address: Option<&str>, old: Option<Old>) -> Vec<String> {
    let mut steps = vec![
        "Give this computer an address on your private network, under `[network]` in kanz.toml, and start \
         Kanz here. `kanz service install` has it run by itself."
            .to_owned(),
        "For each other computer, make a file here with `kanz devices add <name> --to <file>`, bring it \
         there, and run `kanz connect <file>`. The files of the old main server do not work here. What waits \
         on such a computer is sent to this one. Changes that are not here come into its list of conflicts."
            .to_owned(),
    ];
    if let Some(address) = old_address {
        steps.push(match old {
            Some(Old::Stopped) => format!(
                "The computer at {address} is not the main server any more, and knows it. To go on using it, \
                 connect it like the others."
            ),
            Some(Old::Elsewhere) => format!(
                "The computer at {address} has nothing to do with this budget any more. If the old main server \
                 is somewhere else now, change nothing there, and connect it like the others."
            ),
            Some(Old::Refuses) => format!(
                "The computer at {address} answers, and does not take this one any more. So it cannot be \
                 told, and may go on as a main server. Connect it like the others, or turn it off."
            ),
            Some(Old::StillOne) => format!(
                "The computer at {address} is a main server of this budget too. To keep this one, run `kanz \
                 promote --yes` here once more: the other one stops then. To keep the other one, make a file \
                 there with `kanz devices add`, and connect this one with it."
            ),
            Some(Old::NotToldYet | Old::TookItBack) | None => format!(
                "The old main server at {address} does not know it yet. This computer tells it once it \
                 answers, and it stops then. Change nothing there before. To go on using it, connect it like \
                 the others: what only it has comes into its list of conflicts."
            ),
        });
    } else {
        steps.push(
            "The computer that was the main server until now does not know it yet. Change nothing there, and \
             connect it like the others."
                .to_owned(),
        );
    }
    steps
}
