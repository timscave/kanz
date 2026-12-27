//! `queue.db`, with what belongs to the machine, and how a budget file takes the place of another.
//! The rules are those of `docs/architecture/sync.md`.

#[path = "common/inputs.rs"]
mod inputs;

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use kanz_store::{
    Connected, FILE_VERSION, Follows, Here, Last, MACHINE_FILE, Machine, MainServer, Numbers,
    REAL_NUMBERS_END, Replacement, Store, StoreError, admin_log, connections,
    copy_before_migration, copy_file, device_hashes, find_connection, is_there, new_file,
    open_here, open_reader, open_to_replace, to_send,
};
use rusqlite::Connection;

use inputs::Plain;

#[path = "common/cut.rs"]
mod cut;

use cut::{cut, journal, write_a_part};

const OF_0_2_0: &str = include_str!("files/budget-0.2.0.sql");
const WHEN: &str = "2026-12-15-1";

struct Folder(tempfile::TempDir);

impl Folder {
    fn empty() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    /// With a budget of 0.2.0, which has two more connections: of kinds that nobody knows here.
    fn of_0_2_0() -> Self {
        let folder = Self::empty();
        let old = Connection::open(folder.budget()).unwrap();
        old.execute_batch(OF_0_2_0).unwrap();
        old.execute_batch(
            "INSERT INTO connections VALUES (7, 'Laptop', 'device', 'hash of a device', 5, 6, NULL);
             INSERT INTO connections VALUES (9, 'Odd', 'of tomorrow', 'hash of an odd one', 7, NULL, NULL);",
        )
        .unwrap();
        folder
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn budget(&self) -> PathBuf {
        self.file("kanz.db")
    }

    fn open(&self) -> (Machine, Store) {
        let (machine, store) = open_here(&self.budget(), WHEN).unwrap();
        (machine, store.expect("only a copy can be without"))
    }

    /// Every file but those of `queue.db`, with what is in it.
    fn files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        let mut found = Vec::new();
        let mut folders = vec![self.0.path().to_owned()];
        while let Some(folder) = folders.pop() {
            for one in std::fs::read_dir(folder).unwrap() {
                let path = one.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if !path.display().to_string().contains(MACHINE_FILE) {
                    let content = std::fs::read(&path).unwrap();
                    found.push((path, content));
                }
            }
        }
        found
    }
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// Every byte of every file is looked at while the budget is open: what was deleted may still be in
/// a page, or in the file while its log says otherwise.
#[test]
fn a_budget_that_was_just_migrated_has_no_app_in_its_bytes() {
    let folder = Folder::of_0_2_0();
    let is_in_a_file = || {
        let files = folder.files();
        [
            "hash of the assistant",
            "Budget sheet",
            "Revoked Old script",
        ]
        .iter()
        .any(|secret| files.iter().any(|(_, content)| contains(content, secret)))
    };
    let open = folder.open();
    assert!(!is_in_a_file());
    drop(open);

    // Someone who reads the file keeps SQLite from it. The next start does it.
    let second = Folder::of_0_2_0();
    let reader = Connection::open(second.budget()).unwrap();
    reader.pragma_update(None, "journal_mode", "wal").unwrap();
    reader
        .execute_batch("BEGIN; SELECT count(*) FROM connections;")
        .unwrap();
    let (_, store) = second.open();
    assert_eq!(store.budget().version, 17);
    reader.execute_batch("COMMIT").unwrap();
    let again = second.open();
    let whole = std::fs::read(second.budget()).unwrap();
    assert!(!contains(&whole, "hash of the assistant"));
    drop((again, store));
}

/// The apps in a file of 0.2.0, with the hashes of their tokens.
fn apps_of_0_2_0(path: &Path) -> Vec<(Connected, Option<String>)> {
    let old = Connection::open(path).unwrap();
    let mut all = old
        .prepare("SELECT id, name, kind, created, last_used, revoked, token_hash FROM connections ORDER BY id DESC")
        .unwrap();
    all.query_map([], |row| {
        let one = Connected {
            id: row.get(0)?,
            name: row.get(1)?,
            kind: row.get(2)?,
            created: row.get(3)?,
            last_used: row.get(4)?,
            revoked: row.get(5)?,
        };
        Ok((one, row.get(6)?))
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

fn contains(content: &[u8], text: &str) -> bool {
    content
        .windows(text.len())
        .any(|part| part == text.as_bytes())
}

/// R3.
#[test]
fn every_app_and_every_line_of_the_log_moves_out_of_the_budget() {
    let folder = Folder::of_0_2_0();
    let before = apps_of_0_2_0(&folder.budget());
    assert_eq!(before.len(), 5);
    let (machine, store) = folder.open();
    let apps: Vec<_> = before.iter().map(|(app, _)| app.clone()).collect();
    assert_eq!(connections(&machine).unwrap(), apps);
    for (app, hash) in &before {
        let Some(hash) = hash else {
            assert!(app.revoked.is_some());
            continue;
        };
        let found = find_connection(&machine, hash).unwrap();
        assert_eq!(found.as_ref(), Some(app));
    }
    let device = ("hash of a device".to_owned(), 7);
    assert_eq!(device_hashes(&machine).unwrap(), [device]);
    let log = admin_log(&machine, 100).unwrap();
    assert_eq!(log.len(), 7);
    assert_eq!(log[1].did, "Revoked Old script");
    assert_eq!(log[6].did, "Connected Assistant on this computer");
    // The changes still know which app made them, for its limits.
    let since = |app| kanz_store::log::made_since(store.connection(), app, 0).unwrap();
    assert_eq!([since(1), since(2), since(3)], [1, 1, 1]);
    let standing = machine.standing().unwrap();
    assert_eq!(standing.budget.as_deref(), Some(store.identity()));
    assert_eq!((standing.replaced, standing.seen), (0, 0));
    assert_eq!(standing.name.len(), 16);
}

/// R3: neither the file, nor the backup from before the update, nor a copy has any of it.
#[test]
fn no_budget_file_has_anything_of_the_machine() {
    let folder = Folder::of_0_2_0();
    let apps = apps_of_0_2_0(&folder.budget());
    let (machine, store) = folder.open();
    copy_file(&folder.budget(), &folder.file("copy.db")).unwrap();
    drop(store);
    let standing = machine.standing().unwrap();
    let mut secrets = vec![
        // The keys in `applications` start with it, and only they may have it (R7). This budget has none.
        standing.name,
        standing.history,
        "Revoked Old script".to_owned(),
    ];
    for (app, hash) in apps {
        secrets.push(app.name);
        secrets.extend(hash);
    }
    let backup = copy_before_migration(&folder.budget(), 3);
    let files = folder.files();
    for expected in [folder.budget(), folder.file("copy.db"), backup.clone()] {
        assert!(files.iter().any(|(path, _)| *path == expected));
    }
    for (path, content) in &files {
        for secret in &secrets {
            // The bytes themselves: what was deleted may still be in a page.
            let found = contains(content, secret);
            assert!(!found, "{secret} is in {}", path.display());
        }
    }
    // The backup is still one of 0.2.0.
    let backup = Connection::open(backup).unwrap();
    let left: i64 = backup
        .query_row(
            "SELECT (SELECT count(*) FROM connections) + (SELECT count(*) FROM admin_log)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn only_the_owner_reads_the_file_of_the_machine() {
    let folder = Folder::of_0_2_0();
    let queue = folder.file(MACHINE_FILE);
    let (machine, store) = folder.open();
    machine.log_admin(1, "Something").unwrap();
    for ending in ["", "-wal", "-shm"] {
        let path = folder.file(&format!("{MACHINE_FILE}{ending}"));
        assert_eq!(mode(&path), 0o600, "{}", path.display());
    }
    assert_eq!(mode(&copy_before_migration(&folder.budget(), 3)), 0o600);
    drop((machine, store));
    // One that came back from somewhere else with another mode.
    std::fs::set_permissions(&queue, std::fs::Permissions::from_mode(0o644)).unwrap();
    drop(folder.open());
    assert_eq!(mode(&queue), 0o600);
}

#[test]
fn a_file_without_its_row_counts_as_not_made() {
    let folder = Folder::of_0_2_0();
    // As after a crash between the tables and what goes in them.
    let other = Folder::empty();
    drop(other.open());
    std::fs::copy(other.file(MACHINE_FILE), folder.file(MACHINE_FILE)).unwrap();
    let cut = Connection::open(folder.file(MACHINE_FILE)).unwrap();
    cut.execute("DELETE FROM machine", []).unwrap();
    drop(cut);
    assert_eq!(connections(&folder.open().0).unwrap().len(), 5);

    // And as after one before the tables.
    let folder = Folder::of_0_2_0();
    std::fs::write(folder.file(MACHINE_FILE), "").unwrap();
    assert_eq!(connections(&folder.open().0).unwrap().len(), 5);
}

/// A machine that was updated and went back to 0.2.0 with the budget as it was before. `after` is
/// what was done there.
fn gone_back(after: &str) -> Folder {
    let folder = Folder::of_0_2_0();
    drop(folder.open());
    let old = copy_before_migration(&folder.budget(), 3);
    std::fs::copy(old, folder.budget()).unwrap();
    let file = Connection::open(folder.budget()).unwrap();
    file.execute_batch(after).unwrap();
    folder
}

/// R3: what is revoked in either file stays revoked.
#[test]
fn an_app_that_was_revoked_after_going_back_stays_out() {
    let folder = Folder::of_0_2_0();
    drop(folder.open());
    let queue = Connection::open(folder.file(MACHINE_FILE)).unwrap();
    let revoke = "UPDATE connections SET revoked = 50, token_hash = NULL WHERE id = 2";
    queue.execute(revoke, []).unwrap();
    drop(queue);
    // The file from before the update, where the second is let in and the first is not any more.
    std::fs::remove_file(folder.budget()).unwrap();
    let old = Folder::of_0_2_0();
    let file = Connection::open(old.budget()).unwrap();
    let revoke = "UPDATE connections SET revoked = 60, token_hash = NULL WHERE id IN (1, 7);
        INSERT INTO admin_log (at, did) VALUES (60, 'Revoked two'), (60, 'Revoked two')";
    file.execute_batch(revoke).unwrap();
    drop(file);
    std::fs::copy(old.budget(), folder.budget()).unwrap();

    let (machine, _) = folder.open();
    let all = connections(&machine).unwrap();
    let revoked: Vec<_> = all.iter().map(|one| (one.id, one.revoked)).collect();
    let third = Some(1_797_343_446);
    let expected = [
        (9, None),
        (7, Some(60)),
        (3, third),
        (2, Some(50)),
        (1, Some(60)),
    ];
    assert_eq!(revoked, expected);
    for hash in [
        "hash of the assistant",
        "hash of the sheet",
        "hash of a device",
    ] {
        assert_eq!(find_connection(&machine, hash).unwrap(), None, "{hash}");
    }
    assert_eq!(device_hashes(&machine).unwrap(), []);
    assert!(
        find_connection(&machine, "hash of an odd one")
            .unwrap()
            .is_some()
    );
    // The seven lines both have are there once, and the two that are the same are two.
    let log = admin_log(&machine, 100).unwrap();
    assert_eq!(log.len(), 9);
    assert_eq!([&*log[0].did, &*log[1].did], ["Revoked two", "Revoked two"]);
}

/// The backup from before the update has no apps, so 0.2.0 gives their numbers again.
#[test]
fn an_app_that_was_connected_after_going_back_gets_in_under_a_number_of_its_own() {
    let folder = gone_back(
        "INSERT INTO connections VALUES (1, 'After', 'token', 'hash of a new one', 1797400000, NULL, NULL);
         INSERT INTO admin_log VALUES (1, 1797400000, 'Connected After');
         UPDATE applications SET connection_id = 1 WHERE version IN (14, 15);
         UPDATE changes SET connection_id = 1 WHERE id = 14;
         UPDATE applications SET at = 1797400001, connection_id = 1 WHERE version = 17;
         UPDATE changes SET at = 1797400001, connection_id = 1 WHERE id = 16;
         UPDATE applications SET at = 1797400000, connection_id = 1 WHERE version = 16;
         UPDATE changes SET at = 1797400000, connection_id = 40 WHERE id = 15;",
    );
    let history = {
        let queue = Connection::open(folder.file(MACHINE_FILE)).unwrap();
        let read = "SELECT history FROM machine";
        queue
            .query_row(read, [], |row| row.get::<_, String>(0))
            .unwrap()
    };
    let (machine, store) = folder.open();
    let new = find_connection(&machine, "hash of a new one")
        .unwrap()
        .unwrap();
    assert_eq!(
        (new.id, &*new.name),
        (41, "After"),
        "no change has its number by chance"
    );
    let assistant = find_connection(&machine, "hash of the assistant").unwrap();
    assert_eq!(assistant.unwrap().id, 1);
    assert_eq!(connections(&machine).unwrap().len(), 6);
    let by = |table: &str, key: &str, number: i64| -> Option<i64> {
        let read = format!("SELECT connection_id FROM {table} WHERE {key} = ?1");
        let sql = store.connection();
        sql.query_row(&read, [number], |row| row.get(0)).unwrap()
    };
    // Before it was connected, a number is that of the app here.
    assert_eq!(by("applications", "version", 14), Some(1));
    assert_eq!(by("changes", "id", 14), Some(1));
    assert_eq!(by("applications", "version", 17), Some(41));
    assert_eq!(by("changes", "id", 16), Some(41));
    // In the very second it cannot be known, and nobody has the number 40.
    assert_eq!(by("applications", "version", 16), None);
    assert_eq!(by("changes", "id", 15), None);
    let log = admin_log(&machine, 100).unwrap();
    assert_eq!((log.len(), &*log[0].did), (8, "Connected After"));
    // Its clients saw changes that are not in this file any more.
    let standing = machine.standing().unwrap();
    assert_ne!(standing.history, history);
    assert_eq!(standing.budget.as_deref(), Some(store.identity()));
    drop((machine, store));
    let (machine, _) = folder.open();
    assert_eq!(machine.standing().unwrap(), standing);
    assert_eq!(connections(&machine).unwrap().len(), 6);
}

/// R3: who was let in on a private network and who was cut off, for each file that someone can go back
/// to. An app never gets a number of a device: an assistant is shown the numbers of the apps.
#[test]
fn the_devices_stay_as_they_are_when_someone_goes_back() {
    let start = Folder::of_0_2_0();
    let as_it_was = std::fs::read(start.budget()).unwrap();
    drop(start.open());
    let without_apps = std::fs::read(copy_before_migration(&start.budget(), 3)).unwrap();
    for (old, has_apps) in [(without_apps, false), (as_it_was, true)] {
        let folder = Folder::of_0_2_0();
        let (machine, _) = folder.open();
        let add = |name, hash| machine.add_connection(name, "device", hash, 10).unwrap();
        assert_eq!(add("Desk", "hash of a desk"), 1_000_001);
        assert_eq!(add("Lost", "hash of a lost one"), 1_000_002);
        for lost in [7, 1_000_002] {
            assert!(machine.revoke_connection(lost, 11).unwrap());
        }
        let before = connections(&machine).unwrap();
        drop(machine);

        std::fs::write(folder.budget(), &old).unwrap();
        let file = Connection::open(folder.budget()).unwrap();
        file.execute(
            "INSERT INTO connections (id, name, kind, token_hash, created)
             VALUES (?1, 'After', 'token', 'hash of a new one', 1797400000)",
            [if has_apps { 10 } else { 1 }],
        )
        .unwrap();
        drop(file);
        // The second time changes nothing.
        for _ in 0..2 {
            let (machine, _) = folder.open();
            let desk = ("hash of a desk".to_owned(), 1_000_001);
            assert_eq!(device_hashes(&machine).unwrap(), [desk]);
            for out in ["hash of a device", "hash of a lost one"] {
                assert_eq!(find_connection(&machine, out).unwrap(), None, "{out}");
            }
            let mut after = connections(&machine).unwrap();
            let new = after.iter().position(|one| one.name == "After").unwrap();
            assert_eq!(after.remove(new).id, 10, "the next one of the apps");
            assert_eq!(after, before);
        }
        let (machine, _) = folder.open();
        let next = |kind| machine.add_connection("Next", kind, kind, 12).unwrap();
        assert_eq!((next("token"), next("device")), (11, 1_000_003));
    }
}

#[test]
fn a_machine_that_starts_again_is_the_same_one() {
    let folder = Folder::empty();
    let (first, store) = folder.open();
    let standing = first.standing().unwrap();
    assert_eq!(standing.budget.as_deref(), Some(store.identity()));
    drop((first, store));
    let (again, store) = folder.open();
    assert_eq!(again.standing().unwrap(), standing);
    let other = Folder::empty();
    let (elsewhere, of_another) = other.open();
    let elsewhere = elsewhere.standing().unwrap();
    assert_ne!(elsewhere.name, standing.name);
    assert_ne!(elsewhere.history, standing.history);
    assert_ne!(of_another.identity(), store.identity());
}

/// R40.
#[test]
fn both_files_get_the_higher_count() {
    let folder = Folder::empty();
    let (machine, mut store) = folder.open();
    let history = machine.standing().unwrap().history;
    store.set_replaced(3).unwrap();
    drop((machine, store));
    let (machine, store) = folder.open();
    let standing = machine.standing().unwrap();
    assert_eq!(
        (standing.replaced, standing.seen, store.replaced()),
        (3, 3, 3)
    );
    drop((machine, store));

    let queue = Connection::open(folder.file(MACHINE_FILE)).unwrap();
    queue
        .execute("UPDATE machine SET replaced = 5, seen = 8", [])
        .unwrap();
    let (machine, store) = folder.open();
    let standing = machine.standing().unwrap();
    assert_eq!(
        (standing.replaced, standing.seen, store.replaced()),
        (5, 8, 5)
    );
    assert!(standing.was_replaced(), "it was told of a higher one");
    assert_eq!(standing.history, history, "the history is the same");
}

/// R1: the budget of a copy is written by the log alone.
#[test]
fn a_copy_goes_by_the_count_of_its_machine() {
    let folder = Folder::empty();
    drop(folder.open());
    let queue = Connection::open(folder.file(MACHINE_FILE)).unwrap();
    let follow = "UPDATE machine SET main_address = 'http://127.0.0.1:1', main_token = 'x',
        replaced = 5, seen = 5";
    queue.execute(follow, []).unwrap();
    let (machine, store) = folder.open();
    assert_eq!(store.replaced(), 0);
    let standing = machine.standing().unwrap();
    assert!(standing.is_copy);
    assert_eq!(standing.replaced, 5);
}

fn main_server() -> Follows {
    Follows {
        main: MainServer {
            address: "http://127.0.0.1:1".into(),
            token: "the token of this device".into(),
        },
        last: Some(Last {
            version: 17,
            stamp: "a stamp".into(),
        }),
    }
}

/// R3, R42.
#[test]
fn a_machine_follows_and_stops_to_follow_with_the_budget_it_has() {
    let folder = Folder::of_0_2_0();
    let (machine, store) = folder.open();
    assert_eq!(machine.follows().unwrap(), None);
    let before = machine.standing().unwrap();
    let follows = main_server();
    machine.follow(&follows, 4, 9, "Connected").unwrap();
    let joined = machine.joined().unwrap().unwrap();
    machine.set_synced_at(&joined, 10).unwrap();
    drop((machine, store));

    let (machine, store) = folder.open();
    assert_eq!(machine.follows().unwrap(), Some(follows.clone()));
    assert_eq!(machine.synced_at().unwrap(), Some(10));
    let now = machine.standing().unwrap();
    assert!(now.is_copy);
    assert_eq!((now.replaced, now.seen), (4, 4));
    assert_eq!((&now.name, &now.history), (&before.name, &before.history));
    assert_eq!(store.replaced(), 0, "the log alone writes the budget");
    machine.takes_the_count(&joined, 6).unwrap();
    machine.takes_the_count(&joined, 5).unwrap();
    assert_eq!(machine.standing().unwrap().replaced, 6);
    let next = Last {
        version: 18,
        stamp: "the next".into(),
    };
    machine.comes_to(&joined, &next).unwrap();
    // An older `kanz.db` gets the versions before it once more, and what waits was made on this one.
    let before = Last {
        version: 17,
        stamp: "the one before".into(),
    };
    machine.comes_to(&joined, &before).unwrap();
    assert_eq!(machine.follows().unwrap().unwrap().last, Some(next));
    assert!(!format!("{follows:?}").contains("the token"));

    let mut store = store;
    machine.leave(&mut store, 11, "Disconnected").unwrap();
    assert_eq!(store.replaced(), 6, "a main server has it in both");
    drop((machine, store));
    let (machine, _) = folder.open();
    let now = machine.standing().unwrap();
    assert!(!now.is_copy && !now.was_replaced());
    assert_eq!(machine.follows().unwrap(), None);
    assert_eq!(machine.synced_at().unwrap(), None);
    let log = admin_log(&machine, 10).unwrap();
    let did: Vec<_> = log.iter().map(|line| &*line.did).collect();
    assert_eq!(did[..2], ["Disconnected", "Connected"]);
}

const OLD_ONE: &str = "name of the old one";

/// A copy of `main_server()`, which has said its name.
fn a_copy(folder: &Folder) -> (Machine, Store) {
    let (machine, store) = folder.open();
    machine.follow(&main_server(), 4, 9, "Connected").unwrap();
    let joined = machine.joined().unwrap().unwrap();
    machine.main_is_named(&joined, OLD_ONE).unwrap();
    (machine, store)
}

/// R40, R41: with one transaction it is the main server, and knows whom it has to tell.
#[test]
fn a_copy_takes_the_place_of_its_main_server() {
    let folder = Folder::of_0_2_0();
    let (machine, mut store) = a_copy(&folder);
    let before = machine.standing().unwrap();
    assert_eq!(machine.old_main().unwrap(), None);
    machine
        .take_over(&mut store, 2, 11, "Became the main server")
        .unwrap();
    let now = machine.standing().unwrap();
    assert!(!now.is_copy && !now.was_replaced());
    assert_eq!((now.replaced, now.seen, store.replaced()), (5, 5, 5));
    assert_eq!((&now.name, &now.history), (&before.name, &before.history));
    assert_eq!(machine.follows().unwrap(), None);
    let old = machine.old_main().unwrap().unwrap();
    assert_eq!(old.main, main_server().main);
    assert_eq!(old.name.as_deref(), Some(OLD_ONE));
    assert!(!format!("{old:?}").contains("the token"));
    assert_eq!(
        admin_log(&machine, 1).unwrap()[0].did,
        "Became the main server"
    );

    // One that was stopped since is the main server again, above all that it heard of. It has nobody new to
    // tell, and does not forget the one it had.
    machine.heard_of(8).unwrap();
    assert!(machine.standing().unwrap().was_replaced());
    machine.take_over(&mut store, 11, 12, "Again").unwrap();
    let now = machine.standing().unwrap();
    assert_eq!((now.replaced, now.seen, store.replaced()), (12, 12, 12));
    assert_eq!(machine.old_main().unwrap(), Some(old.clone()));

    // The old one has the same count, or a higher one.
    assert_eq!(now.heard, 11);
    machine.raise(&mut store, 12, 13, "Raised").unwrap();
    let now = machine.standing().unwrap();
    assert_eq!((now.replaced, now.seen, store.replaced()), (13, 13, 13));
    machine.raise(&mut store, 20, 13, "Raised").unwrap();
    let now = machine.standing().unwrap();
    assert_eq!((now.replaced, now.seen, store.replaced()), (21, 21, 21));
    assert_eq!(now.heard, 20);

    // Only the one that was asked is forgotten.
    let mut another = old.clone();
    another.main.address = "http://127.0.0.1:2".into();
    machine.forget_the_old_main(&another).unwrap();
    assert!(machine.old_main().unwrap().is_some());
    machine.forget_the_old_main(&old).unwrap();
    assert_eq!(machine.old_main().unwrap(), None);
}

/// Two machines that took the place of each other would stop the wrong one, if the first went on with it.
#[test]
fn the_old_main_server_is_forgotten_once_one_of_the_two_follows_the_other() {
    let promoted = || {
        let folder = Folder::of_0_2_0();
        let (machine, mut store) = a_copy(&folder);
        machine
            .take_over(&mut store, 0, 11, "Became the main server")
            .unwrap();
        assert!(machine.old_main().unwrap().is_some());
        (folder, machine, store)
    };
    let to = |address: &str| Follows {
        main: MainServer {
            address: address.into(),
            token: "another token".into(),
        },
        last: None,
    };

    let (_folder, machine, _store) = promoted();
    machine.is_followed_by("somebody else").unwrap();
    assert!(machine.old_main().unwrap().is_some());
    machine.is_followed_by(OLD_ONE).unwrap();
    assert_eq!(machine.old_main().unwrap(), None);

    // At the same address, whoever has it now.
    let (_folder, machine, _store) = promoted();
    machine
        .follow(&to("http://127.0.0.1:1"), 6, 12, "Connected")
        .unwrap();
    assert_eq!(machine.old_main().unwrap(), None);

    // At another one: only its name tells.
    let (_folder, machine, _store) = promoted();
    machine
        .follow(&to("http://127.0.0.1:2"), 6, 12, "Connected")
        .unwrap();
    let joined = machine.joined().unwrap().unwrap();
    machine.main_is_named(&joined, "somebody else").unwrap();
    assert!(machine.old_main().unwrap().is_some());
    machine.main_is_named(&joined, OLD_ONE).unwrap();
    assert_eq!(machine.old_main().unwrap(), None);
    let late = machine.main_is_named("a join of before", "x");
    assert!(matches!(late, Err(StoreError::NotFollowed)), "R54");
}

/// A count is about one budget (R40), and so is the machine that is to hear of it.
#[test]
fn the_old_main_server_is_forgotten_with_its_budget() {
    let folder = Folder::of_0_2_0();
    let (machine, mut store) = a_copy(&folder);
    machine
        .take_over(&mut store, 0, 11, "Became the main server")
        .unwrap();
    drop((machine, store));
    let other = Folder::empty();
    drop(other.open());
    std::fs::rename(folder.budget(), folder.file("kept.db")).unwrap();
    std::fs::copy(other.budget(), folder.budget()).unwrap();
    let (machine, _store) = folder.open();
    assert_eq!(machine.old_main().unwrap(), None);
}

/// R54: what a main server said is noted only while this machine follows it by the same join.
#[test]
fn what_comes_late_from_another_main_server_is_not_noted() {
    let folder = Folder::of_0_2_0();
    let (machine, mut store) = folder.open();
    assert_eq!(machine.joined().unwrap(), None);
    let joins = |machine: &Machine| {
        machine.follow(&main_server(), 4, 9, "Connected").unwrap();
        machine.joined().unwrap().unwrap()
    };
    let first = joins(&machine);
    // With the very same file, so the address and the token are the same.
    let second = joins(&machine);
    assert_ne!(first, second);
    let next = Last {
        version: 18,
        stamp: "of another history".into(),
    };
    let refuses = |machine: &Machine, joined: &str| {
        for said in [
            machine.comes_to(joined, &next),
            machine.takes_the_count(joined, 900),
            machine.set_synced_at(joined, 10),
        ] {
            assert!(matches!(said, Err(StoreError::NotFollowed)), "{said:?}");
        }
    };
    refuses(&machine, &first);
    assert_eq!(machine.follows().unwrap(), Some(main_server()));
    assert_eq!(machine.standing().unwrap().seen, 4);
    assert_eq!(machine.synced_at().unwrap(), None);
    machine.comes_to(&second, &next).unwrap();

    machine.leave(&mut store, 11, "Disconnected").unwrap();
    assert_eq!(machine.joined().unwrap(), None);
    refuses(&machine, &second);
    assert_eq!(machine.standing().unwrap().seen, 4);
}

/// A `queue.db` of a build before joins had names. R3: no copy of it stays, with the token in it.
#[test]
fn a_copy_from_before_joins_had_names_gets_one() {
    for (address, is_copy) in [
        ("'http://127.0.0.1:1', 'a token'", true),
        ("NULL, NULL", false),
    ] {
        let folder = Folder::empty();
        let queue = Connection::open(folder.file(MACHINE_FILE)).unwrap();
        queue
            .execute_batch(include_str!("../migrations/queue/0001_machine.sql"))
            .unwrap();
        queue.pragma_update(None, "user_version", 1).unwrap();
        let row = format!(
            "INSERT INTO machine (id, name, history, replaced, seen, version, incoming, next_record,
                 next_change, next_version, main_address, main_token)
             VALUES (1, 'laptop', 'h', 3, 3, 0, 0, 1, 1, 1, {address})"
        );
        queue.execute(&row, []).unwrap();
        drop(queue);
        let (machine, _) = open_here(&folder.budget(), WHEN).unwrap();
        assert_eq!(machine.standing().unwrap().name, "laptop");
        assert_eq!(machine.joined().unwrap().is_some(), is_copy);
        // What it counts when it is a copy came from its main server.
        let heard = machine.standing().unwrap().heard;
        assert_eq!(heard, if is_copy { 3 } else { 0 });
        drop(machine);
        let (again, _) = open_here(&folder.budget(), WHEN).unwrap();
        assert_eq!(again.joined().unwrap().is_some(), is_copy);
        let names = std::fs::read_dir(folder.0.path()).unwrap().flatten();
        let copies = names.filter(|one| one.file_name().to_string_lossy().contains("version"));
        assert_eq!(copies.count(), 0);
    }
}

/// R4: an empty budget in the place of a lost one would be followed as if it were the budget.
#[test]
fn a_copy_without_its_budget_makes_none() {
    let lost = |lose: &dyn Fn(&Folder)| {
        let folder = Folder::of_0_2_0();
        let (machine, store) = folder.open();
        machine.follow(&main_server(), 0, 9, "Connected").unwrap();
        drop((machine, store));
        lose(&folder);
        assert!(is_there(&folder.budget()));
        let before = folder.budget().exists();
        let (machine, store) = open_here(&folder.budget(), WHEN).unwrap();
        assert!(store.is_none());
        assert_eq!(machine.follows().unwrap(), Some(main_server()));
        assert_eq!(folder.budget().exists(), before, "it is kept as it is");
    };
    lost(&|folder| std::fs::remove_file(folder.budget()).unwrap());
    lost(&|folder| std::fs::write(folder.budget(), "This was a budget once.").unwrap());
    // Someone put another budget there by hand.
    lost(&|folder| {
        let other = Folder::empty();
        drop(other.open());
        std::fs::remove_file(folder.budget()).unwrap();
        copy_file(&other.budget(), &folder.budget()).unwrap();
    });
}

/// Before a budget is replaced by another one.
#[test]
fn the_queue_is_kept_for_its_owner_and_lets_nobody_in() {
    let folder = Folder::of_0_2_0();
    let (machine, _store) = folder.open();
    machine.follow(&main_server(), 0, 9, "Connected").unwrap();
    let kept = machine.keep_a_copy(&folder.budget(), WHEN).unwrap();
    assert_eq!(kept, folder.file("backups/replaced-2026-12-15-1.queue.db"));
    assert_eq!(mode(&kept), 0o600);
    assert!(!contains(&std::fs::read(&kept).unwrap(), "the token of"));
    let copy = Connection::open(&kept).unwrap();
    let apps = "SELECT count(*) FROM connections";
    let apps: i64 = copy.query_row(apps, [], |row| row.get(0)).unwrap();
    assert_eq!(apps, 5);
    let left = std::fs::read_dir(folder.file("backups")).unwrap();
    assert_eq!(
        left.flatten()
            .filter(|one| one.path().to_string_lossy().contains("making"))
            .count(),
        0
    );
    assert_eq!(machine.follows().unwrap(), Some(main_server()));
}

/// Two joins in one second. The file of the budget was lost before the first one, so only a queue is kept
/// then, and no name of a budget says that there is one.
#[test]
fn a_queue_that_is_kept_never_takes_the_place_of_another() {
    let (folder, from) = (Folder::of_0_2_0(), Folder::empty());
    drop((folder.open(), from.open()));
    let mut all = Vec::new();
    for is_lost in [true, false, true] {
        let (machine, here) = open_to_replace(&folder.budget(), WHEN).unwrap();
        drop(here);
        if is_lost {
            std::fs::remove_file(folder.budget()).unwrap();
        }
        let queue = machine.keep_a_copy(&folder.budget(), WHEN).unwrap();
        let kept = put_beside(&machine, &folder, &from, Some(&queue));
        let same_name = queue.with_extension("").with_extension("db");
        assert_eq!(kept, (!is_lost).then_some(same_name));
        all.extend(kept);
        all.push(queue);
    }
    let kept: Vec<_> = ["1.queue.db", "1-2.db", "1-2.queue.db", "1-3.queue.db"]
        .map(|name| folder.file(&format!("backups/replaced-2026-12-15-{name}")))
        .into();
    assert_eq!(all, kept);
    assert!(kept.iter().all(|one| one.is_file()));
    // A budget that is replaced alone takes no name of a queue either: it would seem to be of that one.
    let alone = replace(&folder, &from).unwrap();
    assert_eq!(alone, folder.file("backups/replaced-2026-12-15-1-4.db"));
}

/// R3: the first copy of `queue.db` still has the token when Kanz is killed in the middle of it.
#[test]
fn nothing_of_a_queue_that_was_not_kept_is_left_after_the_next_start() {
    let folder = Folder::of_0_2_0();
    drop(folder.open());
    let backups = folder.file("backups");
    std::fs::create_dir_all(&backups).unwrap();
    let left = [
        "replaced-2026-12-15-1.queue.db.making",
        "replaced-2026-12-15-1.queue.db.making-journal",
        "replaced-2026-12-15-1-2.db.making",
    ];
    let kept = [
        "replaced-2026-12-15-1.queue.db",
        "replaced-2026-12-15-1.db",
        "kanz-2026-12-15.db",
    ];
    let names = || {
        let all = std::fs::read_dir(&backups).unwrap().flatten();
        all.map(|one| one.file_name().into_string().unwrap())
            .filter(|name| !name.contains("version"))
            .collect::<BTreeSet<_>>()
    };
    let doors: [fn(&Path); 2] = [
        |path| drop(open_here(path, WHEN).unwrap()),
        |path| drop(open_to_replace(path, WHEN).unwrap()),
    ];
    for open in doors {
        for name in left.iter().chain(&kept) {
            std::fs::write(backups.join(name), "the token of this device").unwrap();
        }
        open(&folder.budget());
        assert_eq!(names(), kept.map(str::to_owned).into());
    }
    // So is what is left beside the budget of a copy that was made before another data format. One that is
    // finished stays.
    let left = [".making", ".making-journal", ".making-clean", ".making-wal"];
    let kept = [
        "queue.db.format-1",
        "queue.db.format-1-2",
        "queue.db.format-12",
    ];
    for open in doors {
        for name in kept {
            for ending in left.iter().chain(&[""]) {
                let file = folder.file(&format!("{name}{ending}"));
                std::fs::write(file, "the token of this device").unwrap();
            }
        }
        open(&folder.budget());
        let all = std::fs::read_dir(folder.file("")).unwrap().flatten();
        let all = all.map(|one| one.file_name().into_string().unwrap());
        let all: BTreeSet<_> = all.filter(|name| name.contains("format")).collect();
        assert_eq!(all, kept.map(str::to_owned).into());
    }
    // A folder that cannot be looked at is no reason to stop.
    std::fs::remove_dir_all(&backups).unwrap();
    std::fs::write(&backups, "no folder").unwrap();
    drop(folder.open());
}

#[test]
fn the_budget_of_someone_else_is_another_history() {
    let folder = Folder::empty();
    let (machine, store) = folder.open();
    let before = machine.standing().unwrap();
    drop((machine, store));
    let queue = Connection::open(folder.file(MACHINE_FILE)).unwrap();
    queue
        .execute("UPDATE machine SET replaced = 5, seen = 8", [])
        .unwrap();
    // It is put there by hand, and its changes were made by apps of the other machine.
    let other = Folder::of_0_2_0();
    let (_, theirs) = other.open();
    std::fs::remove_file(folder.budget()).unwrap();
    copy_file(&other.budget(), &folder.budget()).unwrap();
    let (machine, store) = folder.open();
    let after = machine.standing().unwrap();
    assert_eq!(after.budget.as_deref(), Some(theirs.identity()));
    assert_ne!(after.history, before.history);
    assert_eq!(
        (after.replaced, after.seen),
        (0, 0),
        "the counts were of another budget"
    );
    assert_eq!(
        kanz_store::log::made_since(store.connection(), 1, 0).unwrap(),
        0
    );
}

#[test]
fn a_machine_that_lost_its_file_gives_no_number_a_second_meaning() {
    let folder = Folder::of_0_2_0();
    let (machine, store) = folder.open();
    let (before, identity) = (machine.standing().unwrap(), store.identity().to_owned());
    drop((machine, store));
    std::fs::remove_file(folder.file(MACHINE_FILE)).unwrap();
    let (machine, store) = folder.open();
    let after = machine.standing().unwrap();
    assert_ne!(after.name, before.name);
    assert_eq!(after.budget, Some(identity));
    assert_eq!(connections(&machine).unwrap(), Vec::new());
    // The next app gets the number 1, and has made nothing yet.
    let next = machine.add_connection("New", "token", "new", 1).unwrap();
    assert_eq!(next, 1);
    assert_eq!(
        kanz_store::log::made_since(store.connection(), 1, 0).unwrap(),
        0
    );
}

/// Makes a file with the budget of `from` and has it take the place of the one in `folder`.
fn replace(folder: &Folder, from: &Folder) -> Option<PathBuf> {
    let (machine, here) = open_to_replace(&folder.budget(), WHEN).unwrap();
    drop(here);
    put(&machine, folder, from)
}

fn put(machine: &Machine, folder: &Folder, from: &Folder) -> Option<PathBuf> {
    put_beside(machine, folder, from, None)
}

/// Like [`put`], once the queue was kept there.
fn put_beside(
    machine: &Machine,
    folder: &Folder,
    from: &Folder,
    queue: Option<&Path>,
) -> Option<PathBuf> {
    let new = new_file(&folder.budget());
    copy_file(&from.budget(), &new).unwrap();
    let store = Store::open_copy(&new, None).unwrap();
    let identity = store.identity().to_owned();
    store.close().unwrap();
    let by = Replacement {
        identity: &identity,
        replaced: 1,
        apart: Some(&Plain),
        here: None,
        follows: None,
        queue,
        at: 1,
        did: "Restored",
    };
    machine.replace(&folder.budget(), &by, WHEN).unwrap()
}

/// R41: `seen` is about one budget. A main server that is told of the count of another one would stop.
#[test]
fn the_highest_count_stays_with_its_budget() {
    let other = Folder::empty();
    drop(other.open());
    let counts_after = |from: Option<&Folder>| {
        let (folder, own) = (Folder::of_0_2_0(), Folder::empty());
        drop(folder.open());
        copy_file(&folder.budget(), &own.budget()).unwrap();
        let queue = Connection::open(folder.file(MACHINE_FILE)).unwrap();
        let count = "UPDATE machine SET replaced = 5, seen = 8";
        queue.execute(count, []).unwrap();
        drop(queue);
        replace(&folder, from.unwrap_or(&own)).unwrap();
        let standing = folder.open().0.standing().unwrap();
        (standing.replaced, standing.seen)
    };
    assert_eq!(counts_after(Some(&other)), (1, 1), "with another budget");
    assert_eq!(counts_after(None), (1, 8), "with the same one");
    // Where no budget was before.
    let empty = Folder::empty();
    replace(&empty, &other);
    let standing = empty.open().0.standing().unwrap();
    assert_eq!((standing.replaced, standing.seen), (1, 1));
}

/// R4.
#[test]
fn a_file_that_is_damaged_is_kept_with_its_log() {
    let whole = Folder::of_0_2_0();
    let folder = Folder::empty();
    std::fs::write(folder.budget(), "This was a budget once.").unwrap();
    std::fs::write(folder.file("kanz.db-wal"), "And this its log.").unwrap();
    std::fs::write(folder.file("kanz.db-shm"), "").unwrap();
    let refused = open_here(&folder.budget(), WHEN).err().unwrap();
    assert!(refused.is_damage(), "{refused}");
    assert_eq!(
        std::fs::read(folder.budget()).unwrap(),
        b"This was a budget once."
    );

    let kept = replace(&folder, &whole).unwrap();
    assert_eq!(kept, folder.file("backups/replaced-2026-12-15-1.db"));
    assert_eq!(std::fs::read(&kept).unwrap(), b"This was a budget once.");
    let log = kept.with_file_name("replaced-2026-12-15-1.db-wal");
    assert_eq!(std::fs::read(log).unwrap(), b"And this its log.");
    let (_, store) = folder.open();
    assert_eq!(store.check().unwrap().problems, Vec::<String>::new());
    assert_eq!(store.budget().version, 17);
}

#[test]
fn nothing_of_a_lost_budget_gets_into_the_next_one() {
    let (whole, folder) = (Folder::of_0_2_0(), Folder::empty());
    // The log of a file that someone removed.
    let (_machine, store) = folder.open();
    let sql = "INSERT INTO notes VALUES ('2026-12', 'Of the lost one')";
    store.connection().execute(sql, []).unwrap();
    let log = std::fs::read(folder.file("kanz.db-wal")).unwrap();
    drop(store);
    std::fs::remove_file(folder.budget()).unwrap();
    std::fs::write(folder.file("kanz.db-wal"), log).unwrap();
    assert_eq!(replace(&folder, &whole), None);
    assert!(folder.file("backups/replaced-2026-12-15-1.db-wal").exists());
    let (_, store) = folder.open();
    assert_eq!(store.check().unwrap().problems, Vec::<String>::new());
    assert_eq!(store.budget().version, 17);
}

/// What a budget has, as every reader sees it.
fn changes(path: &Path) -> i64 {
    let count = "SELECT count(*) FROM application_rows";
    let reader = open_reader(path).unwrap();
    reader.query_row(count, [], |row| row.get(0)).unwrap()
}

/// A way to the budget, with its name.
type Door = (&'static str, fn(&Path));

/// SQLite reads no file whose write was cut, before somebody opens it to write. Whoever comes first may
/// only want to read: every way to the file begins so.
#[test]
fn a_write_that_was_cut_is_taken_back_by_whoever_comes_first() {
    let folder = Folder::of_0_2_0();
    drop(folder.open());
    let before = changes(&folder.budget());
    let doors: [Door; 5] = [
        ("read", |path| drop(open_reader(path).unwrap())),
        ("open", |path| {
            assert!(open_here(path, WHEN).unwrap().1.is_some());
        }),
        ("replace", |path| {
            let here = open_to_replace(path, WHEN).unwrap().1;
            assert!(matches!(here, Here::Budget(_)));
        }),
        ("copy", |path| {
            let copy = path.with_file_name("copy.db");
            copy_file(path, &copy).unwrap();
            assert_eq!(changes(&copy), changes(path));
            std::fs::remove_file(copy).unwrap();
        }),
        ("send", |path| drop(to_send(path).unwrap())),
    ];
    for (name, comes) in doors {
        cut(&folder.budget(), "application_rows");
        comes(&folder.budget());
        assert!(!journal(&folder.budget()).exists(), "{name}");
        assert_eq!(changes(&folder.budget()), before, "{name}");
        let (_, store) = folder.open();
        let problems = store.check().unwrap().problems;
        assert_eq!(problems, Vec::<String>::new(), "{name}");
    }

    // A cut before the first byte of the `-journal` leaves the file as it was.
    std::fs::write(journal(&folder.budget()), [0; 512]).unwrap();
    assert_eq!(changes(&folder.budget()), before);
    let (_, store) = folder.open();
    assert_eq!(store.budget().version, 17);
}

/// Without `queue.db` nobody would know that a budget is on its way.
#[test]
fn a_cut_in_the_file_of_the_machine_is_taken_back_too() {
    let folder = Folder::of_0_2_0();
    let (machine, store) = folder.open();
    machine.follow(&main_server(), 0, 9, "Connected").unwrap();
    drop((machine, store));
    std::fs::remove_file(folder.budget()).unwrap();
    // Many lines, so that it writes before the end.
    let queue = Connection::open(folder.file(MACHINE_FILE)).unwrap();
    queue
        .execute_batch(
            "WITH RECURSIVE many (one) AS (SELECT 1 UNION ALL SELECT one + 1 FROM many WHERE one < 5000)
             INSERT INTO admin_log (at, did) SELECT one, 'Did something, and this is a line' FROM many",
        )
        .unwrap();
    drop(queue);
    cut(&folder.file(MACHINE_FILE), "admin_log");
    assert!(is_there(&folder.budget()));
    let (machine, store) = open_here(&folder.budget(), WHEN).unwrap();
    assert!(store.is_none());
    assert_eq!(machine.follows().unwrap(), Some(main_server()));
}

/// SQLite takes a `-journal` for one of the file that has its name, whoever wrote it.
#[test]
fn what_is_left_of_a_cut_gets_into_no_other_file() {
    let (whole, folder) = (Folder::of_0_2_0(), Folder::of_0_2_0());
    drop((folder.open(), whole.open()));
    cut(&folder.budget(), "application_rows");
    let left = std::fs::read(journal(&folder.budget())).unwrap();
    let (machine, here) = open_to_replace(&folder.budget(), WHEN).unwrap();
    drop((machine, here));
    // Somebody removed the budget and not what is beside it.
    std::fs::remove_file(folder.budget()).unwrap();
    std::fs::write(journal(&folder.budget()), left).unwrap();
    assert_eq!(replace(&folder, &whole), None);
    assert!(!journal(&folder.budget()).exists());
    let (_, store) = folder.open();
    assert_eq!(store.check().unwrap().problems, Vec::<String>::new());
    assert_eq!(store.budget().version, 17);
}

/// The old budget is put away after a crash too, and its write may have been cut by the same one. It is kept
/// as what it was, so that whoever opens it with something else finds all of it.
#[test]
fn a_budget_that_was_cut_is_whole_before_it_is_kept() {
    let (whole, folder) = (Folder::of_0_2_0(), Folder::of_0_2_0());
    drop((folder.open(), whole.open()));
    let before = changes(&folder.budget());
    let (machine, here) = open_to_replace(&folder.budget(), WHEN).unwrap();
    drop(here);
    cut(&folder.budget(), "application_rows");
    let kept = put(&machine, &folder, &whole).unwrap();
    assert!(!journal(&kept).exists() && !journal(&folder.budget()).exists());
    assert_eq!(changes(&kept), before);
    let (_, store) = folder.open();
    assert_eq!(store.check().unwrap().problems, Vec::<String>::new());
}

/// Another program may be in the middle of a write, and it cannot be taken back then. The file is half of
/// something, so what it was is kept with it.
#[test]
fn a_file_in_the_middle_of_a_write_is_kept_with_what_it_was() {
    let (whole, folder) = (Folder::of_0_2_0(), Folder::of_0_2_0());
    drop((folder.open(), whole.open()));
    let before = changes(&folder.budget());
    let (machine, here) = open_to_replace(&folder.budget(), WHEN).unwrap();
    drop(here);
    let writes = write_a_part(&folder.budget(), "application_rows");
    let kept = put(&machine, &folder, &whole).unwrap();
    assert!(!journal(&folder.budget()).exists());
    // As it is found once that program was ended: nothing holds the file any more.
    let found = folder.file("found.db");
    std::fs::copy(&kept, &found).unwrap();
    std::fs::copy(journal(&kept), journal(&found)).unwrap();
    assert_eq!(changes(&found), before);
    drop(writes);
    let (_, store) = folder.open();
    assert_eq!(store.check().unwrap().problems, Vec::<String>::new());
}

#[test]
fn two_that_are_replaced_in_one_second_are_both_kept() {
    let (whole, folder) = (Folder::of_0_2_0(), Folder::empty());
    drop(folder.open());
    let first = replace(&folder, &whole).unwrap();
    let second = replace(&folder, &whole).unwrap();
    assert_ne!(first, second);
    for (kept, version) in [(first, 0), (second, 17)] {
        assert_eq!(Store::open(&kept).unwrap().budget().version, version);
    }
}

#[test]
fn a_new_file_that_was_never_decided_is_removed() {
    let folder = Folder::of_0_2_0();
    let new = new_file(&folder.budget());
    assert_eq!(new, folder.file("kanz.new.db"));
    std::fs::write(&new, "Half of a file").unwrap();
    std::fs::write(folder.file("kanz.new.db-wal"), "And more").unwrap();
    let (_, store) = folder.open();
    assert_eq!(store.budget().version, 17);
    assert!(!new.exists() && !folder.file("kanz.new.db-wal").exists());
    // Alone it is no budget either.
    let empty = Folder::empty();
    std::fs::write(new_file(&empty.budget()), "Half of a file").unwrap();
    assert!(!is_there(&empty.budget()));
}

#[test]
fn what_can_be_read_of_a_damaged_file_is_not_lost() {
    let folder = Folder::of_0_2_0();
    let old = Connection::open(folder.budget()).unwrap();
    old.execute_batch("DROP TABLE settings; DROP TABLE admin_log;")
        .unwrap();
    drop(old);
    // One that wants the budget itself is refused, and makes nothing of it.
    assert!(open_here(&folder.budget(), WHEN).is_err());
    let (machine, here) = open_to_replace(&folder.budget(), WHEN).unwrap();
    assert!(matches!(here, Here::Damaged));
    assert_eq!(connections(&machine).unwrap().len(), 5);
}

/// Going on would lose them, and the budget is there to be read.
#[test]
fn a_budget_that_can_be_read_is_not_replaced_when_its_apps_cannot() {
    let folder = Folder::of_0_2_0();
    let old = Connection::open(folder.budget()).unwrap();
    old.execute_batch("ALTER TABLE connections RENAME COLUMN kind TO sort")
        .unwrap();
    drop(old);
    let refused = open_to_replace(&folder.budget(), WHEN).err().unwrap();
    assert!(matches!(refused, StoreError::AppsUnread), "{refused}");
    let old = Connection::open(folder.budget()).unwrap();
    old.execute_batch("ALTER TABLE connections RENAME COLUMN sort TO kind")
        .unwrap();
    drop(old);
    assert_eq!(connections(&folder.open().0).unwrap().len(), 5);
}

#[test]
fn a_file_that_is_not_allowed_is_not_taken_for_a_damaged_one() {
    let folder = Folder::of_0_2_0();
    std::fs::rename(folder.budget(), folder.file("away.db")).unwrap();
    // A folder cannot be opened as a file, whoever asks.
    std::fs::create_dir(folder.budget()).unwrap();
    assert!(open_to_replace(&folder.budget(), WHEN).is_err());
    std::fs::remove_dir(folder.budget()).unwrap();
    std::fs::rename(folder.file("away.db"), folder.budget()).unwrap();
    assert_eq!(connections(&folder.open().0).unwrap().len(), 5);
}

#[test]
fn an_error_says_which_file_it_is_about() {
    let folder = Folder::empty();
    drop(folder.open());
    let queue = Connection::open(folder.file(MACHINE_FILE)).unwrap();
    queue.pragma_update(None, "user_version", 99).unwrap();
    let newer = open_here(&folder.budget(), WHEN).err().unwrap();
    assert!(matches!(newer, StoreError::OfMachine(_)));
    assert!(
        newer.to_string().starts_with("queue.db has version 99"),
        "{newer}"
    );
    drop(queue);
    std::fs::write(folder.file(MACHINE_FILE), "Something else").unwrap();
    let damaged = open_here(&folder.budget(), WHEN).err().unwrap();
    assert!(damaged.to_string().starts_with("queue.db: "), "{damaged}");
}

/// R1, R5.
#[test]
fn a_temporary_number_is_found_wherever_it_is() {
    let row = |entity: &str| {
        format!(
            "INSERT INTO application_rows VALUES (1, 99, '{entity}', {}, NULL, NULL)",
            REAL_NUMBERS_END + 1
        )
    };
    let changes = [
        row("transaction"),
        row("category"),
        row("group"),
        row("account"),
        "UPDATE changes SET id = 5000000000001 WHERE id = 16".to_owned(),
        "UPDATE applications SET version = 6000000000001 WHERE version = 17".to_owned(),
    ];
    for change in changes {
        let folder = Folder::of_0_2_0();
        let (_, store) = folder.open();
        assert!(!store.has_temporary_numbers().unwrap());
        let sql = store.connection();
        sql.execute_batch(&format!("PRAGMA foreign_keys = OFF; {change}"))
            .unwrap();
        assert!(store.has_temporary_numbers().unwrap(), "{change}");
    }
    assert_eq!(FILE_VERSION, 4);
}

/// R20: each is given once.
#[test]
fn the_temporary_numbers_only_go_up() {
    let folder = Folder::empty();
    let (machine, store) = folder.open();
    let first = machine.next_numbers().unwrap();
    assert_eq!(first, Numbers::TEMPORARY);
    let next = Numbers {
        record: first.record + 7,
        change: first.change + 5,
        version: first.version + 6,
    };
    machine.given_until(next).unwrap();
    assert_eq!(machine.next_numbers().unwrap(), next);
    machine.given_until(first).unwrap();
    let other = Numbers {
        change: next.change + 1,
        ..first
    };
    machine.given_until(other).unwrap();
    drop((machine, store));
    let expected = Numbers {
        change: other.change,
        ..next
    };
    assert_eq!(folder.open().0.next_numbers().unwrap(), expected);
}
