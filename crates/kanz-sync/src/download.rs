//! The whole budget as it comes from the main server. It is written beside the one here, unpacked,
//! checked and closed, and only then put in its place, while nothing is served (R4).

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use flate2::write::GzDecoder;
use hyper::body::Bytes;
use kanz_commands::{Commands, Holds, TheInputs, Unopened, problem};
use kanz_ops::{Code, Problem};
use kanz_store::{
    Follows, Last, MainServer, Replacement, Store, StoreError, Waiting, coming_file, new_file,
    remove_whole, step,
};
use tokio::sync::{Mutex, OwnedMutexGuard};

use crate::around::away;
use crate::client::{Client, Says, Trouble};

/// The largest budget that is taken, as it is on the disk. What is sent is packed, and little of it
/// could become more than the disk has.
const LARGEST: u64 = 1 << 30;

/// Why there is no budget to put in the place of the one here. That one was not touched.
#[derive(Debug)]
pub(crate) enum Failed {
    /// It did not come whole, or not at all.
    Trouble(Trouble),
    /// It came whole and does not add up.
    Damaged,
    /// There is no room for it here.
    Full,
    /// Something else on this machine.
    Here {
        problem: Problem,
        /// Whether the main server had made the file for it.
        was_asked: bool,
    },
}

impl Failed {
    fn here(problem: Problem) -> Self {
        Self::Here {
            problem,
            was_asked: true,
        }
    }
}

impl From<StoreError> for Failed {
    fn from(error: StoreError) -> Self {
        match error {
            error if error.is_full() => Self::Full,
            error if error.is_damage() => Self::Damaged,
            error => Self::here(problem(error)),
        }
    }
}

impl From<io::Error> for Failed {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            // Of what unpacks it.
            ErrorKind::InvalidInput
            | ErrorKind::InvalidData
            | ErrorKind::UnexpectedEof
            | ErrorKind::WriteZero => Self::Damaged,
            _ => StoreError::from(error).into(),
        }
    }
}

/// One budget is written at a time. Whoever gave one up may still be writing it.
pub(crate) type Alone = Arc<Mutex<()>>;

/// The file beside the budget here. It is removed when nobody has a use for it any more, and only then
/// the next one may be written.
struct Beside {
    path: PathBuf,
    _alone: OwnedMutexGuard<()>,
}

impl Drop for Beside {
    fn drop(&mut self) {
        let _ = remove_whole(&self.path);
    }
}

/// A budget that came whole and adds up, closed.
pub(crate) struct Coming {
    beside: Beside,
    identity: String,
    pub(crate) last: Option<Last>,
    /// Whether it has all of the history that this machine had.
    same_history: bool,
    /// The versions of this machine that it was compared with for that.
    had: Vec<Last>,
}

impl Coming {
    /// Whether it still has all of it. Somebody may have changed something here while it was on its way.
    fn has_all_of(&self, holds: &Holds) -> bool {
        let mut last = holds.last.iter().cloned().chain(holds.last_known());
        self.same_history && last.all(|one| self.had.contains(&one))
    }
}

/// The file while it is written.
struct Making {
    unpacked: GzDecoder<Limited>,
    beside: Beside,
}

/// A file that may only get so large.
struct Limited {
    file: File,
    left: u64,
}

impl Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() as u64 > self.left {
            return Err(ErrorKind::InvalidData.into());
        }
        let written = self.file.write(bytes)?;
        self.left -= written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Makes the file that is written, for its owner alone.
fn make(to: &Path) -> Result<File, Failed> {
    remove_whole(to)?;
    let made = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(to);
    Ok(made?)
}

impl Making {
    fn begin(beside: Beside, largest: u64) -> Result<Self, Failed> {
        let file = make(&beside.path)?;
        let left = largest;
        let unpacked = GzDecoder::new(Limited { file, left });
        Ok(Self { unpacked, beside })
    }

    fn write(mut self, part: &Bytes) -> Result<Self, Failed> {
        self.unpacked.write_all(part)?;
        Ok(self)
    }

    /// After the last part.
    fn end(self) -> Result<Beside, Failed> {
        self.unpacked.finish()?;
        Ok(self.beside)
    }
}

/// What the file is to be compared with.
#[derive(Clone, Debug)]
pub(crate) struct Expected {
    /// The budget that hello named.
    pub(crate) budget: String,
    /// The replacement count that it named.
    pub(crate) count: i64,
    /// The versions that this machine had, of the same budget: the last one of its file, and a later one that it
    /// knows of. The history is another one when the file that comes lacks one of them.
    pub(crate) had: Vec<Last>,
}

/// Looks at a file that came whole: whose it is, and whether it adds up.
fn look(beside: Beside, expected: &Expected) -> Result<Coming, Failed> {
    let store = Store::open_copy(&beside.path, None)?;
    if store.identity() != expected.budget || store.replaced() > expected.count {
        // Another one is served there by now, or it was replaced since, and hello says so.
        return Err(Failed::Trouble(Trouble::Silent));
    }
    if !store.check()?.problems.is_empty() || store.has_temporary_numbers()? {
        return Err(Failed::Damaged);
    }
    let mut same_history = !expected.had.is_empty();
    for one in &expected.had {
        same_history = same_history && store.has(one)?;
    }
    let last = store.last()?;
    let identity = store.identity().to_owned();
    store.close()?;
    step("the budget came");
    Ok(Coming {
        beside,
        identity,
        last,
        same_history,
        had: expected.had.clone(),
    })
}

/// Gets the budget of a main server, for the machine whose budget is at `budget`. Given up at any time,
/// nothing is left of it.
pub(crate) async fn download(
    client: Client,
    says: Says,
    budget: PathBuf,
    expected: Expected,
    alone: Alone,
) -> Result<Coming, Failed> {
    let stopped = || {
        Failed::here(Problem::new(
            Code::Internal,
            "Kanz stopped in the middle of it.",
        ))
    };
    let beside = Beside {
        path: coming_file(&budget),
        _alone: alone.lock_owned().await,
    };
    // First, so that nobody makes a file there that has no place here.
    let around = client.around();
    let begun = away(&*around, move || Making::begin(beside, LARGEST)).await;
    let mut making = begun.ok_or_else(stopped)?.map_err(|failed| match failed {
        Failed::Here { problem, .. } => Failed::Here {
            problem,
            was_asked: false,
        },
        failed => failed,
    })?;
    let mut parts = client.file(&says).await.map_err(Failed::Trouble)?;
    // A cut ends this function, and with it the file.
    while let Some(part) = parts.next().await.map_err(Failed::Trouble)? {
        // Each part by itself: nobody waits for the network where the files are worked on.
        let written = away(&*around, move || making.write(&part)).await;
        making = written.ok_or_else(stopped)??;
    }
    let looked = away(&*around, move || look(making.end()?, &expected)).await;
    looked.ok_or_else(stopped)?
}

/// How a budget that came takes the place of the one here.
pub(crate) struct Put {
    pub(crate) main: MainServer,
    /// The join by which this machine followed when the budget was asked for. Nothing on one that was no
    /// copy. When it is another one by now, nothing is replaced.
    pub(crate) joined: Option<String>,
    /// The replacement count of the main server.
    pub(crate) count: i64,
    /// Whether `queue.db` is about the budget that goes. Then it is kept beside that one.
    pub(crate) keeps_the_queue: bool,
    /// What was here when nobody was asked about it, since it was no budget yet. When one was started since,
    /// nothing is replaced. Nothing for the same budget: what only this machine has is kept, also what was
    /// changed since.
    pub(crate) compared: Option<Option<Last>>,
    /// For the admin log.
    pub(crate) did: String,
}

/// Something was changed here since the comparison, or since the budget was asked for, so nothing was
/// done.
pub(crate) fn changed() -> Problem {
    Problem::new(
        Code::Stale,
        "The budget here was changed in the meantime, so nothing was done.",
    )
    .next("Connect again.")
}

/// Where in `backups/` it is, what was here before.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    /// The budget. Nothing when its file was gone, or when it was never started: nobody misses that one.
    pub(crate) budget: Option<PathBuf>,
    /// `queue.db`, when it was about that one and something waited in it.
    pub(crate) queue: Option<PathBuf>,
    /// How many changes are in the list of conflicts since then: the main server does not have them.
    pub(crate) only_here: u32,
}

/// Puts a budget that came in the place of the one here, while nothing is served. Answers with where the
/// old one is kept.
pub(crate) fn put(
    commands: Commands,
    coming: &Coming,
    by: &Put,
) -> (Result<Kept, Problem>, Result<Commands, Box<Unopened>>) {
    // Nobody else has the budget now, so this stays as it is until it is closed.
    let is_as_it_was = |holds: &Holds| {
        let compared = by.compared.as_ref();
        let is_the_same = compared.is_none_or(|compared| holds.last == *compared);
        holds.joined == by.joined && is_the_same
    };
    let (is_missed, has_all) = match commands.holds() {
        Ok(holds) if is_as_it_was(&holds) => (
            holds.is_started || !holds.is_here,
            coming.has_all_of(&holds),
        ),
        Ok(_) => return (Err(changed()), Ok(commands)),
        Err(problem) => return (Err(problem), Ok(commands)),
    };
    let now = commands.clock().now();
    let closed = commands.close();
    let path = &closed.again.path;
    let replace = || {
        let when = now.name();
        // Somebody may have changed something here while the budget was on its way. Nobody can any more.
        let waiting = closed.machine().how_many_wait()?;
        let queue = match by.keeps_the_queue {
            true => Some(closed.machine().keep_a_copy(path, &when)?),
            false => None,
        };
        fs::rename(&coming.beside.path, new_file(path))?;
        let follows = Follows {
            main: by.main.clone(),
            last: coming.last.clone(),
        };
        let replacement = Replacement {
            identity: &coming.identity,
            replaced: by.count,
            apart: (!has_all).then_some(&TheInputs as _),
            here: Some(&closed.place),
            follows: Some(&follows),
            queue: queue.as_deref(),
            at: now.at,
            did: &by.did,
        };
        let aside: Vec<_> = closed
            .machine()
            .aside()?
            .into_iter()
            .map(|row| row.id)
            .collect();
        let budget = closed.machine().replace(path, &replacement, &when)?;
        let mut new = closed.machine().aside()?;
        // As the list counts them. What waits for another one is a part of that choice.
        new.retain(|row| !aside.contains(&row.id) && row.waits_for.is_empty());
        Ok(Kept {
            only_here: u32::try_from(new.len()).unwrap_or(u32::MAX),
            budget: budget.filter(|_| is_missed),
            queue: queue.filter(|_| waiting != Waiting::default()),
        })
    };
    let replaced = replace();
    let next = closed.open();
    let replaced = match replaced {
        // It was finished just now, as the file was opened.
        Err(StoreError::Decided(_)) if next.is_ok() => Ok(Kept::default()),
        replaced => replaced.map_err(problem),
    };
    (replaced, next)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::LazyLock;

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use jiff::tz::TimeZone;
    use kanz_commands::sample::seed;
    use kanz_commands::{Clock, Limits};
    use kanz_store::{REAL_NUMBERS_END, copy_file};

    use super::*;

    fn beside(path: &Path) -> Beside {
        Beside {
            path: path.to_owned(),
            _alone: Alone::default().try_lock_owned().unwrap(),
        }
    }

    /// Unpacks what is sent in parts.
    fn unpacked(sent: &[u8], largest: u64) -> Result<Vec<u8>, Failed> {
        let folder = tempfile::tempdir().unwrap();
        let to = folder.path().join("kanz.db.coming");
        let mut making = Making::begin(beside(&to), largest)?;
        for part in sent.chunks(100) {
            making = match making.write(&Bytes::copy_from_slice(part)) {
                Ok(making) => making,
                Err(failed) => {
                    assert!(!to.exists(), "nothing is left of it");
                    return Err(failed);
                }
            };
        }
        let made = making.end().map(|_beside| fs::read(&to).unwrap());
        assert!(!to.exists(), "nobody had a use for it");
        made
    }

    #[test]
    fn a_file_is_whole_or_it_is_an_error() {
        let content: Vec<u8> = (0..200_000_u32).flat_map(u32::to_le_bytes).collect();
        let mut packed = GzEncoder::new(Vec::new(), Compression::default());
        packed.write_all(&content).unwrap();
        let packed = packed.finish().unwrap();
        assert_eq!(unpacked(&packed, LARGEST).unwrap(), content);

        let half = unpacked(&packed[..packed.len() / 2], LARGEST);
        assert!(matches!(half, Err(Failed::Damaged)), "{half:?}");
        let last = unpacked(&packed[..packed.len() - 1], LARGEST);
        assert!(matches!(last, Err(Failed::Damaged)), "{last:?}");
        let mut other = packed.clone();
        *other.last_mut().unwrap() ^= 1;
        let other = unpacked(&other, LARGEST);
        assert!(matches!(other, Err(Failed::Damaged)), "{other:?}");
        let more = [&packed[..], b"more"].concat();
        let more = unpacked(&more, LARGEST);
        assert!(matches!(more, Err(Failed::Damaged)), "{more:?}");
        let html = unpacked(b"<html></html>", LARGEST);
        assert!(matches!(html, Err(Failed::Damaged)), "{html:?}");
    }

    /// A few bytes can stand for more than the disk has.
    #[test]
    fn what_becomes_too_large_is_not_unpacked_to_its_end() {
        let mut packed = GzEncoder::new(Vec::new(), Compression::best());
        packed.write_all(&vec![0; 1 << 20]).unwrap();
        let packed = packed.finish().unwrap();
        assert!(packed.len() < 2000);
        assert!(unpacked(&packed, 1 << 20).is_ok());
        let failed = unpacked(&packed, (1 << 20) - 1);
        assert!(matches!(failed, Err(Failed::Damaged)), "{failed:?}");
    }

    /// The whole budget is in it, before anyone knows whether it is taken.
    #[test]
    fn the_file_is_the_owners_alone_from_its_first_byte() {
        let folder = tempfile::tempdir().unwrap();
        let to = folder.path().join("kanz.db.coming");
        let is_alone = || {
            make(&to).unwrap();
            assert_eq!(to.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        };
        is_alone();
        // Whatever is left of another one goes first, with who may read it.
        fs::set_permissions(&to, fs::Permissions::from_mode(0o644)).unwrap();
        is_alone();
    }

    /// Nobody makes a budget for a machine that has no place for it.
    #[tokio::test]
    async fn the_place_is_made_before_anyone_is_asked() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join("kanz.db.coming/x")).unwrap();
        let nobody = crate::Address::read("http://127.0.0.1:1").unwrap();
        let expected = Expected {
            budget: "one".into(),
            count: 0,
            had: Vec::new(),
        };
        let budget = folder.path().join("kanz.db");
        let client = Client::new(crate::computer(), nobody, "token".into());
        let failed = download(client, Says::default(), budget, expected, Alone::default()).await;
        let failed = failed.map(|_| ()).unwrap_err();
        let was_asked = match &failed {
            Failed::Here { was_asked, .. } => *was_asked,
            _ => true,
        };
        assert!(!was_asked, "{failed:?}");
    }

    static SAMPLE: LazyLock<Vec<u8>> = LazyLock::new(|| {
        let folder = tempfile::tempdir().unwrap();
        let [there, copied] = ["kanz.db", "copied.db"].map(|name| folder.path().join(name));
        drop(seed(&there, TimeZone::UTC).unwrap());
        copy_file(&there, &copied).unwrap();
        fs::read(copied).unwrap()
    });

    /// The sample budget as it came, after this was done to it at the main server or on the way.
    fn came(changes: &str, expected: impl FnOnce(&mut Expected)) -> Result<Coming, Failed> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("kanz.db.coming");
        fs::write(&path, &*SAMPLE).unwrap();
        let store = Store::open_copy(&path, None).unwrap();
        (store.connection().execute_batch(changes)).unwrap();
        let mut as_expected = Expected {
            budget: store.identity().to_owned(),
            count: 0,
            had: store.last().unwrap().into_iter().collect(),
        };
        store.close().unwrap();
        expected(&mut as_expected);
        look(beside(&path), &as_expected)
    }

    #[test]
    fn a_budget_that_came_whole_says_what_it_has() {
        let last = |came: &Coming| came.last.as_ref().unwrap().version;
        let all = came("", |_| {}).unwrap();
        assert!(all.same_history && last(&all) > 100);
        let new = came("", |expected| expected.had.clear()).unwrap();
        assert!(!new.same_history);
        // The version that this machine had is there, and is another one.
        let other = came("", |expected| {
            expected.had[0].stamp = "another".into();
        });
        assert!(!other.unwrap().same_history);
        // One of the two is not enough.
        let one = came("", |expected| {
            let mut other = expected.had[0].clone();
            other.stamp = "another".into();
            expected.had.insert(0, other);
        });
        assert!(!one.unwrap().same_history);
        // It was replaced since that file was made, and nobody here has to know.
        assert!(came("", |expected| expected.count = 1).is_ok());
    }

    /// R54: a download that ends after this machine has joined another main server, or after it was
    /// changed when nobody was asked, replaces nothing.
    #[test]
    fn what_comes_too_late_takes_no_place() {
        let folder = tempfile::tempdir().unwrap();
        let [path, to] = ["kanz.db", "kanz.db.coming"].map(|name| folder.path().join(name));
        fs::write(&path, &*SAMPLE).unwrap();
        let clock = Clock::fixed(TimeZone::UTC, 1_797_325_920);
        let mut commands = Commands::open(&path, clock, Limits::default()).unwrap();
        let main = |address: &str| MainServer {
            address: address.to_owned(),
            token: "token".to_owned(),
        };
        let last = commands.holds().unwrap().last;
        let joins = |commands: &Commands, address: &str| {
            let follows = Follows {
                main: main(address),
                last: last.clone(),
            };
            assert!(commands.follow_main(&follows, 0, "Connected").unwrap());
            commands.holds().unwrap().joined
        };
        let first = joins(&commands, "http://100.64.0.10:4765");
        let second = joins(&commands, "http://100.64.0.11:4765");
        // Another join of the very same main server is another one too: somebody disconnected between.
        let third = joins(&commands, "http://100.64.0.11:4765");
        let coming = |identity: &str| {
            fs::write(&to, &*SAMPLE).unwrap();
            Coming {
                beside: beside(&to),
                identity: identity.to_owned(),
                last: last.clone(),
                same_history: true,
                had: last.clone().into_iter().collect(),
            }
        };
        let put_by = |commands: Commands, joined: &Option<String>, compared| {
            let by = Put {
                main: main("http://100.64.0.10:4765"),
                joined: joined.clone(),
                count: 0,
                keeps_the_queue: false,
                compared,
                did: "Got the whole budget from the main server again".to_owned(),
            };
            let identity = commands.holds().unwrap().standing.budget.unwrap();
            let (done, commands) = put(commands, &coming(&identity), &by);
            (done, commands.map_err(|failed| failed.problem).unwrap())
        };
        for (joined, compared) in [
            (&first, None),
            (&second, None),
            (&None, None),
            (&third, Some(None)),
        ] {
            let (done, next) = put_by(commands, joined, compared);
            assert_eq!(done.unwrap_err().code, Code::Stale);
            assert_eq!(next.holds().unwrap().joined, third);
            assert!(!folder.path().join("backups").exists());
            commands = next;
        }
        let (done, commands) = put_by(commands, &third, None);
        assert!(done.unwrap().budget.is_some_and(|kept| kept.is_file()));
        let joined = commands.holds().unwrap().joined;
        assert!(
            joined.is_some() && joined != third,
            "each has a name of its own"
        );
    }

    /// Between hello and the file the main server may have become another one. Hello says so next.
    #[test]
    fn a_budget_that_hello_did_not_name_is_not_taken() {
        let is_silence = |came: Result<Coming, Failed>| {
            let failed = came.map(|_| ()).unwrap_err();
            let is_it = matches!(failed, Failed::Trouble(Trouble::Silent));
            assert!(is_it, "{failed:?}");
        };
        is_silence(came("", |expected| expected.budget = "another".into()));
        is_silence(came("UPDATE budget SET replaced = 1", |_| {}));
        is_silence(came(
            "UPDATE budget SET replaced = 9223372036854775807",
            |_| {},
        ));
    }

    /// R4, R5: a figure that is wrong here would be believed, since it is the one of the main server.
    #[test]
    fn a_budget_that_does_not_add_up_is_not_taken() {
        let max = "(SELECT max(change_id) FROM applications)";
        let temporary = REAL_NUMBERS_END + 1;
        let changes = [
            "UPDATE category_months SET assigned = assigned + 1000 WHERE (category_id, month) IN
             (SELECT category_id, month FROM category_months WHERE assigned > 0 LIMIT 1)"
                .to_owned(),
            "DELETE FROM application_rows WHERE version = 100".to_owned(),
            // It adds up, and has a number that no main server gives.
            format!(
                "BEGIN; PRAGMA defer_foreign_keys = ON;
                 UPDATE changes SET id = {temporary} WHERE id = {max};
                 UPDATE applications SET change_id = {temporary} WHERE change_id = {max};
                 COMMIT"
            ),
        ];
        for change in changes {
            let came = came(&change, |_| {}).map(|_| ());
            let failed = came.expect_err(&change);
            assert!(matches!(failed, Failed::Damaged), "{change}: {failed:?}");
        }
        assert!(came("", |_| {}).is_ok());
    }
}
