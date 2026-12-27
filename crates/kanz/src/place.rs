//! The data directory: where it is, what is in it, and who has it.

use std::cmp::Ordering;
use std::fs::{File, OpenOptions, TryLockError};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use kanz_api::client::{Address, answers};
use kanz_commands::SETTINGS_FILE;
use kanz_ops::Problem;
use kanz_store::BUDGET_FILE;

use crate::reach::age;
use crate::service;
use crate::stop::{Stop, failed};

pub(crate) struct Place(PathBuf);

/// Held as long as this process has the budget. The system lets go of it when the process ends,
/// however it ends.
pub(crate) struct Lock {
    _file: File,
}

/// A folder as the system knows it, by whatever path: its device and its number there. A copy has
/// another one, also in a snapshot of the disk. It is the same in a container that shares the folder.
pub(crate) fn known(folder: &Path) -> Option<String> {
    let it = std::fs::metadata(folder).ok()?;
    Some(format!("{}:{}", it.dev(), it.ino()))
}

impl Place {
    /// The folder that was asked for, or the one of the environment, or the usual one. It is a whole
    /// path: the server names its files to clients that were started in another folder.
    pub(crate) fn find(asked: Option<&Path>) -> Result<Self, Problem> {
        let from = |name: &str| {
            std::env::var_os(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let folder = asked
            .map(Path::to_owned)
            .or_else(|| from("KANZ_DATA_DIR"))
            .or_else(|| from("XDG_DATA_HOME").map(|data| data.join("kanz")))
            .or_else(|| from("HOME").map(|home| home.join(".local/share/kanz")))
            .ok_or_else(|| {
                Problem::invalid("There is no home folder to keep the budget in.")
                    .next("Say where with --data-dir.")
            })?;
        std::path::absolute(&folder)
            .map(Self)
            .map_err(|error| failed(format!("{} cannot be used", folder.display()), error))
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.0
    }

    pub(crate) fn budget(&self) -> PathBuf {
        self.0.join(BUDGET_FILE)
    }

    pub(crate) fn settings(&self) -> PathBuf {
        self.0.join(SETTINGS_FILE)
    }

    pub(crate) fn backups(&self) -> PathBuf {
        self.0.join("backups")
    }

    pub(crate) fn address_file(&self) -> PathBuf {
        self.0.join("server.json")
    }

    /// Makes the folder, for its owner alone.
    pub(crate) fn make(&self) -> Result<(), Problem> {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.0)
            .map_err(|error| failed(format!("{} cannot be made", self.0.display()), error))
    }

    /// The server that says it has this budget, whether it still answers or not.
    pub(crate) fn address(&self) -> Option<Address> {
        let text = std::fs::read_to_string(self.address_file()).ok()?;
        let address = serde_json::from_str(&text).ok()?;
        self.is_of(&address).then_some(address)
    }

    /// Whether a server that `server.json` names has this folder. The file comes along when somebody
    /// copies the folder of a server that runs.
    fn is_of(&self, address: &Address) -> bool {
        match &address.folder {
            Some(folder) => known(&self.0).as_ref() == Some(folder),
            // Before the file said so. A server of another version is asked nothing, and is stopped
            // only when it has the lock of this folder.
            None => age(&address.version) != Ordering::Equal || self.is_open_in(address.pid),
        }
    }

    /// The server that has this budget.
    pub(crate) fn server(&self) -> Option<Address> {
        self.address().filter(answers)
    }

    fn lock_file(&self) -> PathBuf {
        self.0.join("kanz.lock")
    }

    /// Whether the process of this number has the lock file open, as every server does. In a
    /// container a server may have another number than the one it is known by here.
    pub(crate) fn is_open_in(&self, pid: u32) -> bool {
        let Ok(lock) = std::fs::metadata(self.lock_file()) else {
            return false;
        };
        let Ok(open) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
            return false;
        };
        open.flatten()
            .filter_map(|file| std::fs::metadata(file.path()).ok())
            .any(|file| (file.dev(), file.ino()) == (lock.dev(), lock.ino()))
    }

    /// Takes the budget. `None` when another process has it.
    pub(crate) fn try_lock(&self) -> Result<Option<Lock>, Problem> {
        let path = self.lock_file();
        let fault = |error| failed(format!("{} cannot be locked", path.display()), error);
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&path)
            .map_err(fault)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Lock { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(fault(error)),
        }
    }

    /// Takes the budget, or says who has it.
    pub(crate) fn lock(&self) -> Result<Lock, Stop> {
        self.try_lock()?.ok_or_else(|| {
            let server = self.address();
            let who = server.as_ref().map_or_else(
                || "Another kanz has".to_owned(),
                |address| format!("A server has, process {}, at {},", address.pid, address.url),
            );
            let how = server.and_then(|server| service::how_to_stop(self, &server));
            let how = how.map(|how| format!(" {how}")).unwrap_or_default();
            Stop::InUse(format!("{who} the budget in {}.{how}", self.0.display()))
        })
    }

    /// Whether there is a budget, also one that was restored and only has to take its place.
    pub(crate) fn has_a_budget(&self) -> bool {
        kanz_store::is_there(&self.budget())
    }

    /// Refuses to go on where there is no budget file, rather than make an empty one.
    pub(crate) fn needs_a_budget(&self) -> Result<(), Problem> {
        if self.has_a_budget() {
            return Ok(());
        }
        Err(Problem::new(
            kanz_ops::Code::NotSetUp,
            format!("There is no budget in {}.", self.0.display()),
        )
        .next("Open the app, or make one with kanz init."))
    }
}
