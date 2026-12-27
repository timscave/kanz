//! Whether the disk has room.

use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use rustix::fs::{FallocateFlags, fallocate};
use rustix::io::Errno;

use crate::Result;

/// Whether this many bytes can be written in a folder now. It takes them for a moment, since what the
/// disk says is free leaves out a quota.
pub fn has_room(folder: &Path, bytes: u64) -> Result<bool> {
    let place = folder.join("room.tmp");
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&place);
    let file = match file {
        Err(error) if is_full(&error) => return Ok(false),
        file => file?,
    };
    // It has no name before it has a size, so nothing is left of it whatever happens.
    match fs::remove_file(&place) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    match fallocate(&file, FallocateFlags::empty(), 0, bytes) {
        Ok(()) => Ok(true),
        Err(Errno::NOSPC | Errno::DQUOT | Errno::FBIG) => Ok(false),
        // Not every file system can say. Writing will.
        Err(Errno::OPNOTSUPP | Errno::NOSYS) => Ok(true),
        Err(error) => Err(std::io::Error::from(error).into()),
    }
}

fn is_full(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_room_for_little_and_not_for_more_than_the_disk_has() {
        let folder = tempfile::tempdir().unwrap();
        assert!(has_room(folder.path(), 1 << 20).unwrap());
        assert!(!has_room(folder.path(), 1 << 60).unwrap());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
        assert!(has_room(&folder.path().join("nowhere"), 1).is_err());
    }
}
