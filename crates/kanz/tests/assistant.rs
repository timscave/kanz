//! `kanz mcp`, spoken to as an assistant does.

mod common;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use common::{Kanz, ask_to_stop, ended, wait};
use kanz_commands::ALL;
use serde_json::{Value, json};

struct Session {
    child: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
    asked: u64,
}

impl Session {
    fn start(kanz: &Kanz) -> Self {
        Self::start_as(kanz.command(&["mcp"]))
    }

    fn start_as(mut command: Command) -> Self {
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let mut session = Self {
            to: child.stdin.take(),
            from: BufReader::new(child.stdout.take().unwrap()),
            child,
            asked: 0,
        };
        let hello = session.ask(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"},
            }),
        );
        assert_eq!(hello["serverInfo"]["name"], "kanz");
        assert!(hello["instructions"].as_str().unwrap().contains("undo"));
        session.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        session
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.to.as_ref().unwrap(), "{message}").unwrap();
    }

    fn answer(&mut self, method: &str, params: Value) -> Value {
        self.asked += 1;
        let id = self.asked;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            assert_ne!(self.from.read_line(&mut line).unwrap(), 0, "it left");
            let message: Value = serde_json::from_str(&line).unwrap();
            if message["id"] == id {
                return message;
            }
        }
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        let mut answer = self.answer(method, params);
        assert!(answer["error"].is_null(), "{answer}");
        answer["result"].take()
    }

    /// The answer of a tool, or the refusal it gave.
    fn call(&mut self, tool: &str, input: Value) -> Result<Value, Value> {
        let mut result = self.ask("tools/call", json!({"name": tool, "arguments": input}));
        if result["isError"] == true {
            let text = result["content"][0]["text"].as_str().unwrap();
            return Err(serde_json::from_str(text).unwrap());
        }
        Ok(result["structuredContent"].take())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        drop(self.to.take());
        let _ = self.child.wait();
    }
}

#[test]
fn the_tools_are_the_registry() {
    let kanz = Kanz::with_the_sample();
    let mut session = Session::start(&kanz);
    let tools = session.ask("tools/list", json!({}));
    let tools: BTreeMap<_, _> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| (tool["name"].as_str().unwrap().to_owned(), tool.clone()))
        .collect();
    assert_eq!(tools.len(), ALL.len());
    for operation in ALL.iter() {
        let name = operation.name();
        let tool = &tools[name];
        let mut input = operation.input_schema();
        // For a client that holds the budget. An assistant does not.
        if let Some(fields) = input["properties"].as_object_mut() {
            fields.remove("patch");
        }
        assert_eq!(tool["inputSchema"], input, "{name}");
        assert_eq!(tool["outputSchema"], operation.output_schema(), "{name}");
        assert_eq!(tool["outputSchema"]["type"], "object", "{name}");
        assert_eq!(tool["annotations"]["readOnlyHint"], !operation.writes());
    }
}

#[test]
fn a_month_of_budgeting_reads_in_history_like_any_other() {
    let kanz = Kanz::with_the_sample();
    let _serving = kanz.serve();
    let mut session = Session::start(&kanz);
    let start = kanz.ask(&["get-overview"])["ready_to_assign"].clone();
    let steps = [
        (
            "transfer",
            json!({"from": "Savings", "to": "Current", "amount": 100}),
        ),
        ("assign", json!({"category": "Groceries", "add": 200})),
        (
            "move_money",
            json!({"from": "Groceries", "to": "Eating out", "amount": "120.00"}),
        ),
        (
            "cover_overspending",
            json!({"category": "Software subscriptions"}),
        ),
        (
            "add_transaction",
            json!({
                "amount": 45, "title": "Marché central", "category": "Groceries", "account": "Cash",
            }),
        ),
    ];
    let mut said = Vec::new();
    for (tool, input) in steps {
        let mut tried = input.clone();
        tried["dry_run"] = json!(true);
        let tried = session.call(tool, tried).unwrap();
        let made = session.call(tool, input).unwrap();
        assert_eq!(made["did"], tried["did"]);
        assert_eq!(made["effect"], tried["effect"]);
        said.push(made["did"].clone());
    }
    said.reverse();
    let listed = kanz.ask(&["log", "--limit", "5"]);
    let changes = listed["changes"].as_array().unwrap();
    let did: Vec<_> = changes.iter().map(|change| change["did"].clone()).collect();
    assert_eq!(did, said);
    assert!(
        !listed.to_string().contains("mcp"),
        "nothing says who made them"
    );
    for _ in 0..5 {
        session.call("undo", json!({})).unwrap();
    }
    assert_eq!(kanz.ask(&["get-overview"])["ready_to_assign"], start);
}

#[test]
fn an_assistant_has_limits_and_can_be_cut_off() {
    let kanz = Kanz::with_the_sample();
    let _serving = kanz.serve();
    let mut session = Session::start(&kanz);
    let refused = session
        .call("assign", json!({"category": "Groceries", "add": 5001}))
        .unwrap_err();
    assert_eq!(refused["code"], "over_limit");
    assert_eq!(refused["next"], "Make the change in the app.");
    let made = session.call("assign", json!({"category": "Groceries", "add": 5}));
    let made = made.unwrap()["did"].clone();

    let connections = kanz.ask(&["connections", "list"]);
    assert_eq!(connections[0]["kind"], "mcp");
    let number = connections[0]["id"].to_string();
    kanz.ask(&["connections", "revoke", &number]);
    let refused = session.call("get_overview", json!({})).unwrap_err();
    assert_eq!(refused["code"], "unauthorized");
    // Starting again does not let it back in, and what it did stays.
    drop(session);
    let mut session = Session::start(&kanz);
    assert!(session.call("get_overview", json!({})).is_err());
    let listed = kanz.ask(&["log", "--limit", "1"]);
    assert_eq!(listed["changes"][0]["did"], made);
    kanz.ask(&["connections", "assistant"]);
    assert!(session.call("get_overview", json!({})).is_ok());
}

#[test]
fn resources_and_prompts_are_there() {
    let kanz = Kanz::with_the_sample();
    let _serving = kanz.serve();
    let mut session = Session::start(&kanz);
    let listed = session.ask("resources/list", json!({}));
    let templates = session.ask("resources/templates/list", json!({}));
    let template = &templates["resourceTemplates"][0]["uriTemplate"];
    assert_eq!(template, "budget://month/{month}");
    let mut addresses = vec!["budget://month/2026-11".to_owned()];
    for resource in listed["resources"].as_array().unwrap() {
        addresses.push(resource["uri"].as_str().unwrap().to_owned());
    }
    for uri in addresses {
        let read = session.ask("resources/read", json!({"uri": uri}));
        let text = read["contents"][0]["text"].as_str().unwrap();
        assert!(serde_json::from_str::<Value>(text).unwrap().is_object());
    }
    let unknown = session.answer("resources/read", json!({"uri": "budget://x"}));
    assert_eq!(unknown["error"]["data"]["code"], "not_found");

    let prompts = session.ask("prompts/list", json!({}));
    assert_eq!(prompts["prompts"].as_array().unwrap().len(), 4);
    let asked = json!({"name": "can-i-afford", "arguments": {"amount": "900", "what": "a chair"}});
    let prompt = session.ask("prompts/get", asked);
    let text = prompt["messages"][0]["content"]["text"].as_str().unwrap();
    assert!(text.starts_with("Can I afford a chair for 900?"), "{text}");
    let without = session.answer("prompts/get", json!({"name": "can-i-afford"}));
    assert_eq!(without["error"]["message"], "Say the amount.");
}

#[test]
fn a_server_is_started_when_there_is_none_and_text_from_outside_is_marked() {
    let kanz = Kanz::with_the_sample();
    let mut session = Session::start(&kanz);
    let found = session.call("find_transactions", json!({"text": "Station service"}));
    assert_eq!(found.unwrap()["text_from_outside"], json!(["title"]));
    let settings = session.call("get_settings", json!({})).unwrap();
    assert!(settings.get("text_from_outside").is_none());

    // It answers the command line too, starts again once it is gone, and outlives the assistant.
    let stop = |pid: &Value| {
        ask_to_stop(&pid.to_string());
        wait(|| !kanz.file("server.json").exists());
    };
    let first = kanz.address()["pid"].clone();
    assert_eq!(kanz.ask(&["status"])["server"]["process"], first);
    stop(&first);
    session.call("get_overview", json!({})).unwrap();
    let second = kanz.address()["pid"].clone();
    assert_ne!(second, first);
    drop(session);
    kanz.ask(&["get-overview"]);
    assert_eq!(kanz.address()["pid"], second);
    stop(&second);
}

#[test]
fn an_older_server_is_replaced_under_the_assistant_and_a_newer_one_is_not() {
    let kanz = Kanz::with_the_sample();
    let mut old = kanz.serve();
    let mut session = Session::start(&kanz);
    session.call("get_overview", json!({})).unwrap();
    let pretend = |version: &str| {
        let mut address = kanz.address();
        address["version"] = json!(version);
        std::fs::write(kanz.file("server.json"), address.to_string()).unwrap();
    };
    pretend("0.0.9");
    session.call("get_overview", json!({})).unwrap();
    assert!(ended(&mut old.0).success());
    let new = kanz.address();
    assert_eq!(new["version"], env!("CARGO_PKG_VERSION"));

    pretend("99.0.0");
    let refused = session.call("get_overview", json!({})).unwrap_err();
    assert!(refused["next"].as_str().unwrap().contains("start again"));
    assert_eq!(kanz.run(&["serve"]).code, 3, "it still runs");
    ask_to_stop(&new["pid"].to_string());
    wait(|| !kanz.file("server.json").exists());
}

/// A `kanz` that is installed beside the budget, and what an update does to it.
struct Installed(PathBuf);

impl Installed {
    fn new(kanz: &Kanz) -> Self {
        let installed = Self(kanz.file("installed kanz"));
        installed.update(Path::new(env!("CARGO_BIN_EXE_kanz")));
        installed
    }

    /// Puts a file in its place, as a package does. Another process writes it: one that this process
    /// had open for writing could not be run while a test beside this one starts a program.
    fn update(&self, from: &Path) {
        let new = self.0.with_extension("new");
        let mut install = Command::new("install");
        let done = install.args(["-m", "755"]).arg(from).arg(&new).status();
        assert!(done.unwrap().success());
        std::fs::rename(new, &self.0).unwrap();
    }

    /// Puts a stand-in there that answers `--version` with this, and notes all it is asked.
    fn update_to_one_that_says(&self, said: &str) {
        let text = format!("#!/bin/sh\necho \"$1\" >> \"$0.asked\"\necho '{said}'\n");
        let script = self.0.with_extension("script");
        std::fs::write(&script, text).unwrap();
        self.update(&script);
    }

    fn session(&self, kanz: &Kanz) -> Session {
        let usual = kanz.command(&["mcp"]);
        let mut command = Command::new(&self.0);
        command.arg("mcp");
        for (name, value) in usual.get_envs() {
            command.env(name, value.unwrap());
        }
        Session::start_as(command)
    }
}

fn overview(session: &mut Session) -> Result<Value, Value> {
    session.call("get_overview", json!({}))
}

fn stop_the_server(kanz: &Kanz) {
    ask_to_stop(&kanz.address()["pid"].to_string());
    wait(|| !kanz.file("server.json").exists());
}

#[test]
fn an_assistant_goes_on_after_the_same_version_was_installed_again() {
    let kanz = Kanz::with_the_sample();
    let installed = Installed::new(&kanz);
    let mut session = installed.session(&kanz);
    overview(&mut session).unwrap();
    stop_the_server(&kanz);

    installed.update(Path::new(env!("CARGO_BIN_EXE_kanz")));
    overview(&mut session).unwrap();
    let program = format!("/proc/{}/exe", kanz.address()["pid"]);
    assert_eq!(std::fs::read_link(program).unwrap(), installed.0);
    stop_the_server(&kanz);
}

#[test]
fn an_assistant_says_to_start_it_again_after_an_update_and_starts_nothing() {
    let kanz = Kanz::with_the_sample();
    let installed = Installed::new(&kanz);
    let mut session = installed.session(&kanz);
    for version in ["99.0.0", "0.0.9"] {
        installed.update_to_one_that_says(&format!("kanz {version}"));
        let refused = overview(&mut session).unwrap_err();
        assert_eq!(refused["code"], "refused");
        let message = refused["message"].as_str().unwrap();
        assert!(message.contains(&format!("Kanz {version} was installed")));
        let next = "Start again what was open during the update, such as the assistant.";
        assert_eq!(refused["next"], next);
    }
    installed.update_to_one_that_says("something else");
    let refused = overview(&mut session).unwrap_err();
    let next = refused["next"].as_str().unwrap();
    assert!(next.starts_with("Install Kanz again."), "{refused}");

    let asked = std::fs::read_to_string(installed.0.with_extension("asked"));
    let asked = asked.unwrap_or_else(|_| panic!("the stand-in was not asked"));
    assert_eq!(asked, "--version\n".repeat(3), "no server was started");
    assert!(!kanz.file("server.json").exists());
    // Nothing has the budget, and the assistant uses a server that it can use.
    let _serving = kanz.serve();
    overview(&mut session).unwrap();
}

#[test]
fn an_assistant_says_what_to_do_once_kanz_was_removed() {
    let kanz = Kanz::with_the_sample();
    let installed = Installed::new(&kanz);
    let mut session = installed.session(&kanz);
    std::fs::remove_file(&installed.0).unwrap();
    let refused = overview(&mut session).unwrap_err();
    assert_eq!(refused["code"], "refused");
    let message = refused["message"].as_str().unwrap();
    let path = installed.0.display().to_string();
    assert!(message.contains(&path) && !message.contains("(deleted)"));
    let next = refused["next"].as_str().unwrap();
    assert!(next.starts_with("Install Kanz again."), "{refused}");
    assert!(!kanz.file("server.json").exists());

    installed.update(Path::new(env!("CARGO_BIN_EXE_kanz")));
    overview(&mut session).unwrap();
    stop_the_server(&kanz);
}
