//! The apps that may reach the budget here, and what was done to them and to the file by hand. They
//! belong to the machine and are in its `queue.db`, outside the change log, so they cannot be
//! undone. The operations of `ADMIN` in `kanz-commands` reach them.

use std::ops::RangeInclusive;

use kanz_core::Id;
use rusqlite::{Row, params};

use crate::{Machine, Result};

/// An app that is allowed to reach the budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connected {
    pub id: Id,
    pub name: String,
    /// `mcp` for an assistant on this computer, `token` for a client with a token of its own,
    /// `device` for another machine of the owner's. One that this version does not know stays as it
    /// is.
    pub kind: String,
    pub created: i64,
    pub last_used: Option<i64>,
    pub revoked: Option<i64>,
}

const DEVICE: &str = "device";
/// Devices have the numbers above this one. An assistant sees the numbers of the apps, and one that
/// is missing there would say that there is a device.
const NO_DEVICE: Id = 1_000_000;

/// The numbers that one of this kind can get.
pub(crate) fn numbers_of(kind: &str) -> RangeInclusive<Id> {
    match kind {
        DEVICE => NO_DEVICE + 1..=Id::MAX,
        _ => 1..=NO_DEVICE,
    }
}

const CONNECTED: &str = "SELECT id, name, kind, created, last_used, revoked FROM connections";

fn read(row: &Row<'_>) -> rusqlite::Result<Connected> {
    Ok(Connected {
        id: row.get(0)?,
        name: row.get(1)?,
        kind: row.get(2)?,
        created: row.get(3)?,
        last_used: row.get(4)?,
        revoked: row.get(5)?,
    })
}

/// Every connection, revoked ones included, the newest first.
pub fn connections(machine: &Machine) -> Result<Vec<Connected>> {
    machine.with(|sql| {
        Ok(sql
            .prepare_cached(&format!("{CONNECTED} ORDER BY id DESC"))?
            .query_map([], read)?
            .collect::<Result<_, _>>()?)
    })
}

/// The connection a token belongs to, by the token's hash.
pub fn find_connection(machine: &Machine, token_hash: &str) -> Result<Option<Connected>> {
    machine.with(|sql| {
        Ok(sql
            .prepare_cached(&format!("{CONNECTED} WHERE token_hash = ?1"))?
            .query_map([token_hash], read)?
            .next()
            .transpose()?)
    })
}

/// Whether a connection is there and was not cut off.
pub fn is_connected(machine: &Machine, id: Id) -> Result<bool> {
    machine.with(|sql| {
        Ok(sql
            .prepare_cached("SELECT 1 FROM connections WHERE id = ?1 AND revoked IS NULL")?
            .exists([id])?)
    })
}

/// The devices that are not cut off, each with the hash of its token.
pub fn device_hashes(machine: &Machine) -> Result<Vec<(String, Id)>> {
    machine.with(|sql| {
        Ok(sql
            .prepare_cached(
                "SELECT token_hash, id FROM connections WHERE kind = ?1 AND token_hash IS NOT NULL",
            )?
            .query_map([DEVICE], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?)
    })
}

/// Something done from the command line or in Settings, outside the change log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdminEntry {
    pub at: i64,
    pub did: String,
}

/// The latest, newest first.
pub fn admin_log(machine: &Machine, limit: u32) -> Result<Vec<AdminEntry>> {
    machine.with(|sql| {
        Ok(sql
            .prepare_cached("SELECT at, did FROM admin_log ORDER BY id DESC LIMIT ?1")?
            .query_map([limit], |row| {
                Ok(AdminEntry {
                    at: row.get(0)?,
                    did: row.get(1)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    })
}

impl Machine {
    pub fn add_connection(&self, name: &str, kind: &str, token_hash: &str, at: i64) -> Result<Id> {
        let numbers = numbers_of(kind);
        self.with(|sql| {
            sql.execute(
                "INSERT INTO connections (id, name, kind, token_hash, created)
                 SELECT coalesce(max(id) + 1, ?5), ?1, ?2, ?3, ?4 FROM connections
                 WHERE id BETWEEN ?5 AND ?6",
                params![name, kind, token_hash, at, numbers.start(), numbers.end()],
            )?;
            Ok(sql.last_insert_rowid())
        })
    }

    /// Cuts a connection off. False when there is none, or it was already. Its token is forgotten,
    /// its changes stay.
    pub fn revoke_connection(&self, id: Id, at: i64) -> Result<bool> {
        self.with(|sql| {
            let changed = sql.execute(
                "UPDATE connections SET revoked = ?2, token_hash = NULL
                 WHERE id = ?1 AND revoked IS NULL",
                params![id, at],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn use_connection(&self, id: Id, at: i64) -> Result<()> {
        self.with(|sql| {
            sql.prepare_cached("UPDATE connections SET last_used = ?2 WHERE id = ?1")?
                .execute(params![id, at])?;
            Ok(())
        })
    }

    pub fn log_admin(&self, at: i64, did: &str) -> Result<()> {
        self.with(|sql| {
            sql.execute(
                "INSERT INTO admin_log (at, did) VALUES (?1, ?2)",
                params![at, did],
            )?;
            Ok(())
        })
    }
}
