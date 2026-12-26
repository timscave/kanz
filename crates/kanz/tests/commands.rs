//! The command line, on its own and beside a server.

mod common;

use std::os::unix::fs::PermissionsExt;

use common::{Kanz, ask_to_stop, wait};
use kanz_commands::admin::ADMIN;
use kanz_commands::{ALL, Door};
use serde_json::{Value, json};

#[test]
fn every_operation_is_a_command() {
    let kanz = Kanz::empty();
    let help = kanz.run(&["--help"]).out;
    let commands: Vec<_> = help
        .lines()
        .filter_map(|line| line.strip_prefix("  ")?.split_whitespace().next())
        .collect();
    for operation in ALL.iter() {
        let name = operation.name().replace('_', "-");
        assert!(commands.contains(&name.as_str()), "there is no {name}");
        let help = kanz.run(&["help", operation.name()]);
        assert_eq!(help.code, 0, "{name}: {}", help.err);
        let schema = operation.input_schema();
        for (field, _) in schema["properties"].as_object().into_iter().flatten() {
            let shown = field.to_uppercase();
            let ways = [
                format!("--{}", field.replace('_', "-")),
                format!("[{shown}]"),
                format!("<{shown}>"),
            ];
            let has = ways.iter().any(|way| help.out.contains(way));
            assert!(has, "{name} does not take {field}:\n{}", help.out);
        }
    }
}

#[test]
fn what_is_about_the_file_and_the_apps_has_a_command() {
    let kanz = Kanz::with_the_sample();
    let made = kanz.ask(&["tokens", "create", "A script"]);
    let number = made["id"].to_string();
    let network = "[network]\nhost = \"127.0.0.1\"\nallow_remote = true\n";
    std::fs::write(kanz.file("kanz.toml"), network).unwrap();
    let made = kanz.ask(&["devices", "add", "A laptop", "--to", "laptop.kanz"]);
    let device = made["device"].to_string();
    // The folder is opened by a program of the test.
    let programs = tempfile::tempdir().unwrap();
    let opened = programs.path().join("opened");
    let script = format!("#!/bin/sh\necho \"$1\" > \"{}\"\n", opened.display());
    let program = programs.path().join("xdg-open");
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();

    let commands: [(&str, &[&str]); 12] = [
        ("get_status", &["status"]),
        ("add_connection", &["tokens", "create", "Another"]),
        ("connect_assistant", &["connections", "assistant"]),
        ("revoke_connection", &["connections", "revoke", &number]),
        ("check_books", &["check"]),
        ("make_backup", &["backups", "make"]),
        ("export_budget", &["export"]),
        ("open_backups", &["backups", "open"]),
        ("get_admin_log", &["log", "--admin"]),
        ("list_devices", &["devices", "list"]),
        (
            "add_device",
            &["devices", "add", "Another", "--to", "another.kanz"],
        ),
        ("revoke_device", &["devices", "revoke", &device]),
    ];
    for one in ADMIN.iter().filter(|one| one.definition.is_at(Door::Cli)) {
        let command = commands.iter().find(|(name, _)| *name == one.name());
        let (_, args) = command.unwrap_or_else(|| panic!("{} has no command", one.name()));
        let mut command = kanz.command(args);
        // A screen, and no systemd that knows of another.
        command.env("PATH", programs.path()).env("DISPLAY", ":7");
        let done = command.output().unwrap();
        assert!(done.status.success(), "{args:?}: {done:?}");
        assert!(!done.stdout.is_empty(), "{args:?}");
    }
    wait(|| std::fs::read_to_string(&opened).is_ok_and(|folder| folder.ends_with('\n')));
    let folder = std::fs::read_to_string(&opened).unwrap();
    assert_eq!(folder.trim_end(), kanz.file("backups").to_str().unwrap());
}

#[test]
fn a_command_answers_the_same_with_and_without_a_server() {
    let kanz = Kanz::with_the_sample();
    let alone = kanz.ask(&["get-month", "2026-12"]);
    assert_eq!(alone["ready_to_assign"]["amount"]["milli"], 1_250_000);
    assert!(!kanz.file("server.json").exists(), "nothing is left behind");
    let serving = kanz.serve();
    assert_eq!(kanz.ask(&["get-month", "2026-12"]), alone);
    assert_eq!(kanz.ask(&["get-month"]), alone, "the month it is");
    drop(serving);
    // It was killed: what it left behind does not stand in the way.
    assert!(kanz.file("server.json").exists());
    assert_eq!(kanz.ask(&["get-month"]), alone);
}

/// `server.json` comes along with a copy, and names the server of the first folder, which answers.
#[test]
fn a_command_on_a_copy_of_the_folder_leaves_the_first_budget_alone() {
    let kanz = Kanz::with_the_sample();
    let mut serving = kanz.serve();
    let (address, before) = (kanz.address(), kanz.ask(&["export", "--to", "-"]));
    let copy = kanz.copied();
    assert_eq!(copy.address(), address);
    let status = copy.ask(&["status"]);
    assert_eq!(status["file"], copy.file("kanz.db").to_str().unwrap());
    assert_eq!(status["server"], "not running");
    let assign = ["assign", "--category", "Groceries", "--add", "50"];
    copy.ask(&assign);
    assert_ne!(copy.ask(&["export", "--to", "-"]), before);

    // With a server of its own too.
    let of_the_copy = copy.serve();
    assert_eq!(
        copy.ask(&["status"])["server"]["process"],
        of_the_copy.0.id()
    );
    copy.ask(&assign);

    assert_eq!(kanz.address(), address);
    assert!(serving.0.try_wait().unwrap().is_none(), "it still runs");
    assert_eq!(kanz.ask(&["export", "--to", "-"]), before);

    // The same folder by another path is no copy.
    let link = kanz.data().with_file_name("link");
    std::os::unix::fs::symlink(kanz.data(), &link).unwrap();
    let status = kanz.ask(&["status", "--data-dir", link.to_str().unwrap()]);
    assert_eq!(status["server"]["process"], serving.0.id());
}

#[test]
fn a_write_reads_in_history_and_can_be_taken_back() {
    let kanz = Kanz::with_the_sample();
    let tried = kanz.ask(&[
        "assign",
        "--category",
        "Groceries",
        "--add",
        "50",
        "--dry-run",
    ]);
    assert_eq!(tried["dry_run"], true);
    let made = kanz.ask(&["assign", "--category", "Groceries", "--add", "40+10"]);
    assert_eq!(made["did"], tried["did"]);
    let listed = kanz.ask(&["log", "--limit", "1"]);
    assert_eq!(listed["changes"][0]["did"], made["did"]);
    let undone = kanz.run(&["undo"]);
    let says = "Undone: Assigned 50.00 to Groceries\n";
    assert!(undone.out.starts_with(says), "{undone:?}");

    let splits = json!([
        {"category": "Groceries", "amount": 10},
        {"category": "Fuel", "amount": 5},
    ]);
    let split = kanz.ask(&[
        "add-transaction",
        "--amount",
        "15",
        "--account",
        "Cash",
        "--splits",
        &splits.to_string(),
        "--dry-run=no",
    ]);
    assert_eq!(split["effect"]["categories"].as_array().unwrap().len(), 2);
}

#[test]
fn a_refusal_has_its_own_exit_code_and_goes_to_the_standard_error() {
    let kanz = Kanz::with_the_sample();
    let refused = kanz.run(&["get-category", "Grocries"]);
    assert_eq!((refused.code, refused.out.as_str()), (1, ""));
    assert!(
        refused.err.contains("Groceries, in Everyday"),
        "{refused:?}"
    );
    let refused = kanz.run(&["get-category", "Grocries", "--json"]);
    let problem: Value = serde_json::from_str(&refused.err).unwrap();
    assert_eq!(problem["code"], "not_found");
    assert_eq!(kanz.run(&["get-month", "December"]).code, 2);
    assert_eq!(kanz.run(&["transfer"]).code, 2);
    assert_eq!(kanz.run(&["nothing"]).code, 2);
}

#[test]
fn without_a_budget_nothing_is_made() {
    let kanz = Kanz::empty();
    let refused = kanz.run(&["get-overview"]);
    assert_eq!(refused.code, 1);
    assert!(refused.err.contains("kanz init"), "{refused:?}");
    assert!(!kanz.data().exists());

    let made = kanz.run(&["init"]);
    assert!(made.out.starts_with("Made an empty budget"), "{made:?}");
    let named = made.out.trim_end().split_once("start it with kanz ");
    let named: Vec<_> = named.unwrap().1.split(' ').collect();
    let mode = std::fs::metadata(kanz.data()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    let again = kanz.run(&["init"]);
    assert!(again.out.contains("left as it is"), "{again:?}");
    let refused = kanz.run(&["get-overview", "--json"]);
    assert!(refused.err.contains("not_set_up"), "{refused:?}");
    // As it is written there.
    kanz.ask(&named);
    assert_eq!(kanz.ask(&["get-settings"])["currency"], "MAD");
    assert_eq!(kanz.run(&["seed"]).code, 1, "there is a budget already");
}

#[test]
fn one_server_has_a_data_directory() {
    let kanz = Kanz::with_the_sample();
    let mut serving = kanz.serve();
    let pid = serving.0.id().to_string();
    let address = kanz.address();
    let file = std::fs::metadata(kanz.file("server.json")).unwrap();
    assert_eq!(file.permissions().mode() & 0o777, 0o600);

    let second = kanz.run(&["serve"]);
    assert_eq!(second.code, 3);
    assert!(second.err.contains(&pid), "{second:?}");
    assert!(second.err.contains(address["url"].as_str().unwrap()));
    kanz.ask(&["backups", "make"]);
    assert_eq!(kanz.run(&["backups", "restore", "2026-12-15"]).code, 3);
    assert_eq!(kanz.run(&["migrate"]).code, 3);
    assert_eq!(
        kanz.ask(&["status"])["server"]["process"],
        serving.0.id(),
        "it says who has it"
    );

    ask_to_stop(&pid);
    assert!(serving.0.wait().unwrap().success());
    assert!(!kanz.file("server.json").exists());
    for log in ["kanz.db-wal", "queue.db-wal"] {
        assert!(!kanz.file(log).exists(), "the file is whole");
    }
}

#[test]
fn everything_can_be_taken_out() {
    let kanz = Kanz::with_the_sample();
    let to = kanz.file("all.json");
    let to = to.to_str().unwrap();
    kanz.ask(&["export", "--to", to]);
    let all: Value = serde_json::from_str(&std::fs::read_to_string(to).unwrap()).unwrap();
    let count = kanz.ask(&["find-transactions"])["count"].as_u64().unwrap();
    let count = usize::try_from(count).unwrap();
    assert!(all["transactions"].as_array().unwrap().len() >= count);
    let refused = kanz.run(&["export", "--to", to]);
    assert_eq!(refused.code, 1, "never over a file that is there");
    let mut csv = kanz.command(&["export", "--format", "csv", "--to", "-"]);
    assert_eq!(&csv.output().unwrap().stdout[..2], b"PK");
    let log = kanz.ask(&["log", "--admin"]);
    assert_eq!(log[0]["did"], "Exported everything as CSV");
}

#[test]
fn the_books_are_checked() {
    let kanz = Kanz::with_the_sample();
    assert_eq!(kanz.ask(&["check"])["fine"], true);
    let file = rusqlite::Connection::open(kanz.file("kanz.db")).unwrap();
    let changed = file.execute(
        "UPDATE category_months SET assigned = assigned + 1000
         WHERE (category_id, month) IN
         (SELECT category_id, month FROM category_months WHERE assigned > 0 LIMIT 1)",
        [],
    );
    assert_eq!(changed.unwrap(), 1);
    drop(file);
    let wrong = kanz.run(&["check"]);
    assert_eq!(wrong.code, 4, "{wrong:?}");
    assert!(wrong.out.contains("Problems"), "{wrong:?}");
}

#[test]
fn a_backup_is_restored() {
    let kanz = Kanz::with_the_sample();
    let kept = kanz.ask(&["tokens", "create", "Kept"]);
    let cut = kanz.ask(&["tokens", "create", "Cut"]);
    let backups = kanz.ask(&["backups", "make"]);
    assert_eq!(backups["files"][0]["name"], "kanz-2026-12-15.db");
    let before = kanz.ask(&["get-month"]);
    kanz.ask(&["assign", "--category", "Groceries", "--add", "50"]);
    kanz.ask(&["tokens", "revoke", &cut["id"].to_string()]);
    assert_ne!(kanz.ask(&["get-month"]), before);

    let restored = kanz.ask(&["backups", "restore", "2026-12-15"]);
    let replaced = restored["replaced"].as_str().unwrap();
    assert!(std::path::Path::new(replaced).exists());
    assert_eq!(kanz.ask(&["get-month"]), before);
    assert_eq!(kanz.ask(&["check"])["fine"], true);
    let tokens = kanz.ask(&["tokens", "list"]);
    // The apps are those of the machine, so they are as they were (R3).
    assert_eq!(tokens.as_array().unwrap().len(), 2);
    for one in tokens.as_array().unwrap() {
        let stands = one["revoked"].is_null();
        assert_eq!(stands, one["id"] == kept["id"], "{one}");
    }

    // The budget is lost, and the backup is there.
    std::fs::remove_file(kanz.file("kanz.db")).unwrap();
    let backups = kanz.ask(&["backups", "list"]);
    assert_eq!(backups.as_array().unwrap().len(), 1);
    kanz.ask(&["backups", "restore", "2026-12-15"]);
    assert_eq!(kanz.ask(&["get-month"]), before);
}

/// "Copy" is the budget on another machine. The daily files are backups.
fn says_backup(text: &str) {
    let text = text.to_lowercase();
    for word in text.split(|letter: char| !letter.is_alphanumeric()) {
        let is_copy = ["copy", "copies", "copied"].contains(&word);
        assert!(!is_copy, "{word}: {text}");
    }
}

#[test]
fn the_daily_files_are_called_backups() {
    let kanz = Kanz::with_the_sample();
    let helps: [&[&str]; 7] = [
        &["--help"],
        &["status", "--help"],
        &["backups", "--help"],
        &["backups", "list", "--help"],
        &["backups", "make", "--help"],
        &["backups", "open", "--help"],
        &["backups", "restore", "--help"],
    ];
    for args in helps {
        let help = kanz.run(args);
        assert_eq!(help.code, 0, "{help:?}");
        // The budget of another computer has a copy here, and that is what it is called.
        let is_of_syncing = |line: &&str| {
            let name = line.split_whitespace().next();
            name.is_some_and(|name| ["connect", "promote", "sync"].contains(&name))
        };
        let lines: Vec<_> = help
            .out
            .lines()
            .filter(|line| !is_of_syncing(line))
            .collect();
        says_backup(&lines.join("\n"));
    }
    for one in ADMIN.iter() {
        let definition = &one.definition;
        says_backup(definition.title);
        says_backup(definition.description);
        for (_, why) in definition.not_at {
            says_backup(why);
        }
        says_backup(&json!((definition.input)()).to_string());
        if let Some(output) = definition.output {
            says_backup(&json!(output()).to_string());
        }
    }

    // What is refused, and what the admin log says.
    let missing = kanz.run(&["backups", "restore", "2020-01-01"]);
    assert_eq!(missing.code, 1, "{missing:?}");
    assert!(missing.err.contains("There is no backup"), "{missing:?}");
    says_backup(&missing.err);
    kanz.ask(&["backups", "make"]);
    kanz.ask(&["backups", "restore", "2026-12-15"]);
    let log = kanz.ask(&["log", "--admin"]);
    assert_eq!(log[0]["did"], "Restored the backup kanz-2026-12-15.db");

    let name = "backups/kanz-2026-12-15.db";
    let file = rusqlite::Connection::open(kanz.file(name)).unwrap();
    let changed = file.execute(
        "UPDATE category_months SET assigned = assigned + 1000 WHERE assigned > 0",
        [],
    );
    assert!(changed.unwrap() > 0);
    drop(file);
    let wrong = kanz.run(&["backups", "restore", "2026-12-15"]);
    assert_eq!(wrong.code, 1, "{wrong:?}");
    let says = "The backup does not add up";
    assert!(wrong.err.contains(says), "{wrong:?}");
    says_backup(&wrong.err);
}

#[test]
fn the_limits_are_those_of_the_file() {
    let kanz = Kanz::with_the_sample();
    std::fs::write(kanz.file("kanz.toml"), "[limits]\namount = 99.5\n").unwrap();
    let limits = kanz.ask(&["limits"]);
    assert_eq!(limits["amount"]["milli"], 99_500);
    assert_eq!(limits["assistant"], "no limits");
    std::fs::write(kanz.file("kanz.toml"), "[assistant]\nlines = 7\n").unwrap();
    let limits = kanz.ask(&["limits"]);
    assert_eq!(limits["assistant"]["lines"], 7);
    assert_eq!(limits["lines"], 50);
    std::fs::write(kanz.file("kanz.toml"), "[limits]\namounts = 5\n").unwrap();
    let refused = kanz.run(&["limits"]);
    assert_eq!(refused.code, 2);
    assert!(refused.err.contains("kanz.toml"), "{refused:?}");
}

#[test]
fn a_server_that_is_starting_is_waited_for() {
    let kanz = Kanz::with_the_sample();
    let mut serve = kanz.command(&["serve"]);
    let serving = serve.stdout(std::process::Stdio::null()).spawn().unwrap();
    let mut serving = common::Serving(serving);
    kanz.ask(&["get-overview"]);
    wait(|| {
        // The command may have had the budget first: then the server gave way.
        kanz.file("server.json").exists() || serving.0.try_wait().unwrap().is_some()
    });
}
