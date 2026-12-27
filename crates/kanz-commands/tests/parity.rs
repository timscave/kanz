//! `docs/parity.json` says what the operations are and at which doors, each is fit for all of them,
//! and what the page asks for can be asked at the others.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use kanz_commands::admin::ADMIN;
use kanz_commands::sync::SYNC;
use kanz_commands::{ALL, Door};
use kanz_ops::{Definition, Method};
use serde_json::{Map, Value, json};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/parity.json");
const PAGE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ui/src");

/// What a person can do in the app and an assistant cannot, whatever a definition gives as reason.
const FOR_THE_APP_ALONE: [&str; 1] = ["connect_assistant"];

/// What the page asks for that is no operation: how it holds the budget in memory and follows it.
/// Another client asks an operation in place of them.
const HOW_THE_PAGE_FOLLOWS: [&str; 2] = ["/snapshot", "/events"];

fn definitions() -> Vec<Definition> {
    let of_the_budget = ALL.iter().map(|one| one.definition);
    of_the_budget
        .chain(SYNC.iter().map(|one| one.definition))
        .chain(ADMIN.iter().map(|one| one.definition))
        .collect()
}

#[test]
fn the_file_has_every_operation() {
    let operations: Vec<Value> = definitions()
        .iter()
        .map(|one| {
            let doors: Vec<_> = Door::ASKED_AT
                .into_iter()
                .filter(|door| one.is_at(*door))
                .map(Door::word)
                .collect();
            let mut operation = json!({
                "name": one.name,
                "route": format!("{} /v1{}", one.method.word(), one.path),
                "kind": one.kind,
                "doors": doors,
            });
            if !one.not_at.is_empty() {
                let reasons = one.not_at.iter();
                let reasons: Map<_, _> = reasons
                    .map(|(door, why)| (door.word().to_owned(), json!(why)))
                    .collect();
                operation["not_at"] = reasons.into();
            }
            operation
        })
        .collect();
    let written = serde_json::to_string_pretty(&operations).unwrap() + "\n";
    if std::env::var_os("KANZ_WRITE").is_some() {
        std::fs::write(FILE, &written).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(FILE).unwrap(),
        written,
        "run KANZ_WRITE=1 cargo test -p kanz-commands --test parity"
    );
}

/// A file of the page, by its place under `ui/src`, and what is in it.
type Source = (String, String);

/// The files that ask a server. Every other one goes through them.
const ASK: [&str; 2] = ["store/server.ts", "store/rules.ts"];

/// The file that asks the window for updates, at `/shell/`. It knows nothing of the budget.
const ASKS_THE_WINDOW: &str = "updates/shell.ts";

/// The page as it runs: without its tests, its sample and what is generated.
fn page() -> Vec<Source> {
    fn look(folder: &Path, found: &mut Vec<PathBuf>) {
        for one in std::fs::read_dir(folder).unwrap() {
            let path = one.unwrap().path();
            if path.is_dir() {
                look(&path, found);
            } else {
                found.push(path);
            }
        }
    }
    let mut found = Vec::new();
    look(Path::new(PAGE), &mut found);
    found
        .into_iter()
        .filter_map(|path| {
            let name = path.strip_prefix(PAGE).unwrap().to_str().unwrap();
            let runs = (name.ends_with(".ts") || name.ends_with(".tsx"))
                && !name.contains(".test.")
                && !["api/", "gallery/", "mock/", "test/"]
                    .iter()
                    .any(|other| name.starts_with(other));
            runs.then(|| (name.to_owned(), std::fs::read_to_string(&path).unwrap()))
        })
        .collect()
}

fn names(text: &str, operation: &str) -> bool {
    ['"', '\'', '`']
        .iter()
        .any(|quote| text.contains(&format!("{quote}{operation}{quote}")))
}

/// Whether an operation's name is put together while the page runs, so that it cannot be read here.
fn works_out_a_name(text: &str) -> bool {
    ["_${", "}_", "_\"", "_'", "_`"]
        .iter()
        .any(|part| text.contains(part))
}

/// The addresses in a file, without `/v1` and without what is asked of them. One that is put
/// together from `/v1` alone is empty.
fn addresses(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices("/v1").filter_map(|(at, _)| {
        let written = text[..at].ends_with(['"', '\'', '`', '}']);
        let address = &text[at + "/v1".len()..];
        let end = address.find(['?', '"', '\'', '`', '#', '\n']);
        written.then(|| &address[..end.unwrap_or(address.len())])
    })
}

/// What the page can do and another door cannot, and what a definition says of the page that is not
/// so. Each in a sentence.
fn gaps(page: &[Source], operations: &[Definition]) -> Vec<String> {
    let mut gaps = Vec::new();
    let mut asked = BTreeSet::new();
    for (file, text) in page {
        asked.extend(
            operations
                .iter()
                .filter(|one| names(text, one.name))
                .map(|one| one.name),
        );
        for address in addresses(text) {
            let here = operations.iter().filter(|one| one.path == address);
            let here: Vec<_> = here.map(|one| one.name).collect();
            if here.is_empty() && !HOW_THE_PAGE_FOLLOWS.contains(&address) {
                gaps.push(format!(
                    "{file} asks for /v1{address}, which is no operation"
                ));
            }
            asked.extend(here);
        }
        // Whatever is asked elsewhere would go past the names and the addresses above.
        let asks = [
            "fetch(",
            "EventSource(",
            "XMLHttpRequest",
            "sendBeacon",
            "WebSocket(",
        ];
        let may =
            ASK.contains(&file.as_str()) || (file == ASKS_THE_WINDOW && !text.contains("/v1"));
        if !may && asks.iter().any(|ask| text.contains(ask)) {
            gaps.push(format!("{file} asks the server without the store"));
        }
        if works_out_a_name(text) {
            gaps.push(format!("{file} works out a name while it runs"));
        }
        // The store knows every operation. A screen that names one uses it.
        let named = operations.iter().filter(|one| names(text, one.name));
        for one in named.filter(|one| !one.is_at(Door::App) && !file.starts_with("store/")) {
            gaps.push(format!(
                "{file} asks {}, which says it is not in the app",
                one.name
            ));
        }
    }
    for one in operations {
        let name = one.name;
        if one.is_at(Door::App) && !asked.contains(name) {
            gaps.push(format!(
                "{name} says it is in the app, and the page never asks it"
            ));
        }
        if !asked.contains(name) || FOR_THE_APP_ALONE.contains(&name) {
            continue;
        }
        for door in [Door::Mcp, Door::Cli] {
            if !one.is_at(door) {
                gaps.push(format!("{name} is in the app and not at {}", door.word()));
            }
        }
    }
    gaps
}

#[test]
fn whatever_the_app_can_do_the_other_doors_can() {
    let page = page();
    assert!(page.len() > 50, "the page is not at {PAGE}");
    assert_eq!(gaps(&page, &definitions()), Vec::<String>::new());
}

#[test]
fn an_action_that_is_added_to_the_app_alone_is_found() {
    let more = |text: &str| {
        let mut page = page();
        page.push(("screens/New.tsx".to_owned(), text.to_owned()));
        page
    };
    let found = |page: &[Source], operations: &[Definition]| gaps(page, operations).join(", ");
    let all = definitions();
    assert_eq!(
        found(&more(r#"<a href="/v1/admin/wipe?all=yes">Wipe</a>"#), &all),
        "screens/New.tsx asks for /v1/admin/wipe, which is no operation"
    );
    assert_eq!(
        found(&more("await fetch(somewhere)"), &all),
        "screens/New.tsx asks the server without the store"
    );
    let mut from_the_window = page();
    let (_, text) = from_the_window
        .iter_mut()
        .find(|(file, _)| file == ASKS_THE_WINDOW)
        .unwrap();
    text.push_str(r#"fetch("/v1/overview")"#);
    assert_eq!(
        found(&from_the_window, &all),
        "updates/shell.ts asks the server without the store"
    );
    let mut in_the_store = page();
    let text = r#"const at = "/v1"; fetch(at + "/admin/wipe");"#.to_owned();
    in_the_store.push(("store/new.ts".to_owned(), text));
    assert_eq!(
        found(&in_the_store, &all),
        "store/new.ts asks for /v1, which is no operation, \
         store/new.ts asks the server without the store"
    );
    assert_eq!(
        found(&more("fetch(`/v1/admin/${what}`)"), &all),
        "screens/New.tsx asks for /v1/admin/${what}, which is no operation, \
         screens/New.tsx asks the server without the store"
    );
    for worked_out in ["admin(`make_${what}`, {})", r#"admin("make_" + what, {})"#] {
        assert_eq!(
            found(&more(worked_out), &all),
            "screens/New.tsx works out a name while it runs"
        );
    }
    assert_eq!(
        found(&more(r#"admin("make_backup", {})"#), &all),
        "screens/New.tsx asks make_backup, which says it is not in the app"
    );
    // A new operation, with a reason to be in the app alone.
    let check = all.iter().find(|one| one.name == "check_books").unwrap();
    let mut with_wipe = all.clone();
    with_wipe.push(Definition {
        name: "wipe",
        path: "/admin/wipe",
        not_at: &[(Door::Mcp, "Too much."), (Door::Cli, "Too much.")],
        ..*check
    });
    assert_eq!(
        found(&more(r#"onClick={() => admin("wipe", {})}"#), &with_wipe),
        "wipe is in the app and not at mcp, wipe is in the app and not at cli"
    );
    assert_eq!(
        found(&page(), &with_wipe),
        "wipe says it is in the app, and the page never asks it"
    );
}

#[test]
fn a_door_that_lacks_an_operation_has_a_reason() {
    for one in definitions() {
        for (door, why) in one.not_at {
            assert!(Door::ASKED_AT.contains(door), "{}", one.name);
            assert!(why.ends_with('.'), "{} is not at {}", one.name, door.word());
        }
    }
}

#[test]
fn names_and_routes_are_there_once() {
    let all = definitions();
    let names: BTreeSet<_> = all.iter().map(|one| one.name).collect();
    assert_eq!(names.len(), all.len());
    let routes: BTreeSet<_> = all
        .iter()
        .map(|one| (one.method.word(), one.path))
        .collect();
    assert_eq!(routes.len(), all.len());
}

#[test]
fn every_operation_is_described() {
    for one in ALL.iter() {
        let definition = one.definition;
        assert!(definition.description.ends_with('.'), "{}", one.name());
        assert!(!definition.title.is_empty());
        assert_eq!(
            one.writes(),
            definition.method != Method::Get,
            "{}",
            one.name()
        );
        let schema = one.input_schema();
        assert_eq!(schema["type"], "object", "{}", one.name());
        let fields = schema["properties"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        for part in definition.path.split('/') {
            if let Some(field) = part
                .strip_prefix('{')
                .and_then(|part| part.strip_suffix('}'))
            {
                assert!(fields.contains_key(field), "{} has no {field}", one.name());
            }
        }
        assert_eq!(
            fields.contains_key("dry_run"),
            one.writes(),
            "{}",
            one.name()
        );
    }
}
