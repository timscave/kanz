//! The routes, the token and the event stream, over HTTP.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::thread;
use std::time::Duration;

use common::{Server, TOKEN};
use kanz_commands::{ALL, Caller};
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
                assert!(path.starts_with("/v1/admin/"), "{path}");
                continue;
            }
            let route = format!("{} {path}", method.to_uppercase());
            found.push((one["operationId"].as_str().unwrap().to_owned(), route));
        }
    }
    found.sort();
    let mut wanted: Vec<_> = ALL
        .iter()
        .map(|one| {
            let definition = one.definition;
            let route = format!("{} /v1{}", definition.method.word(), definition.path);
            (one.name().to_owned(), route)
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
    ] {
        let (found, refusal) = server.ask(TOKEN, method, path, &body);
        assert_eq!(found, status, "{method} {path}: {refusal}");
        assert_eq!(refusal["code"], code, "{refusal}");
        assert!(refusal["message"].as_str().unwrap().ends_with('.'));
    }
}

#[test]
fn a_connected_app_has_its_own_token_and_the_limits() {
    let server = Server::with_the_sample();
    let made = server.commands.connect("Assistant", "mcp").unwrap();
    let assign = |amount: i64| {
        let body = json!({"category": "Groceries", "add": amount});
        server.ask(&made.token, "POST", "/v1/assign", &body)
    };
    assert_eq!(assign(10).0, 200);
    let (status, refusal) = assign(6000);
    assert_eq!((status, &refusal["code"]), (403, &json!("over_limit")));
    let (status, _) = server.ask(&made.token, "GET", "/v1/admin", &Value::Null);
    assert_eq!(status, 403);

    let path = format!("/v1/admin/connections/{}", made.id);
    let revoked = server.send("DELETE", &path, &Value::Null);
    assert_eq!(revoked["did"], "Revoked Assistant");
    assert_eq!(assign(10).0, 401);
    let latest = &server.get("/v1/changes?limit=1")["changes"][0];
    assert_eq!(latest["did"], "Assigned 10.00 to Groceries");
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
             content-length: {}\r\n\r\n",
            body.len()
        );
        connection.write_all(head.as_bytes()).unwrap();
        // The body comes after the server has seen that the token is no good.
        thread::sleep(Duration::from_millis(50));
        connection.write_all(body.as_bytes()).unwrap();
        let mut line = || {
            let mut line = String::new();
            let read = answers.read_line(&mut line).unwrap();
            assert!(read > 0, "the server closed the connection");
            line.trim_end().to_owned()
        };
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
                    let body = json!({"amount": 10 + writer, "payee": format!("Shop {writer}"),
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
fn a_copy_is_made_checked_and_counted() {
    let server = Server::with_the_sample();
    let copies = server.send("POST", "/v1/admin/backups", &json!({}));
    assert_eq!(copies["copies"][0]["name"], "kanz-2026-12-15.db");
    let copy = std::path::Path::new(copies["folder"].as_str().unwrap()).join("kanz-2026-12-15.db");
    let store = kanz_store::Store::open(&copy).unwrap();
    assert_eq!(store.check().unwrap().problems, Vec::<String>::new());
    assert_eq!(*store.budget(), *server.commands.budget());
    let status = server.get("/v1/admin/status");
    let said = status["checked"]["text"].as_str().unwrap();
    assert!(said.starts_with("Checked today at "), "{said}");
    assert!(said.ends_with(", everything adds up"), "{said}");
}
