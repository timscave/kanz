//! R2 and R46: what waits on a copy is in the budget that is shown there. What the budget has is counted from
//! the file, and what waits from `queue.db`.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use kanz_store::OFFLINE_FILE;
use tokio::time::Instant;

use crate::judge::{Ended, had_more_than_its_file};
use crate::ledger::{Asked, Look};
use crate::unknown::holds_nothing;

/// How long a copy that is alone may show a budget without what waits. A swap waits for the requests that have
/// the file, and none of them takes that long.
const SOON: Duration = Duration::from_secs(5);

/// An `offline.db` has all that waits, but for what has nothing left to do there. Says what is wrong. `over` are
/// the keys in `kanz.db`: a row can say so a moment later (R14).
pub fn lacks_nothing(
    folder: &Path,
    who: usize,
    look: &Look,
    over: &BTreeSet<String>,
    asked: &[Asked],
) -> Option<String> {
    let more = &look.more;
    let mut left: BTreeSet<_> = more.waited.difference(&more.keys).collect();
    left.retain(|key| !over.contains(*key));
    if left.is_empty() {
        return None;
    }
    // What does not fit there waits for the log (R25).
    if had_more_than_its_file(folder) {
        holds_nothing("what waits is not in a budget that is older than what the copy had");
        return None;
    }
    // It had nothing to do when it had its turn. Those after it may have changed that.
    let last = more.keys.iter().filter_map(|key| more.rows.get(key)).max();
    left.retain(|key| {
        let is_the_last = more.rows.get(*key) > last;
        if !is_the_last {
            holds_nothing("what waits is not in the budget, and others changed something after it");
        }
        is_the_last
    });
    let rows = Ended::waiting(folder, OFFLINE_FILE, who, |(key, ..)| left.contains(&key));
    rows.iter().find_map(|row| {
        let asked = asked.iter().find(|asked| asked.full == row.key)?;
        let wrong = row.is_wrong(asked)?;
        Some(format!("{asked} waits and is not in it: it {wrong}"))
    })
}

/// What waited when somebody last saw a `kanz.db` without it, and when that began.
#[derive(Default)]
pub struct Lacks(Option<(BTreeSet<String>, Instant)>);

impl Lacks {
    /// The same for a look at `kanz.db`, on a copy that is alone since then. Says what is wrong.
    pub fn is_too_long(
        &mut self,
        since: Option<Instant>,
        look: &Look,
        over: &BTreeSet<String>,
    ) -> Option<String> {
        let waits: BTreeSet<_> = look.more.waited.difference(over).cloned().collect();
        let Some(since) = since.filter(|_| !waits.is_empty()) else {
            self.0 = None;
            return None;
        };
        let before = self.0.take().filter(|(_, at)| *at >= since);
        let (keys, at) = match before {
            Some((keys, at)) => (keys.intersection(&waits).cloned().collect(), at),
            None => (waits, Instant::now()),
        };
        let is_wrong = !keys.is_empty() && at.elapsed() > SOON;
        let what = is_wrong.then(|| format!("{keys:?} wait since {:?}", at.elapsed()));
        self.0 = (!keys.is_empty()).then_some((keys, at));
        what
    }
}
