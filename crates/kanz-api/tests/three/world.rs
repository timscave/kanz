//! One run: three machines, the steps, and what has to be so at the end.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axum::http::Method;
use kanz_commands::{ALL, Operation, new_device_token, token_hash};
use kanz_core::{Budget, Date, Id, Snapshot};
use kanz_store::{Logged, open_reader};
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tokio::time::sleep;

use crate::inputs::{Inputs, Seen};
use crate::ledger::{Asked, Failure, Has, Ledger, Row, Told};
use crate::machine::{Answer, Machine};
use crate::net::{NAMES, Net, address, folder};
use crate::steps::{MACHINES, Step, Waits};

/// How long anything may take once all is well again.
const LONGEST: Duration = Duration::from_secs(180);

/// What a person had in front of them.
#[derive(Clone)]
struct Look {
    version: u64,
    opened: String,
}

/// The budget of a machine as its owner sees it now.
struct Screen {
    budget: Arc<Budget>,
    today: Date,
    numbers: BTreeMap<&'static str, Vec<Id>>,
}

impl Seen for Screen {
    fn budget(&self) -> Arc<Budget> {
        Arc::clone(&self.budget)
    }

    fn numbers(&self, table: &str) -> Vec<Id> {
        self.numbers[table].clone()
    }

    fn today(&self) -> Date {
        self.today
    }
}

/// A write that was asked for and not answered yet.
struct Waiting {
    asked: usize,
    answer: JoinHandle<Option<Answer>>,
}

pub struct World {
    pub net: Arc<Net>,
    machines: Vec<Machine>,
    /// After how many steps each one that is off starts again.
    back: [Option<u8>; MACHINES],
    /// The same for the one that is killed at a step.
    back_at_the_trap: u8,
    looks: Vec<Vec<Look>>,
    ledger: Ledger,
    waiting: Vec<Waiting>,
    /// The files with which a machine joins.
    files: tempfile::TempDir,
    pub writes: u32,
}

fn writes() -> Vec<&'static Operation> {
    let all = ALL.iter();
    all.filter(|one| one.writes() && one.name() != "start_budget")
        .collect()
}

/// Where an operation is asked for, with what the path says left out of the body.
fn address_of(operation: &Operation, input: &mut Value) -> String {
    let mut path = String::from("/v1");
    for part in operation.definition.path.split('/').skip(1) {
        path.push('/');
        let Some(name) = part
            .strip_prefix('{')
            .and_then(|part| part.strip_suffix('}'))
        else {
            path.push_str(part);
            continue;
        };
        let value = input.as_object_mut().unwrap().remove(name);
        let value = match value {
            Some(Value::String(text)) => text,
            Some(value) => value.to_string(),
            None => "current".to_owned(),
        };
        for byte in value.bytes() {
            match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' => path.push(byte.into()),
                _ => path.push_str(&format!("%{byte:02X}")),
            }
        }
    }
    path
}

fn method(operation: &Operation) -> Method {
    operation.definition.method.word().parse().unwrap()
}

impl World {
    pub async fn new() -> Self {
        let net = Net::new();
        net.hears();
        let machines = (0..MACHINES).map(|who| Machine::new(&net, who)).collect();
        let mut world = Self {
            net,
            machines,
            back: [None; MACHINES],
            back_at_the_trap: 0,
            looks: vec![Vec::new(); MACHINES],
            ledger: Ledger::default(),
            waiting: Vec::new(),
            files: folder(),
            writes: 0,
        };
        for machine in &mut world.machines {
            machine.start().await;
        }
        for on in 1..MACHINES {
            world.connects(on, false).await;
        }
        world
    }

    pub async fn goes(&mut self, steps: &[Step]) -> Result<(), Failure> {
        for step in steps {
            self.net.note(format!("-- {step}"));
            self.does(step).await?;
            sleep(Duration::from_millis(1)).await;
            self.goes_on().await;
        }
        self.ends().await
    }

    /// Everything that is due between two steps.
    async fn goes_on(&mut self) {
        for (who, folder) in self.net.killed() {
            self.machines[who].is_killed(folder);
            self.back[who] = Some(self.back_at_the_trap);
        }
        for who in 0..MACHINES {
            match self.back[who] {
                Some(0) => {
                    self.back[who] = None;
                    self.machines[who].start().await;
                }
                Some(more) => self.back[who] = Some(more - 1),
                None => {}
            }
        }
        for machine in &self.machines {
            machine.looks_at_the_clock();
        }
        self.hears_the_answers().await;
    }

    /// Notes what was answered by now.
    async fn hears_the_answers(&mut self) {
        let (over, waiting) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|one| one.answer.is_finished());
        self.waiting = waiting;
        for one in over {
            let answer: Option<Answer> = one.answer.await.unwrap_or(None);
            self.hears(one.asked, answer.as_ref());
        }
    }

    fn hears(&mut self, which: usize, answer: Option<&Answer>) {
        let told = Told::by(answer);
        let asked = &mut self.ledger.asked[which];
        let did = answer.map(|one| one.body["did"].clone());
        self.net.note(format!("{}: {told:?} {did:?}", asked.key));
        asked.told.push(told);
    }

    async fn does(&mut self, step: &Step) -> Result<(), Failure> {
        match *step {
            Step::Write {
                on,
                what,
                ref rolls,
                waits,
                based_on,
            } => self.writes(on, what, rolls, waits, based_on).await?,
            Step::Again { before, waits } => {
                let last = self.ledger.asked.len().checked_sub(1 + usize::from(before));
                if let Some(which) = last {
                    self.sends(which, waits).await?;
                }
            }
            Step::Fault { on, kind, fate } => self.net.fault(on, kind, fate),
            Step::Way { on, way } => self.net.way(on, way),
            Step::Cut { on } => self.net.cut(on),
            Step::Wait(more) => sleep(Duration::from_millis(more)).await,
            Step::Days { days, slept } => {
                for machine in &mut self.machines {
                    machine.days_go_by(days, slept);
                }
                // Kanz looks at the day now and then.
                sleep(Duration::from_secs(25)).await;
            }
            Step::Stop { who, back } => {
                if self.machines[who].runs() {
                    self.machines[who].stop().await;
                    self.back[who] = Some(back);
                }
            }
            Step::Kill { who, back } => {
                self.back_at_the_trap = back;
                self.machines[who].kill();
            }
            Step::KillAt { who, step, back } => {
                self.back_at_the_trap = back;
                self.net.sets_a_trap(who, step);
            }
            Step::SyncNow { on } => {
                self.machines[on]
                    .ask(Method::POST, "/v1/sync/now", Value::Null)
                    .await;
            }
            Step::LoseBudget { on } => self.loses_its_budget(on).await,
            Step::Disconnect { on, even_if_queued } => {
                let input = json!({"even_if_queued": even_if_queued});
                let answer = self.machines[on].ask(Method::DELETE, "/v1/sync/main", input);
                let answer = answer.await;
                let told = answer.map(|one| (one.status, one.body["code"].clone()));
                self.net.note(format!("{} leaves: {told:?}", NAMES[on]));
            }
            Step::Connect { on, replace } => self.connects(on, replace).await,
        }
        Ok(())
    }

    /// What is on the screen of a machine.
    async fn looks(&mut self, on: usize) -> Option<Screen> {
        let machine = &self.machines[on];
        let answer = machine.get("/v1/snapshot").await?;
        if answer.status != 200 {
            return None;
        }
        let snapshot: Snapshot = serde_json::from_value(answer.body["snapshot"].clone()).unwrap();
        snapshot.settings.as_ref()?;
        let sql = open_reader(&machine.path()).unwrap();
        let numbers = |table: &str| {
            let sql = sql.prepare(&format!("SELECT id FROM {table} ORDER BY id DESC"));
            let mut sql = sql.unwrap();
            let all = sql.query_map([], |row| row.get(0)).unwrap();
            all.collect::<Result<Vec<Id>, _>>().unwrap()
        };
        self.looks[on].push(Look {
            version: snapshot.version,
            opened: answer.opened,
        });
        Some(Screen {
            budget: Arc::new(Budget::from(snapshot)),
            today: answer.body["today"].as_str().unwrap().parse().unwrap(),
            numbers: ["transactions", "changes"]
                .map(|table| (table, numbers(table)))
                .into(),
        })
    }

    async fn writes(
        &mut self,
        on: usize,
        what: u8,
        rolls: &[u8],
        waits: Waits,
        based_on: Option<u8>,
    ) -> Result<(), Failure> {
        let Some(screen) = self.looks(on).await else {
            self.net.note("nothing to write on");
            return Ok(());
        };
        let all = writes();
        let operation = all[usize::from(what) % all.len()];
        let mut input = Inputs::new(&screen, rolls).of(operation.name());
        let path = address_of(operation, &mut input);
        let key = format!("w{}", self.ledger.asked.len());
        input["idempotency_key"] = json!(key);
        input["reason"] = json!(key);
        let looks = &self.looks[on];
        let look = based_on.map(|before| {
            let last = looks.len() - 1;
            looks[last.saturating_sub(before.into())].clone()
        });
        if let Some(look) = &look {
            input["based_on"] = json!(look.version);
        }
        self.net
            .note(format!("{key}: {} {path} {input}", operation.name()));
        self.ledger.asked.push(Asked {
            key,
            who: on,
            name: operation.name(),
            method: method(operation),
            path,
            body: input,
            opened: look.map(|look| look.opened),
            told: Vec::new(),
        });
        self.sends(self.ledger.asked.len() - 1, waits).await
    }

    async fn sends(&mut self, which: usize, waits: Waits) -> Result<(), Failure> {
        let asked = &self.ledger.asked[which];
        let machine = &self.machines[asked.who];
        if !machine.runs() {
            return Ok(());
        }
        self.writes += 1;
        let (path, opened) = (asked.path.clone(), asked.opened.clone());
        let answer = machine.asks(asked.method.clone(), path, opened, asked.body.clone());
        let mut answer = tokio::spawn(answer);
        let long = match waits {
            Waits::Beside => {
                let asked = which;
                self.waiting.push(Waiting { asked, answer });
                return Ok(());
            }
            Waits::ToTheEnd => LONGEST,
            Waits::Until(long) => Duration::from_millis(long),
        };
        match tokio::time::timeout(long, &mut answer).await {
            Ok(answer) => self.hears(which, answer.unwrap_or(None).as_ref()),
            Err(_) if waits == Waits::ToTheEnd => return Err(self.nobody_answers(which)),
            Err(_) => {
                answer.abort();
                self.hears(which, None);
            }
        }
        Ok(())
    }

    fn nobody_answers(&self, which: usize) -> Failure {
        let what = format!("nobody answered {}", self.ledger.asked[which].key);
        Failure::of("nobody waits for ever", what)
    }

    async fn connects(&mut self, on: usize, replace: bool) {
        let token = new_device_token();
        let added = json!({"name": NAMES[on], "token_hash": token_hash(&token)});
        let answer = self.machines[0].ask(Method::POST, "/v1/admin/devices", added);
        if answer.await.is_none_or(|answer| answer.status != 200) {
            return;
        }
        let file = self.files.path().join(format!("{}.kanz", NAMES[on]));
        let written = json!({
            "kanz": "device", "name": NAMES[on], "address": address(0), "token": token,
        });
        std::fs::write(&file, written.to_string()).unwrap();
        let before = keys(&self.machines[on].log());
        let input = json!({"file": file, "replace": replace});
        let answer = self.machines[on].ask(Method::PUT, "/v1/sync/main", input);
        let answer = answer.await;
        let told = answer.map(|one| (one.status, one.body["code"].clone()));
        self.net.note(format!("{} joins: {told:?}", NAMES[on]));
        let after = keys(&self.machines[on].log());
        let left = before.into_iter().filter(|key| !after.contains(key));
        self.ledger.left.extend(left);
    }

    async fn loses_its_budget(&mut self, on: usize) {
        let was_on = self.machines[on].runs();
        self.machines[on].stop().await;
        let path = self.machines[on].path();
        let machine = open_reader(&path.with_file_name("queue.db"));
        let is_copy = machine.is_ok_and(|sql| {
            sql.query_row("SELECT main_address IS NOT NULL FROM machine", [], |row| {
                row.get(0)
            })
            .unwrap_or(false)
        });
        if is_copy {
            self.net.note(format!("{} loses kanz.db", NAMES[on]));
            kanz_store::remove_whole(&path).unwrap();
        }
        if was_on {
            self.back[on] = Some(0);
        }
    }
}

fn keys(log: &[Logged]) -> std::collections::BTreeSet<String> {
    log.iter().filter_map(|one| one.key.clone()).collect()
}

impl World {
    /// Everything is well again. After a while all have the same.
    async fn ends(&mut self) -> Result<(), Failure> {
        self.net.note("-- the end");
        self.net.is_good();
        self.back = self.back.map(|back| back.map(|_| 0));
        self.goes_on().await;
        self.net.nothing_is_late().await;
        for on in 1..MACHINES {
            let sync = self.machines[on].get("/v1/sync").await;
            let is_copy = sync.is_some_and(|sync| sync.body["role"] == "copy");
            if !is_copy {
                self.connects(on, true).await;
            }
        }
        self.is_answered().await?;
        for on in 1..MACHINES {
            self.is_connected(on).await?;
        }
        let logs: Vec<_> = self.machines.iter().map(Machine::log).collect();
        for on in 0..MACHINES {
            let machine = &self.machines[on];
            let check = machine.ask(Method::POST, "/v1/admin/check", Value::Null);
            let check = check.await.unwrap();
            if check.body["fine"] != true {
                let what = format!("{}: {}", NAMES[on], check.body);
                return Err(Failure::of("check finds nothing", what));
            }
            same(on, &logs[0], &logs[on])?;
        }
        let has: Vec<_> = self.machines.iter().map(has).collect();
        self.ledger.holds(&logs[0], &has)
    }

    /// Nobody waits for ever.
    async fn is_answered(&mut self) -> Result<(), Failure> {
        for mut one in std::mem::take(&mut self.waiting) {
            match tokio::time::timeout(LONGEST, &mut one.answer).await {
                Ok(answer) => self.hears(one.asked, answer.unwrap_or(None).as_ref()),
                Err(_) => return Err(self.nobody_answers(one.asked)),
            }
        }
        Ok(())
    }

    async fn is_connected(&mut self, on: usize) -> Result<(), Failure> {
        let begun = tokio::time::Instant::now();
        let version = self.machines[0].log().last().map_or(0, |last| last.version);
        loop {
            let sync = self.machines[on].get("/v1/sync").await.unwrap().body;
            let here = self.machines[on]
                .log()
                .last()
                .map_or(0, |last| last.version);
            if sync["state"] == "connected" && sync["queued"] == 0 && here >= version {
                return Ok(());
            }
            if begun.elapsed() > LONGEST {
                let what = format!(
                    "{} is still at version {here} of {version}: {sync}",
                    NAMES[on]
                );
                return Err(Failure::of("it ends", what));
            }
            sleep(Duration::from_millis(300)).await;
        }
    }
}

/// What a machine has in `queue.db`.
fn has(machine: &Machine) -> Has {
    let sql = open_reader(&machine.path().with_file_name("queue.db")).unwrap();
    let name = sql.query_row("SELECT name FROM machine", [], |row| row.get(0));
    let mut rows = sql
        .prepare("SELECT key, state, based_on FROM queue")
        .unwrap();
    let rows = rows.query_map([], |row| {
        let based_on: i64 = row.get(2)?;
        let row_of = Row {
            state: row.get(1)?,
            based_on: u64::try_from(based_on).unwrap(),
        };
        Ok((row.get(0)?, row_of))
    });
    Has {
        name: name.unwrap(),
        queue: rows.unwrap().collect::<Result<_, _>>().unwrap(),
    }
}

/// The same budget and the same stamps.
fn same(on: usize, main: &[Logged], copy: &[Logged]) -> Result<(), Failure> {
    let written = |one: Option<&Logged>| one.map(|one| serde_json::to_string(one).unwrap());
    for at in 0..main.len().max(copy.len()) {
        let (there, here) = (written(main.get(at)), written(copy.get(at)));
        if there != here {
            let what = format!(
                "{} has {here:?} where the main server has {there:?}",
                NAMES[on]
            );
            return Err(Failure::of("all have the same", what));
        }
    }
    Ok(())
}
