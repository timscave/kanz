//! What a person hears when the budget file of a copy is damaged or gone, until another one comes from the
//! main server (R4 in `docs/architecture/sync.md`). It is written once, here, and is the same in the page, in
//! `kanz status`, over MCP and in a refusal.

use std::path::PathBuf;

use kanz_ops::{Code, Problem};
use kanz_store::last_whole;

use crate::commands::held;
use crate::offline::behind;
use crate::{Commands, problem};

/// A budget file that is lost, and what there still is of the budget. Each sentence is true whatever the copy
/// waits for, so it promises only what the next sync brings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lost {
    /// There is no file. Otherwise it is damaged.
    pub is_gone: bool,
    /// How many changes wait. They are in `queue.db`, so they are not lost with it.
    pub queued: u32,
    /// Where the last whole budget is (R2).
    pub kept: Option<PathBuf>,
}

impl Lost {
    fn is(&self) -> &'static str {
        match self.is_gone {
            true => "gone",
            false => "damaged",
        }
    }

    /// The state in a sentence, with this in it.
    pub fn in_the_state(&self, text: &str) -> String {
        format!("{text}, and the budget file here is {}", self.is())
    }

    /// What it is, that the changes are safe, and where a whole budget is.
    pub fn says(&self) -> String {
        let comes = "comes by itself once this computer syncs again.";
        let next = match self.queued {
            0 => format!("A new one {comes}"),
            1 => format!("The change that waits is safe, and a new file {comes}"),
            many => format!("The {many} changes that wait are safe, and a new file {comes}"),
        };
        let kept = self.kept.as_ref().map_or(String::new(), |kept| {
            format!(" A whole one is kept in {}.", kept.display())
        });
        format!(
            "The budget file on this computer is {}. {next}{kept}",
            self.is()
        )
    }
}

impl Commands {
    /// What there is to say of the budget file of this copy, whichever file is served. Nothing while it can be
    /// read, as far as anybody noticed, and nothing on a main server.
    pub fn lost(&self) -> Result<Option<Lost>, Problem> {
        let confirmed = self.confirmed();
        if !confirmed.is_copy() {
            return Ok(None);
        }
        // Under an `offline.db` nobody reads it, so something may have happened to it that nobody came upon yet.
        let is_here = confirmed.needs_a_budget().is_ok() && !confirmed.is_damaged();
        if is_here {
            return Ok(None);
        }
        let waiting = held(&self.machine).how_many_wait().map_err(problem)?;
        Ok(Some(Lost {
            is_gone: !confirmed.path().exists(),
            queued: waiting.queued,
            kept: last_whole(confirmed.path(), confirmed.identity()),
        }))
    }

    /// Refuses to make this `offline.db` again when it is the last whole budget: there is nothing to make
    /// another one of, so it stays as it is until the main server answers.
    pub fn may_be_made_again(&self) -> Result<(), Problem> {
        if !self.is_offline() || self.is_damaged() || !self.confirmed().has_lost_its_file() {
            return Ok(());
        }
        let says = self.lost()?.map(|lost| lost.says());
        let refused = Problem {
            code: Code::NoBudget,
            ..behind()
        };
        Err(refused.next(says.unwrap_or_default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_is_lost_and_what_is_safe() {
        let lost = |is_gone, queued, kept: Option<&str>| Lost {
            is_gone,
            queued,
            kept: kept.map(PathBuf::from),
        };
        for (lost, says) in [
            (
                lost(false, 2, Some("/data/offline.db")),
                "The budget file on this computer is damaged. The 2 changes that wait are safe, and a \
                 new file comes by itself once this computer syncs again. A whole one is kept in \
                 /data/offline.db.",
            ),
            (
                lost(true, 1, None),
                "The budget file on this computer is gone. The change that waits is safe, and a new \
                 file comes by itself once this computer syncs again.",
            ),
            (
                lost(false, 0, None),
                "The budget file on this computer is damaged. A new one comes by itself once this \
                 computer syncs again.",
            ),
        ] {
            assert_eq!(lost.says(), says);
        }
        let text = lost(false, 2, None).in_the_state("Offline, 2 changes queued");
        assert_eq!(
            text,
            "Offline, 2 changes queued, and the budget file here is damaged"
        );
    }
}
