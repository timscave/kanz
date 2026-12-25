//! The whole budget as it comes from the main server. It is written beside the one here, unpacked,
//! checked and closed, and only then put in its place, while nothing is served (R4).

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use flate2::write::GzDecoder;
use hyper::body::Bytes;
use kanz_commands::{Commands, Unopened, problem};
use kanz_ops::{Code, Problem};
use kanz_store::{
    Follows, Last, MainServer, Replacement, Store, StoreError, coming_file, new_file, remove_whole,
    step,
};
use tokio::sync::{Mutex, OwnedMutexGuard, mpsc};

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
    Here(Problem),
}

impl From<StoreError> for Failed {
    fn from(error: StoreError) -> Self {
        match error {
            error if error.is_full() => Self::Full,
            error if error.is_damage() => Self::Damaged,
            error => Self::Here(problem(error)),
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

/// A budget that came whole and adds up, closed. It is removed when nobody puts it in its place.
pub(crate) struct Coming {
    path: PathBuf,
    identity: String,
    pub(crate) last: Option<Last>,
    /// Whether it has all of the history that this machine had.
    same_history: bool,
    _alone: OwnedMutexGuard<()>,
}

impl Drop for Coming {
    fn drop(&mut self) {
        let _ = remove_whole(&self.path);
    }
}

/// The file while it is written.
struct Making {
    path: PathBuf,
    alone: OwnedMutexGuard<()>,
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

/// A part of the file, or nothing after the last one. A sender that is gone without that was cut.
type Part = Option<Bytes>;

fn unpack(parts: &mut mpsc::Receiver<Part>, to: &Path, largest: u64) -> Result<(), Failed> {
    remove_whole(to)?;
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(to)?;
    let mut unpacked = GzDecoder::new(Limited {
        file,
        left: largest,
    });
    loop {
        match parts.blocking_recv() {
            Some(Some(part)) => unpacked.write_all(&part)?,
            Some(None) => break,
            None => return Err(Failed::Trouble(Trouble::Silent)),
        }
    }
    unpacked.finish()?;
    Ok(())
}

/// What the file is to be compared with.
#[derive(Clone, Debug)]
pub(crate) struct Expected {
    /// The budget that hello named.
    pub(crate) budget: String,
    /// The last version that this machine had, of the same budget.
    pub(crate) last: Option<Last>,
}

/// Looks at a file that came whole: whose it is, and whether it adds up.
fn look(made: Making, expected: &Expected) -> Result<Coming, Failed> {
    let store = Store::open_copy(&made.path, None)?;
    if store.identity() != expected.budget {
        // Another one is served there by now, and hello says so.
        return Err(Failed::Trouble(Trouble::Silent));
    }
    if !store.check()?.problems.is_empty() || store.has_temporary_numbers()? {
        return Err(Failed::Damaged);
    }
    let same_history = match &expected.last {
        Some(last) => store.has(last)?,
        None => false,
    };
    let last = store.last()?;
    let identity = store.identity().to_owned();
    store.close()?;
    step("the budget came");
    Ok(Coming {
        path: made.path,
        identity,
        last,
        same_history,
        _alone: made.alone,
    })
}

fn write(
    mut parts: mpsc::Receiver<Part>,
    made: Making,
    expected: &Expected,
) -> Result<Coming, Failed> {
    let path = made.path.clone();
    let whole = unpack(&mut parts, &path, LARGEST).and_then(|()| look(made, expected));
    if whole.is_err() {
        // The next start would remove it too.
        let _ = remove_whole(&path);
    }
    whole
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
    let alone = alone.lock_owned().await;
    let mut parts = client.file(&says).await.map_err(Failed::Trouble)?;
    let (to_write, received) = mpsc::channel(4);
    let made = Making {
        path: coming_file(&budget),
        alone,
    };
    let written = tokio::task::spawn_blocking(move || write(received, made, &expected));
    loop {
        // A cut ends this function, and with it the sender: the other end sees that it is not whole.
        let part = match parts.next().await {
            Ok(part) => part,
            Err(trouble) => {
                drop(to_write);
                // Nobody else writes there once this has returned.
                let _ = written.await;
                return Err(Failed::Trouble(trouble));
            }
        };
        let is_last = part.is_none();
        // When nobody takes it, what is written has failed, and says why.
        if to_write.send(part).await.is_err() || is_last {
            break;
        }
    }
    let stopped = |_| {
        Failed::Here(Problem::new(
            Code::Internal,
            "Kanz stopped in the middle of it.",
        ))
    };
    written.await.map_err(stopped)?
}

/// How a budget that came takes the place of the one here.
pub(crate) struct Put {
    pub(crate) main: MainServer,
    /// The replacement count of the main server.
    pub(crate) count: i64,
    /// Whether `queue.db` is about the budget that goes. Then it is kept beside that one.
    pub(crate) keeps_the_queue: bool,
    /// What was compared with the main server, when nobody was asked about the budget that goes. When
    /// something was changed here since, nothing is replaced. A copy needs none: nothing but the log
    /// changes it.
    pub(crate) compared: Option<Option<Last>>,
    /// For the admin log.
    pub(crate) did: String,
}

/// Something was changed here since the comparison, so nothing was done.
pub(crate) fn changed() -> Problem {
    Problem::new(
        Code::Stale,
        "The budget here was changed in the meantime, so nothing was done.",
    )
    .next("Connect again.")
}

/// Puts a budget that came in the place of the one here, while nothing is served. Answers with where the
/// old one is kept.
pub(crate) fn put(
    commands: Commands,
    coming: &Coming,
    by: &Put,
) -> (
    Result<Option<PathBuf>, Problem>,
    Result<Commands, Box<Unopened>>,
) {
    if let Some(compared) = &by.compared {
        match commands.holds() {
            Ok(holds) if holds.last == *compared => {}
            Ok(_) => return (Err(changed()), Ok(commands)),
            Err(problem) => return (Err(problem), Ok(commands)),
        }
    }
    let now = commands.clock().now();
    let closed = commands.close();
    let path = &closed.again.path;
    let replace = || {
        let when = now.name();
        if by.keeps_the_queue {
            closed.machine.keep_a_copy(path, &when)?;
        }
        fs::rename(&coming.path, new_file(path))?;
        let follows = Follows {
            main: by.main.clone(),
            last: coming.last.clone(),
        };
        let replacement = Replacement {
            identity: &coming.identity,
            replaced: by.count,
            same_history: coming.same_history,
            follows: Some(&follows),
            at: now.at,
            did: &by.did,
        };
        closed.machine.replace(path, &replacement, &when)
    };
    let replaced = replace();
    let next = closed.open();
    let replaced = match replaced {
        // It was finished just now, as the file was opened.
        Err(StoreError::Decided(_)) if next.is_ok() => Ok(None),
        replaced => replaced.map_err(problem),
    };
    (replaced, next)
}

#[cfg(test)]
mod tests {
    use flate2::Compression;
    use flate2::write::GzEncoder;

    use super::*;

    /// Unpacks what is sent in parts, with nothing after the last one or a cut.
    fn unpacked(sent: &[u8], is_cut: bool, largest: u64) -> Result<Vec<u8>, Failed> {
        let folder = tempfile::tempdir().unwrap();
        let to = folder.path().join("kanz.db.coming");
        let (sender, mut parts) = mpsc::channel(sent.len() / 100 + 2);
        for part in sent.chunks(100) {
            sender.try_send(Some(Bytes::copy_from_slice(part))).unwrap();
        }
        if !is_cut {
            sender.try_send(None).unwrap();
        }
        drop(sender);
        unpack(&mut parts, &to, largest).map(|()| fs::read(&to).unwrap())
    }

    #[test]
    fn a_file_is_whole_or_it_is_an_error() {
        let content: Vec<u8> = (0..200_000_u32).flat_map(u32::to_le_bytes).collect();
        let mut packed = GzEncoder::new(Vec::new(), Compression::default());
        packed.write_all(&content).unwrap();
        let packed = packed.finish().unwrap();
        assert_eq!(unpacked(&packed, false, LARGEST).unwrap(), content);

        let cut = unpacked(&packed, true, LARGEST);
        assert!(matches!(cut, Err(Failed::Trouble(Trouble::Silent))));
        let half = unpacked(&packed[..packed.len() / 2], false, LARGEST);
        assert!(matches!(half, Err(Failed::Damaged)), "{half:?}");
        let last = unpacked(&packed[..packed.len() - 1], false, LARGEST);
        assert!(matches!(last, Err(Failed::Damaged)), "{last:?}");
        let mut other = packed.clone();
        *other.last_mut().unwrap() ^= 1;
        let other = unpacked(&other, false, LARGEST);
        assert!(matches!(other, Err(Failed::Damaged)), "{other:?}");
        let more = [&packed[..], b"more"].concat();
        let more = unpacked(&more, false, LARGEST);
        assert!(matches!(more, Err(Failed::Damaged)), "{more:?}");
        let html = unpacked(b"<html></html>", false, LARGEST);
        assert!(matches!(html, Err(Failed::Damaged)), "{html:?}");
    }

    /// A few bytes can stand for more than the disk has.
    #[test]
    fn what_becomes_too_large_is_not_unpacked_to_its_end() {
        let mut packed = GzEncoder::new(Vec::new(), Compression::best());
        packed.write_all(&vec![0; 1 << 20]).unwrap();
        let packed = packed.finish().unwrap();
        assert!(packed.len() < 2000);
        assert!(unpacked(&packed, false, 1 << 20).is_ok());
        let failed = unpacked(&packed, false, (1 << 20) - 1);
        assert!(matches!(failed, Err(Failed::Damaged)), "{failed:?}");
    }
}
