//! A restored backup, and which budget a file is of. The rules are those of
//! `docs/architecture/sync.md`.

use std::path::{Path, PathBuf};

use jiff::tz::TimeZone;
use kanz_commands::admin::admin;
use kanz_commands::{
    Caller, Clock, Commands, Door, Limits, Restored, Who, restore, sample, token_hash,
};
use kanz_ops::{Code, Problem};
use kanz_store::{Standing, connections, copy_file};
use rusqlite::Connection;
use serde_json::json;

const OF_0_1_0: &str = include_str!("../../kanz-store/tests/files/budget-0.1.0.sql");
const OF_0_2_0: &str = include_str!("../../kanz-store/tests/files/budget-0.2.0.sql");

struct Folder(tempfile::TempDir);

fn clock() -> Clock {
    let clock = Clock::fixed(TimeZone::UTC, 0);
    clock.set("2026-12-15".parse().unwrap(), 9, 0);
    clock
}

impl Folder {
    fn empty() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    /// With the sample budget, which was started.
    fn sample() -> Self {
        let folder = Self::empty();
        drop(sample::seed(&folder.budget(), TimeZone::UTC).unwrap());
        folder
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn budget(&self) -> PathBuf {
        self.file("kanz.db")
    }

    fn open(&self) -> Commands {
        Commands::open(&self.budget(), clock(), Limits::default()).unwrap()
    }

    fn standing(&self) -> Standing {
        self.open().machine().standing().unwrap()
    }

    fn backup(&self) -> PathBuf {
        let backup = self.file("backup.db");
        copy_file(&self.budget(), &backup).unwrap();
        backup
    }

    fn restore(&self, backup: &Path) -> Result<Restored, Problem> {
        restore(&self.budget(), backup, clock().now())
    }

    /// What is said when a backup is refused. Nothing is changed by it.
    fn refuses(&self, backup: &Path) -> String {
        let before = (self.standing(), self.open().budget().version);
        let problem = self.restore(backup).unwrap_err();
        assert_eq!(problem.code, Code::Refused, "{problem}");
        assert!(problem.next.is_some(), "{problem}");
        assert_eq!((self.standing(), self.open().budget().version), before);
        assert!(!self.file("kanz.new.db").exists());
        problem.message
    }

    fn tell(&self, sql: &str) {
        let queue = Connection::open(self.file("queue.db")).unwrap();
        queue.execute_batch(sql).unwrap();
    }
}

fn identity(commands: &Commands) -> String {
    commands.store().identity().to_owned()
}

fn spend(commands: &Commands, title: &str) {
    let input = json!({
        "amount": 1, "title": title, "category": "Groceries", "account": "Cash"
    });
    commands
        .call("add_transaction", input, Caller::OWNER)
        .unwrap();
}

/// R40, and the history of a machine.
#[test]
fn a_restored_backup_counts_more_and_is_another_history() {
    let folder = Folder::sample();
    let commands = folder.open();
    let own = identity(&commands);
    let app = commands.connect("Sheet", "token").unwrap();
    let backup = folder.backup();
    let before = commands.budget();
    spend(&commands, "After the backup");
    let first = commands.machine().standing().unwrap();
    drop(commands);
    assert_eq!(folder.standing(), first, "a start changes nothing");

    let kept = folder.restore(&backup).unwrap().kept.unwrap();
    let commands = folder.open();
    let second = commands.machine().standing().unwrap();
    assert_eq!(identity(&commands), own);
    assert_eq!((first.replaced, second.replaced), (0, 1));
    assert_eq!((second.seen, commands.store().replaced()), (1, 1));
    assert_ne!(second.history, first.history);
    assert_eq!(second.name, first.name);
    assert_eq!(commands.budget(), before);
    let all = connections(&commands.machine()).unwrap();
    assert_eq!((all.len(), all[0].id), (1, app.id));
    assert_eq!(all[0].revoked, None);
    let log = kanz_store::admin_log(&commands.machine(), 1).unwrap();
    assert_eq!(log[0].did, "Restored the backup backup.db");
    drop(commands);
    assert_eq!(folder.standing(), second);

    // The one it replaced is whole, and can be restored too. The count goes on.
    folder.restore(&kept).unwrap();
    let commands = folder.open();
    assert_eq!(commands.budget().version, before.version + 1);
    let third = commands.machine().standing().unwrap();
    assert_eq!(third.replaced, 2);
    assert!(![&first.history, &second.history].contains(&&third.history));
}

/// R3: the devices are not in a backup. Whoever was let in since is let in, and whoever was cut off
/// since stays out, also with the number it had in the changes of the backup.
#[test]
fn a_restored_backup_changes_nothing_of_who_is_let_in() {
    let folder = Folder::sample();
    let commands = folder.open();
    let add = |commands: &Commands, name| {
        let hash = token_hash(name);
        Who::Device(commands.add_device(name, &hash).unwrap().device)
    };
    let write = |commands: &Commands, who| {
        let input = json!({"category": "Fuel", "add": 1});
        let door = Door::Api;
        commands.call("assign", input, Caller { door, who })
    };
    let (kept, lost) = (add(&commands, "Laptop"), add(&commands, "Lost"));
    write(&commands, kept).unwrap();
    write(&commands, lost).unwrap();
    let backup = folder.backup();
    let revoke = admin("revoke_device").unwrap().run;
    let number = json!({"device": lost.connection()});
    revoke(number, &commands, Who::Owner).unwrap();
    let later = add(&commands, "Later");
    drop(commands);

    for backup in [
        backup.clone(),
        folder.restore(&backup).unwrap().kept.unwrap(),
    ] {
        folder.restore(&backup).unwrap();
        let commands = folder.open();
        let lets_in = |name| {
            let hash = token_hash(name);
            let who = commands.connected(&hash, |_| true).unwrap();
            let known = commands.device(&hash).map(Who::Device);
            assert_eq!(known, who, "{name}");
            who
        };
        let who = ["Laptop", "Later", "Lost"].map(lets_in);
        assert_eq!(who, [Some(kept), Some(later), None]);
        write(&commands, kept).unwrap();
        write(&commands, later).unwrap();
        let version = commands.budget().version;
        let refused = write(&commands, lost).unwrap_err();
        assert_eq!(refused.code, Code::Unauthorized);
        assert_eq!(commands.budget().version, version);
    }

    // And another machine lets nobody in.
    let other = Folder::empty();
    other.restore(&backup).unwrap();
    let there = other.open();
    for name in ["Laptop", "Later", "Lost"] {
        assert!(there.device(&token_hash(name)).is_none(), "{name}");
        assert_eq!(there.connected(&token_hash(name), |_| true).unwrap(), None);
    }
}

#[test]
fn a_backup_counts_more_than_all_that_is_known() {
    let folder = Folder::sample();
    let mut store = kanz_store::Store::open(&folder.budget()).unwrap();
    store.set_replaced(6).unwrap();
    drop(store);
    let backup = folder.backup();
    folder.restore(&backup).unwrap();
    assert_eq!(folder.standing().replaced, 7);
    folder.restore(&backup).unwrap();
    assert_eq!(folder.standing().replaced, 8);
}

#[test]
fn two_budgets_are_two_and_a_copy_is_the_same() {
    let (one, two) = (Folder::empty(), Folder::empty());
    let own = identity(&one.open());
    assert_ne!(own, identity(&two.open()));
    assert_eq!(identity(&one.open()), own);
    let elsewhere = Folder::empty();
    copy_file(&one.budget(), &elsewhere.budget()).unwrap();
    let there = elsewhere.open();
    assert_eq!(identity(&there), own);
    assert_ne!(
        there.machine().standing().unwrap().name,
        one.standing().name
    );
}

/// R3, R40: on another machine, where there may be nothing yet.
#[test]
fn a_backup_of_another_machine_brings_the_budget_and_no_app() {
    let from = Folder::sample();
    let commands = from.open();
    let app = commands.connect("Sheet", "token").unwrap();
    let who = kanz_commands::Who::Script(app.id);
    let caller = Caller {
        door: kanz_commands::Door::Api,
        who,
    };
    let input = json!({
        "amount": 1, "title": "By the sheet", "category": "Groceries", "account": "Cash"
    });
    commands.call("add_transaction", input, caller).unwrap();
    let backup = from.backup();
    let made = |commands: &Commands| {
        kanz_store::log::made_since(commands.store().connection(), app.id, 0).unwrap()
    };
    assert_eq!(made(&commands), 1);

    let new = Folder::empty();
    // Kanz was opened here once, and no budget was started. An app was let in already.
    let opened = Folder::empty();
    let there = opened.open();
    there.connect("Here", "token").unwrap();
    drop(there);
    for (folder, apps) in [(&new, 0), (&opened, 1)] {
        folder.restore(&backup).unwrap();
        let there = folder.open();
        assert_eq!(identity(&there), identity(&commands));
        assert_eq!(there.budget().version, commands.budget().version);
        assert_eq!(there.store().replaced(), 1);
        assert_eq!(connections(&there.machine()).unwrap().len(), apps);
        // The number is another app here.
        assert_eq!(made(&there), 0);
        assert_eq!(there.check().unwrap(), Vec::<String>::new());
    }
    assert_ne!(new.standing().name, from.standing().name);
}

/// R45: from before a budget had an identity. Its first version tells whose it is.
#[test]
fn an_old_backup_is_known_by_its_first_version() {
    for (dump, other) in [(OF_0_1_0, OF_0_2_0), (OF_0_2_0, OF_0_1_0)] {
        let folder = Folder::empty();
        let write = |name: &str, dump: &str| {
            let path = folder.file(name);
            let file = Connection::open(&path).unwrap();
            file.execute_batch(dump).unwrap();
            path
        };
        write("kanz.db", dump);
        let own = identity(&folder.open());
        let backup = write("old.db", dump);
        let bytes = std::fs::read(&backup).unwrap();
        folder.restore(&backup).unwrap();
        assert_eq!(identity(&folder.open()), own);
        assert_eq!(folder.standing().replaced, 1);
        assert_eq!(std::fs::read(&backup).unwrap(), bytes, "it is only read");

        let of_another = "The backup is of another budget than the one here.";
        let other = write("other.db", other);
        assert_eq!(folder.refuses(&other), of_another);
        assert_eq!(Folder::sample().refuses(&backup), of_another);

        // Where there is none, it gets one of its own.
        let empty = Folder::empty();
        empty.restore(&backup).unwrap();
        assert_ne!(identity(&empty.open()), own);

        // With the budget lost, nothing is left to compare it with.
        std::fs::remove_file(folder.budget()).unwrap();
        folder.restore(&backup).unwrap();
        assert_eq!(identity(&folder.open()), own);
    }
}

/// R4: from the decision on it happens, so nobody is told that it did not.
#[test]
fn a_restore_that_cannot_be_finished_says_that_it_is_decided() {
    let folder = Folder::sample();
    let backup = folder.backup();
    let commands = folder.open();
    let before = commands.budget();
    spend(&commands, "After the backup");
    drop(commands);
    // The budget that is replaced cannot be kept.
    std::fs::write(folder.file("backups"), "This is no folder").unwrap();
    let problem = folder.restore(&backup).unwrap_err();
    assert!(problem.message.contains("That is decided"), "{problem}");
    let next = Commands::open(&folder.budget(), clock(), Limits::default());
    let problem = next.err().unwrap();
    assert!(problem.message.contains("That is decided"), "{problem}");
    std::fs::remove_file(folder.file("backups")).unwrap();
    assert_eq!(folder.open().budget(), before);
    assert_eq!(folder.standing().replaced, 1);
}

/// R45.
#[test]
fn a_backup_of_another_budget_is_refused_where_there_is_one() {
    let (one, two) = (Folder::sample(), Folder::sample());
    let backup = two.backup();
    let said = one.refuses(&backup);
    assert_eq!(said, "The backup is of another budget than the one here.");
}

/// R1, R5: numbers that only this machine knew.
#[test]
fn a_file_with_temporary_numbers_is_no_backup() {
    let folder = Folder::sample();
    let offline = folder.backup();
    let file = Connection::open(&offline).unwrap();
    let numbered = "INSERT INTO application_rows
        SELECT version, 99, entity, 4000000000001, NULL, NULL FROM application_rows
        WHERE entity = 'note' OR entity = 'transaction' LIMIT 1";
    file.execute(numbered, []).unwrap();
    drop(file);
    let said = folder.refuses(&offline);
    assert!(said.contains("while the main server was away"), "{said}");
}

/// R5, R41.
#[test]
fn a_machine_that_does_not_decide_about_the_budget_restores_nothing() {
    let folder = Folder::sample();
    let backup = folder.backup();
    folder.tell("UPDATE machine SET seen = 3");
    let said = folder.refuses(&backup);
    assert_eq!(
        said,
        "Another machine is the main server of this budget now."
    );
    folder.tell("UPDATE machine SET main_address = 'http://127.0.0.1:1', main_token = 'x'");
    let said = folder.refuses(&backup);
    assert_eq!(
        said,
        "This machine has a copy of the budget of a main server."
    );
}

/// R40, R41: a count is of one budget. That of the one that was lost says nothing about the next one, nor
/// does it matter who is the main server of the lost one.
#[test]
fn a_backup_of_another_budget_goes_on_with_its_own_count() {
    let another = Folder::sample();
    let first = another.backup();
    another.restore(&first).unwrap();
    std::fs::remove_file(first).unwrap();
    let another_backup = another.backup();
    for (counts, own_after) in [
        ("replaced = 5, seen = 5", Some(6)),
        ("replaced = 5, seen = 8", None),
    ] {
        let folder = Folder::sample();
        let own_backup = folder.backup();
        drop(folder.open());
        folder.tell(&format!("UPDATE machine SET {counts}"));
        std::fs::remove_file(folder.budget()).unwrap();
        // Without the budget, `queue.db` still knows which one it was.
        match (folder.restore(&own_backup), own_after) {
            (Ok(_), Some(count)) => {
                assert_eq!(folder.standing().replaced, count);
                std::fs::remove_file(folder.budget()).unwrap();
            }
            (Err(problem), None) => assert_eq!(
                problem.message,
                "Another machine is the main server of this budget now."
            ),
            (restored, _) => panic!("{counts}: {restored:?}"),
        }
        folder.restore(&another_backup).unwrap();
        let commands = folder.open();
        let standing = commands.machine().standing().unwrap();
        assert_eq!((standing.replaced, standing.seen), (2, 2), "{counts}");
        assert_eq!(commands.store().replaced(), 2);
        assert_eq!(identity(&commands), identity(&another.open()));
        spend(&commands, "It is a main server");
    }
}

#[test]
fn what_is_no_whole_budget_is_refused() {
    let folder = Folder::sample();
    let file = |name: &str, content: &[u8]| {
        let path = folder.file(name);
        std::fs::write(&path, content).unwrap();
        path
    };
    let other = folder.file("other.db");
    Connection::open(&other)
        .unwrap()
        .execute_batch("CREATE TABLE things (id INTEGER); PRAGMA user_version = 3;")
        .unwrap();
    for path in [
        file("empty.db", b""),
        file(
            "words.db",
            b"Not a budget at all, and long enough to be read as one.",
        ),
        folder.file("queue.db"),
        other,
    ] {
        let said = folder.refuses(&path);
        assert!(said.ends_with("is no budget of Kanz."), "{said}");
    }

    let wrong = folder.backup();
    let file = Connection::open(&wrong).unwrap();
    file.execute(
        "UPDATE transactions SET amount = amount + 1 WHERE id = 2",
        [],
    )
    .unwrap();
    drop(file);
    let said = folder.refuses(&wrong);
    assert!(said.starts_with("The backup does not add up: "), "{said}");
}

/// R4: what was there is kept, whatever state it is in.
#[test]
fn a_damaged_budget_is_kept_and_replaced() {
    let folder = Folder::sample();
    let commands = folder.open();
    let own = identity(&commands);
    commands.connect("Sheet", "token").unwrap();
    let backup = folder.backup();
    drop(commands);
    std::fs::write(folder.budget(), "What the disk made of it").unwrap();
    let another = Folder::sample().backup_kept();
    let problem = folder.restore(&another.1).unwrap_err();
    assert_eq!(problem.code, Code::Refused, "it is still that budget");

    let kept = folder.restore(&backup).unwrap().kept.unwrap();
    assert_eq!(std::fs::read(kept).unwrap(), b"What the disk made of it");
    let commands = folder.open();
    assert_eq!(identity(&commands), own);
    assert_eq!(connections(&commands.machine()).unwrap().len(), 1);
    assert_eq!(commands.store().replaced(), 1);
}

impl Folder {
    /// Its backup, with the folder that has it.
    fn backup_kept(self) -> (Self, PathBuf) {
        let backup = self.backup();
        (self, backup)
    }
}
