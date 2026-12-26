//! How often this program waits for the disk, and for which file. A disk that is slow, or that fails, is
//! made here too, and what a power cut leaves of it.

use std::collections::BTreeMap;
use std::ffi::c_int;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Does {
    /// After it did what it should this many times.
    Fails(usize),
    /// It is not done before it is told so.
    Stands,
}

struct Disk {
    /// The files that were waited for, in their order.
    waits: Vec<PathBuf>,
    bad: Vec<(PathBuf, Does)>,
    /// What is on the disk of each file in the folders that somebody looks at: it as it was when it was
    /// waited for last.
    has: BTreeMap<PathBuf, BTreeMap<PathBuf, Vec<u8>>>,
}

static DISK: Mutex<Disk> = Mutex::new(Disk {
    waits: Vec::new(),
    bad: Vec::new(),
    has: BTreeMap::new(),
});
static CHANGED: Condvar = Condvar::new();

fn disk() -> MutexGuard<'static, Disk> {
    DISK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// No test needs the disk to have anything. It is written down that somebody waited for it.
fn wait_for(file: c_int) -> c_int {
    let Ok(path) = std::fs::read_link(format!("/proc/self/fd/{file}")) else {
        return 0;
    };
    let mut disk = disk();
    disk.waits.push(path.clone());
    CHANGED.notify_all();
    let does = |disk: &Disk| {
        let bad = disk.bad.iter().find(|(of, _)| *of == path);
        bad.map(|(_, does)| *does)
    };
    while does(&disk) == Some(Does::Stands) {
        disk = CHANGED.wait(disk).unwrap_or_else(PoisonError::into_inner);
    }
    for (_, does) in disk.bad.iter_mut().filter(|(of, _)| *of == path) {
        if let Does::Fails(after) = does {
            let Some(less) = after.checked_sub(1) else {
                return -1;
            };
            *after = less;
        }
    }
    let folder = path.parent().and_then(|folder| disk.has.get_mut(folder));
    if let (Some(has), Ok(now)) = (folder, std::fs::read(&path)) {
        has.insert(path, now);
    }
    0
}

/// In place of the one of the C library, for all of this program.
#[expect(unsafe_code, reason = "SQLite is C, and calls this by its name")]
// SAFETY: it has the signature of the C library, and nothing else here has this name.
#[unsafe(no_mangle)]
extern "C" fn fsync(file: c_int) -> c_int {
    wait_for(file)
}

#[expect(unsafe_code, reason = "SQLite is C, and calls this by its name")]
// SAFETY: as above.
#[unsafe(no_mangle)]
extern "C" fn fdatasync(file: c_int) -> c_int {
    wait_for(file)
}

/// The waits for the files in some folders from now on.
pub struct Waits {
    folders: Vec<(&'static str, PathBuf)>,
    from: usize,
}

impl Waits {
    /// Each folder with the name that its files get here.
    pub fn of(folders: &[(&'static str, &Path)]) -> Self {
        let named =
            |(name, folder): &(&'static str, &Path)| (*name, folder.canonicalize().unwrap());
        Self {
            folders: folders.iter().map(named).collect(),
            from: disk().waits.len(),
        }
    }

    /// Each file that was waited for since then, as often as it was.
    pub fn so_far(&self) -> Vec<String> {
        let named = |path: &PathBuf| {
            self.folders.iter().find_map(|(name, folder)| {
                let file = path.strip_prefix(folder).ok()?;
                Some(format!("{name}/{}", file.display()))
            })
        };
        disk().waits[self.from..].iter().filter_map(named).collect()
    }
}

/// A file whose disk does something else, until this is dropped.
pub struct Bad(PathBuf);

impl Bad {
    fn new(path: &Path, does: Does) -> Self {
        let folder = path.parent().unwrap().canonicalize().unwrap();
        let path = folder.join(path.file_name().unwrap());
        disk().bad.push((path.clone(), does));
        Self(path)
    }

    /// Everything fails after this many waits.
    pub fn fails_after(path: &Path, waits: usize) -> Self {
        Self::new(path, Does::Fails(waits))
    }

    pub fn stands(path: &Path) -> Self {
        Self::new(path, Does::Stands)
    }

    /// Waits until somebody waits for it.
    pub fn is_waited_for(&self, since: &Waits) {
        let is_there = |disk: &Disk| disk.waits[since.from..].contains(&self.0);
        let (disk, late) = CHANGED
            .wait_timeout_while(disk(), Duration::from_secs(20), |disk| !is_there(disk))
            .unwrap_or_else(PoisonError::into_inner);
        drop(disk);
        assert!(!late.timed_out(), "nobody waits for {}", self.0.display());
    }
}

impl Drop for Bad {
    fn drop(&mut self) {
        disk().bad.retain(|(path, _)| *path != self.0);
        CHANGED.notify_all();
    }
}

/// The disk of a machine whose power may go. That takes all that nobody waited for.
pub struct Power(PathBuf);

impl Power {
    /// What the databases in this folder have by now is on the disk. Nothing may be writing to them.
    pub fn of(folder: &Path) -> Self {
        let folder = folder.canonicalize().unwrap();
        let all = std::fs::read_dir(&folder).unwrap();
        let is_kept = |path: &PathBuf| {
            let name = path.to_string_lossy();
            name.ends_with(".db") || name.ends_with(".db-wal")
        };
        let all = all.map(|one| one.unwrap().path()).filter(is_kept);
        let has = all.map(|path| (path.clone(), std::fs::read(path).unwrap()));
        let has = has.collect();
        disk().has.insert(folder.clone(), has);
        Self(folder)
    }

    /// What there would be if the power went now.
    pub fn goes(&self) -> tempfile::TempDir {
        let left = disk().has[&self.0].clone();
        let folder = tempfile::tempdir().unwrap();
        for (path, has) in left {
            std::fs::write(folder.path().join(path.file_name().unwrap()), has).unwrap();
        }
        folder
    }
}

impl Drop for Power {
    fn drop(&mut self) {
        disk().has.remove(&self.0);
    }
}
