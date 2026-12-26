//! How often this program waits for the disk, and for which file.

use std::ffi::c_int;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The files that were waited for, in their order.
static WAITS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn waits() -> MutexGuard<'static, Vec<PathBuf>> {
    WAITS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// No test needs the disk to have anything. It is written down that somebody waited for it.
fn wait_for(file: c_int) -> c_int {
    if let Ok(path) = std::fs::read_link(format!("/proc/self/fd/{file}")) {
        waits().push(path);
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
            from: waits().len(),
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
        waits()[self.from..].iter().filter_map(named).collect()
    }
}
