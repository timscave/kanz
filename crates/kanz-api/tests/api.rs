//! The routes, the token and the event stream, over HTTP.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::thread;

use common::{Server, TOKEN, device};
use kanz_commands::admin::ADMIN;
use kanz_commands::sync::SYNC;
use kanz_commands::{ALL, Caller, Who};
use kanz_core::{Budget, Change, Snapshot};
use kanz_ops::Method;
use serde_json::{Value, json};

const OPENAPI: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/openapi.json");

#[test]
fn the_document_has_every_operation() {
    let document = kanz_api::document();
    let mut found = Vec::new();
    for (path, methods) in document["paths"].as_object().unwrap() {
        for (method, one) in methods.as_object().unwrap() {
            if one["x-owner"] == true {
                let is_of_the_owner = |at: &&str| path.starts_with(*at);
                assert!(
                    ["/v1/admin/", "/v1/sync/"].iter().any(is_of_the_owner),
                    "{path}"
                );
                continue;
            }
            let route = format!("{} {path}", method.to_uppercase());
            found.push((one["operationId"].as_str().unwrap().to_owned(), route));
        }
    }
    found.sort();
    let mut wanted: Vec<_> = ALL
        .iter()
        .map(|one| one.definition)
        .chain((SYNC.iter().filter(|one| one.is_for(Who::Script(0)))).map(|one| one.definition))
        .map(|definition| {
            let route = format!("{} /v1{}", definition.method.word(), definition.path);
            (definition.name.to_owned(), route)
        })
        .collect();
    wanted.sort();
    assert_eq!(found, wanted);

    let written = serde_json::to_string_pretty(&document).unwrap() + "\n";
    if std::env::var_os("KANZ_WRITE").is_some() {
        std::fs::write(OPENAPI, &written).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(OPENAPI).unwrap(),
        written,
        "run KANZ_WRITE=1 cargo test -p kanz-api --test api"
    );
}

#[test]
fn every_type_of_the_document_is_there() {
    fn look(value: &Value, document: &Value) {
        match value {
            Value::Object(fields) => {
                if let Some(at) = fields.get("$ref").and_then(Value::as_str) {
                    let at = at.strip_prefix('#').unwrap();
                    assert!(document.pointer(at).is_some(), "there is no {at}");
                }
                fields.values().for_each(|one| look(one, document));
            }
            Value::Array(all) => all.iter().for_each(|one| look(one, document)),
            _ => {}
        }
    }
    let document = kanz_api::document();
    look(&document, &document);
}

#[test]
fn every_route_opens_to_the_tokens_it_is_for() {
    /// What is about the file and the connected apps, and an assistant may do.
    const FOR_AN_ASSISTANT: [&str; 8] = [
        "get_status",
        "add_connection",
        "revoke_connection",
        "check_books",
        "make_backup",
        "export_budget",
        "open_backups",
        "get_admin_log",
    ];
    let server = Server::with_the_sample();
    let connect = |kind| server.commands.connect(kind, kind).unwrap();
    let (script, assistant) = (connect("token"), connect("mcp"));
    // A kind that a later version may write in the file.
    let unknown = connect("another");
    let revoked = ["token", "mcp"].map(|kind| {
        let made = connect(kind);
        let path = format!("/v1/admin/connections/{}", made.id);
        server.send("DELETE", &path, &Value::Null);
        made.token
    });

    // Each route, and whether it opens to an assistant and to a script.
    let at = |path: &str| format!("/v1{}", path.replace(['{', '}'], ""));
    let mut routes: Vec<(&str, String, bool, bool)> = Vec::new();
    for one in ALL.iter() {
        let definition = one.definition;
        routes.push((definition.method.word(), at(definition.path), true, true));
    }
    for one in ADMIN.iter() {
        let definition = one.definition;
        let open = FOR_AN_ASSISTANT.contains(&one.name());
        routes.push((definition.method.word(), at(definition.path), open, false));
    }
    for path in [
        "/v1/snapshot",
        "/v1/events?after=x",
        "/v1/openapi.json",
        "/v1/x",
    ] {
        routes.push(("GET", path.to_owned(), true, true));
    }
    // The whole budget in an answer, and addresses that nothing answers at.
    for (method, path) in [
        ("GET", "/v1/admin/export"),
        ("GET", "/v1/admin/export?format=csv"),
        ("HEAD", "/v1/admin/export"),
        ("HEAD", "/v1/admin/status"),
        ("GET", "/v1/admin"),
        ("GET", "/v1/admin/x"),
        ("GET", "/v1/admin/status/"),
        ("GET", "/v1/administration"),
        ("POST", "/v1/admin/status"),
        ("DELETE", "/v1/admin/check"),
    ] {
        routes.push((method, path.to_owned(), false, false));
    }

    for (method, path, to_assistant, to_script) in &routes {
        // What gets in is refused for its body, so that nothing is done.
        let body = if matches!(*method, "GET" | "HEAD") {
            Value::Null
        } else {
            json!([1])
        };
        for door in [None, Some("cli"), Some("mcp"), Some("app")] {
            let status = |token| server.ask_as(door, token, method, path, &body).0;
            for token in ["", "another", &revoked[0], &revoked[1]] {
                assert_eq!(status(token), 401, "{method} {path} {door:?}");
            }
            for (who, token, open) in [
                ("the owner", TOKEN, true),
                ("an assistant", &assistant.token, *to_assistant),
                ("a script", &script.token, *to_script),
                ("an unknown kind", &unknown.token, *to_script),
            ] {
                let found = status(token);
                assert_eq!(
                    !matches!(found, 401 | 403),
                    open,
                    "{who} at {method} {path} {door:?}: {found}"
                );
            }
        }
    }
    let standing = server.get("/v1/admin/status")["connections"].clone();
    let standing = standing.as_array().unwrap().iter();
    assert_eq!(standing.filter(|one| one["revoked"].is_null()).count(), 3);
}

#[test]
fn every_route_asks_for_the_token() {
    let server = Server::with_the_sample();
    let of_operations = ALL.iter().map(|one| {
        let path = one.definition.path.replace(['{', '}'], "");
        (one.definition.method, format!("/v1{path}"))
    });
    let others = [
        "/v1/snapshot",
        "/v1/events",
        "/v1/openapi.json",
        "/v1/admin/x",
        "/v1/x",
    ];
    let others = others.map(|path| (Method::Get, path.to_owned()));
    for (method, path) in of_operations.chain(others) {
        for token in ["", "another"] {
            let (status, refusal) = server.ask(token, method.word(), &path, &Value::Null);
            assert_eq!(status, 401, "{} {path}", method.word());
            assert_eq!(refusal["code"], "unauthorized");
        }
    }
    let (status, health) = server.ask("", "GET", "/health", &Value::Null);
    assert_eq!((status, &health["app"]), (200, &json!("kanz")));
    assert!(health.get("token").is_none());
}

#[test]
fn an_operation_takes_its_input_from_the_path_the_query_and_the_body() {
    let server = Server::with_the_sample();
    let month = server.get("/v1/months/2026-12");
    let as_called = server
        .commands
        .call("get_month", json!({"month": "2026-12"}), Caller::OWNER)
        .unwrap();
    assert_eq!(month, as_called);

    let found = server.get("/v1/transactions?account=Cash&limit=3&text=march%C3%A9");
    assert_eq!(found["transactions"].as_array().unwrap().len(), 3);

    let groceries = server.get("/v1/categories/Groceries")["category"]["id"].clone();
    let assigned = server.send(
        "POST",
        "/v1/assign",
        &json!({"category": groceries, "add": 25, "reason": "A test"}),
    );
    assert_eq!(assigned["did"], "Assigned 25.00 to Groceries");
    let id = assigned["change"].as_i64().unwrap();
    assert_eq!(
        server.get(&format!("/v1/changes/{id}"))["change"]["did"],
        assigned["did"]
    );
    let last = &found["transactions"][0]["id"];
    let path = format!("/v1/transactions/{last}?dry_run=true");
    assert_eq!(server.send("DELETE", &path, &Value::Null)["dry_run"], true);
}

#[test]
fn a_refusal_has_a_status_and_one_shape() {
    let server = Server::with_the_sample();
    for (method, path, body, status, code) in [
        (
            "GET",
            "/v1/categories/Nothing",
            Value::Null,
            404,
            "not_found",
        ),
        ("GET", "/v1/nothing", Value::Null, 404, "not_found"),
        ("POST", "/v1/assign", json!([1]), 400, "invalid_input"),
        (
            "POST",
            "/v1/assign",
            json!({"category": "Groceries"}),
            400,
            "invalid_input",
        ),
        (
            "PATCH",
            "/v1/settings",
            json!({"colour": "red"}),
            400,
            "invalid_input",
        ),
        // The page is no device, whatever it sends (R19 in `docs/architecture/sync.md`).
        (
            "POST",
            "/v1/assign",
            json!({
                "category": "Groceries", "add": 5, "made_at": 1_797_325_918, "made_on": "2026-12-15"
            }),
            400,
            "invalid_input",
        ),
    ] {
        let (found, refusal) = server.ask(TOKEN, method, path, &body);
        assert_eq!(found, status, "{method} {path}: {refusal}");
        assert_eq!(refusal["code"], code, "{refusal}");
        assert!(refusal["message"].as_str().unwrap().ends_with('.'));
    }
}

#[test]
fn a_script_has_its_own_token_and_the_limits() {
    let server = Server::with_the_sample();
    let made = server.commands.connect("My script", "token").unwrap();
    let assign = |amount: i64| {
        let body = json!({"category": "Groceries", "add": amount});
        server.ask(&made.token, "POST", "/v1/assign", &body)
    };
    assert_eq!(assign(10).0, 200);
    let (status, refusal) = assign(6000);
    assert_eq!((status, &refusal["code"]), (403, &json!("over_limit")));

    let path = format!("/v1/admin/connections/{}", made.id);
    let revoked = server.send("DELETE", &path, &Value::Null);
    assert_eq!(revoked["did"], "Revoked My script");
    assert_eq!(assign(10).0, 401);
    let latest = &server.get("/v1/changes?limit=1")["changes"][0];
    assert_eq!(latest["did"], "Assigned 10.00 to Groceries");
}

#[test]
fn an_assistant_does_not_reach_a_kind_of_connection_it_does_not_know() {
    let server = Server::with_the_sample();
    let connect = |kind| server.commands.connect(kind, kind).unwrap();
    let (other, script, assistant) = (connect("another"), connect("token"), connect("mcp"));
    let kinds = |token| {
        let (status, answer) = server.ask(token, "GET", "/v1/admin/status", &Value::Null);
        assert_eq!(status, 200);
        let all = answer["connections"].as_array().unwrap().clone();
        let mut kinds: Vec<_> = all.iter().map(|one| one["kind"].to_string()).collect();
        kinds.sort();
        kinds.join(" ")
    };
    assert_eq!(kinds(&assistant.token), r#""mcp" "token""#);
    assert_eq!(kinds(TOKEN), r#""another" "mcp" "token""#);

    let revoke = |token, id| {
        let path = format!("/v1/admin/connections/{id}");
        server.ask(token, "DELETE", &path, &Value::Null)
    };
    let (status, refusal) = revoke(&assistant.token, other.id);
    let (none, of_none) = revoke(&assistant.token, 999);
    // It is told the same as of a number that nothing has.
    assert_eq!((status, none), (404, 404));
    let said = refusal["message"].as_str().unwrap();
    assert_eq!(
        said.replace(&other.id.to_string(), "999"),
        of_none["message"]
    );
    let (status, _) = server.ask(&other.token, "GET", "/v1/settings", &Value::Null);
    assert_eq!(status, 200, "it still stands");
    assert_eq!(revoke(&assistant.token, script.id).0, 200);
    assert_eq!(revoke(TOKEN, other.id).0, 200);
}

#[test]
fn a_device_is_named_to_nobody_but_the_command_line() {
    let server = Server::with_the_sample();
    let connect = |kind| server.commands.connect(kind, kind).unwrap();
    let (script, assistant) = (connect("token"), connect("mcp"));
    let ask = |token: &str, method: &str, path: &str, body: &Value| {
        let (status, answer) = server.ask(token, method, path, body);
        (status, answer)
    };
    let hash = kanz_commands::token_hash(&kanz_commands::new_device_token());
    let add = json!({"name": "Zanzibar", "token_hash": hash});
    for token in [&assistant.token, &script.token] {
        let devices = "/v1/admin/devices";
        assert_eq!(ask(token, "GET", devices, &Value::Null).0, 403);
        assert_eq!(ask(token, "POST", devices, &add).0, 403);
    }
    let made = server.send("POST", "/v1/admin/devices", &add);
    assert_eq!(made["did"], "Added the device Zanzibar");
    let id = made["device"].as_i64().unwrap();
    let revoke = format!("/v1/admin/devices/{id}");
    for token in [&assistant.token, &script.token] {
        assert_eq!(ask(token, "DELETE", &revoke, &Value::Null).0, 403);
    }
    let devices = server.get("/v1/admin/devices");
    assert_eq!(devices["devices"][0]["name"], "Zanzibar");
    assert!(devices["devices"][0]["revoked"].is_null(), "{devices}");
    assert!(!devices.to_string().contains(&hash), "{devices}");

    // It is no connected app, for the page of the owner either: that one has a button to revoke it.
    let as_an_app = format!("/v1/admin/connections/{id}");
    for token in [TOKEN, &assistant.token] {
        let (_, status) = ask(token, "GET", "/v1/admin/status", &Value::Null);
        assert_eq!(status["connections"].as_array().unwrap().len(), 2);
        assert!(!status.to_string().contains("Zanzibar"), "{status}");
        assert_eq!(ask(token, "DELETE", &as_an_app, &Value::Null).0, 404);
    }
    // The check of the day falls anywhere among the lines of the log, so there is one everywhere.
    let check = || server.send("POST", "/v1/admin/check", &json!({}));
    check();
    server.commands.log_network("refused a request").unwrap();
    check();
    server.send("DELETE", &revoke, &Value::Null);
    check();
    assert_eq!(ask(TOKEN, "DELETE", &revoke, &Value::Null).0, 409);
    assert_eq!(
        ask(TOKEN, "DELETE", "/v1/admin/devices/999", &Value::Null).0,
        404
    );

    // The log says it to the owner, and an assistant has no line about the network.
    let logged = |token| {
        let (_, log) = ask(token, "GET", "/v1/admin/log", &Value::Null);
        let entries = log["entries"].as_array().unwrap().clone();
        let said = entries
            .iter()
            .map(|one| one["did"].as_str().unwrap().to_owned());
        said.collect::<Vec<_>>()
    };
    let but_the_checks = |mut lines: Vec<String>| {
        lines.retain(|line| !line.starts_with("Checked the books"));
        lines
    };
    let of_the_network = [
        "Network: revoked the device Zanzibar",
        "Network: refused a request",
        "Network: added the device Zanzibar",
    ];
    let [owners, assistants] = [TOKEN, &assistant.token].map(|token| but_the_checks(logged(token)));
    assert_eq!(owners[..3], of_the_network);
    assert_eq!(assistants, owners[3..]);
    // With more lines than are shown it gets as many as anyone, and none is missing between two.
    for number in 0..600 {
        let of_the_file = format!("Line {number}");
        server.commands.log_admin(Who::Owner, &of_the_file).unwrap();
        server.commands.log_network("refused a request").unwrap();
    }
    assert_eq!(logged(TOKEN).len(), 500);
    let shown = logged(&assistant.token);
    assert_eq!(shown.len(), 500);
    for (line, number) in but_the_checks(shown).iter().zip((0..600).rev()) {
        assert_eq!(*line, format!("Line {number}"));
    }
    // And no number is missing among those of the apps.
    let add = json!({"name": "Mine"});
    let (_, mine) = ask(&assistant.token, "POST", "/v1/admin/connections", &add);
    assert_eq!(mine["id"], assistant.id + 1);
    device(&server.commands, "Second");
    let (_, mine) = ask(&assistant.token, "POST", "/v1/admin/connections", &add);
    assert_eq!(mine["id"], assistant.id + 2);

    // The hash is no token, and what is no hash is refused.
    let (status, _) = ask(&hash, "GET", "/v1/overview", &Value::Null);
    assert_eq!(status, 401);
    let token = kanz_commands::new_device_token();
    let add = json!({"name": "Zanzibar", "token_hash": token});
    let (status, refusal) = ask(TOKEN, "POST", "/v1/admin/devices", &add);
    assert_eq!(status, 400);
    assert!(!refusal.to_string().contains(&token), "{refusal}");
}

#[test]
fn a_refused_write_leaves_its_connection_open() {
    let server = Server::with_the_sample();
    let address = server.url.strip_prefix("http://").unwrap();
    let mut connection = TcpStream::connect(address).unwrap();
    let mut answers = BufReader::new(connection.try_clone().unwrap());
    let mut status = |body: &str| {
        let head = format!(
            "POST /v1/undo HTTP/1.1\r\nhost: kanz\r\nauthorization: Bearer none\r\n\
             expect: 100-continue\r\ncontent-length: {}\r\n\r\n",
            body.len()
        );
        connection.write_all(head.as_bytes()).unwrap();
        let mut line = || {
            let mut line = String::new();
            let read = answers.read_line(&mut line).unwrap();
            assert!(read > 0, "the server closed the connection");
            line.trim_end().to_owned()
        };
        // The body comes after the server has seen that the token is no good. It asks for it then.
        assert_eq!(line(), "HTTP/1.1 100 Continue");
        assert_eq!(line(), "");
        connection.write_all(body.as_bytes()).unwrap();
        let status = line();
        let mut length = 0;
        loop {
            match line().split_once(": ") {
                Some(("content-length", bytes)) => length = bytes.parse().unwrap(),
                Some(_) => {}
                None => break,
            }
        }
        let mut answer = vec![0; length];
        answers.read_exact(&mut answer).unwrap();
        status
    };
    for _ in 0..3 {
        assert_eq!(status("{}"), "HTTP/1.1 401 Unauthorized");
    }
}

/// Applies what a stream says to a budget that started from the snapshot, as the page does.
fn caught_up(server: &Server, start: &Value, events: impl Iterator<Item = common::Event>) {
    let snapshot: Snapshot = serde_json::from_value(start["snapshot"].clone()).unwrap();
    let mut budget = Budget::from(snapshot);
    let last = server.commands.budget().version;
    for event in events {
        assert_eq!(event.name, "change");
        assert_eq!(
            event.id,
            Some(budget.version + 1),
            "a version came twice or not at all"
        );
        let patch: Vec<Change> = serde_json::from_value(event.data["patch"].clone()).unwrap();
        budget.apply(&patch).unwrap();
        budget.version = event.id.unwrap();
        if budget.version == last {
            break;
        }
    }
    assert_eq!(budget, *server.commands.budget());
}

#[test]
fn two_clients_end_with_the_same_numbers_after_any_mix_of_writes() {
    let server = Server::with_the_sample();
    let start = server.get("/v1/snapshot");
    let version = start["version"].as_u64().unwrap();
    let followed = server.follow(Some(version));
    thread::scope(|scope| {
        for writer in 0..4 {
            let server = &server;
            scope.spawn(move || {
                for turn in 0..8 {
                    if turn % 4 == 3 {
                        server.ask(TOKEN, "POST", "/v1/undo", &json!({}));
                        continue;
                    }
                    let body = json!({"amount": 10 + writer, "title": format!("Shop {writer}"),
                        "account": "Cash", "category": "Groceries"});
                    server.send("POST", "/v1/transactions", &body);
                }
            });
        }
    });
    caught_up(&server, &start, followed);
    // One that comes back late gets the same from the log.
    caught_up(&server, &start, server.follow(Some(version)));
}

#[test]
fn a_stale_write_names_the_change_that_came_first() {
    let server = Server::with_the_sample();
    let seen = server.get("/v1/snapshot")["version"].clone();
    server.send("PUT", "/v1/categories/Gym/pin", &json!({"pinned": true}));
    let late = json!({"action": "rename", "what": "category", "target": "Gym",
        "name": "Sport club", "based_on": seen});
    let (status, refusal) = server.ask(TOKEN, "POST", "/v1/setup", &late);
    assert_eq!(
        (status, &refusal["code"]),
        (409, &json!("stale")),
        "{refusal}"
    );
    assert_eq!(refusal["changes"][0]["did"], "Pinned Gym to Home");
}

#[test]
fn a_client_of_another_budget_starts_again() {
    let server = Server::with_the_sample();
    let events: Vec<_> = server.follow(Some(1_000_000)).collect();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].name, "restart");
}

#[test]
fn a_server_that_stops_ends_its_streams() {
    let mut server = Server::with_the_sample();
    let events = server.follow(None);
    server.stop();
    assert_eq!(events.count(), 0);
}

#[test]
fn everything_can_be_taken_out() {
    let server = Server::with_the_sample();
    let whole = server.get("/v1/admin/export?format=json");
    let budget = server.commands.budget();
    let count = |of: &str| whole[of].as_array().unwrap().len();
    assert_eq!(count("accounts"), budget.accounts().len());
    assert_eq!(count("categories"), budget.categories().len());
    assert_eq!(count("changes"), server.get("/v1/changes")["all"]);
    let kept = server.get("/v1/admin/status");
    let checked = server.commands.store().check().unwrap();
    assert_eq!(count("transactions"), checked.transactions);
    assert_eq!(kept["limits"]["amount"]["text"], "5\u{202f}000.00");

    let files = kanz_commands::export::csv(&server.commands).unwrap();
    let text = |name: &str| {
        let (_, content) = files.iter().find(|(one, _)| *one == name).unwrap();
        String::from_utf8(content.clone()).unwrap()
    };
    let transactions = text("transactions.csv");
    assert!(transactions.contains(",2026-12-15,Cash,Marché central,,Everyday,Groceries,,-120.00,"));
    assert!(text("accounts.csv").contains("Car loan,loan,no,no,-48500.00,interest,"));
    let (status, _) = server.ask(TOKEN, "GET", "/v1/admin/export?format=csv", &Value::Null);
    assert_eq!(status, 200);
}

#[test]
fn an_export_is_written_beside_the_budget_and_never_over_another() {
    let server = Server::with_the_sample();
    let write = |format: Value| server.send("POST", "/v1/admin/export", &format);
    let folder = server.commands.path().with_file_name("exports");
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    for (format, name, start) in [
        (json!({}), "kanz-2026-12-15.json", "{"),
        (json!({"format": "json"}), "kanz-2026-12-15-2.json", "{"),
        (json!({"format": "csv"}), "kanz-2026-12-15.zip", "PK"),
    ] {
        let written = write(format);
        let file = folder.join(name);
        assert_eq!(written["file"], json!(file));
        assert_eq!(
            written["did"],
            format!("Wrote everything to {}", file.display())
        );
        let content = std::fs::read(&file).unwrap();
        assert_eq!(written["bytes"], content.len());
        assert!(content.starts_with(start.as_bytes()));
        assert_eq!((mode(&folder), mode(&file)), (0o700, 0o600));
    }
    let whole: Value =
        serde_json::from_slice(&std::fs::read(folder.join("kanz-2026-12-15.json")).unwrap())
            .unwrap();
    assert_eq!(
        whole["transactions"],
        server.get("/v1/admin/export")["transactions"]
    );
    let (status, _) = server.ask(TOKEN, "POST", "/v1/admin/export", &json!({"format": "pdf"}));
    assert_eq!(status, 400);
}

#[test]
fn an_export_that_cannot_be_written_is_not_logged() {
    let server = Server::with_the_sample();
    let folder = server.commands.path().with_file_name("exports");
    std::fs::write(&folder, "A file where the folder goes").unwrap();
    let (status, refusal) = server.ask(TOKEN, "POST", "/v1/admin/export", &json!({}));
    assert_eq!(status, 500);
    let message = refusal["message"].as_str().unwrap();
    assert!(message.contains(folder.to_str().unwrap()), "{message}");
    assert!(!message.contains("budget file"), "{message}");
    let logged = || server.get("/v1/admin/log")["entries"].to_string();
    assert!(!logged().contains("Exported"), "{}", logged());
    std::fs::remove_file(&folder).unwrap();
    server.send("POST", "/v1/admin/export", &json!({}));
    assert!(logged().contains("Exported everything as JSON"));
}

#[test]
fn a_backup_is_made_checked_and_counted() {
    let server = Server::with_the_sample();
    let backups = server.send("POST", "/v1/admin/backups", &json!({}));
    assert_eq!(backups["files"][0]["name"], "kanz-2026-12-15.db");
    let backup =
        std::path::Path::new(backups["folder"].as_str().unwrap()).join("kanz-2026-12-15.db");
    let store = kanz_store::Store::open(&backup).unwrap();
    assert_eq!(store.check().unwrap().problems, Vec::<String>::new());
    assert_eq!(*store.budget(), *server.commands.budget());
    let status = server.get("/v1/admin/status");
    let said = status["checked"]["text"].as_str().unwrap();
    assert!(said.starts_with("Checked today at "), "{said}");
    assert!(said.ends_with(", everything adds up"), "{said}");
}
