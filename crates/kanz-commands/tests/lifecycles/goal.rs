//! A goal: funded month by month, reached, spent, put away.

use kanz_core::{Id, Month};
use proptest::prelude::*;
use serde_json::{Value, json};

use crate::diagram::{Diagram, OUTSIDE};
use crate::world::{World, milli};

#[derive(Clone, Debug)]
enum Step {
    /// Adds the goal or changes it: the amount, and the months to go.
    Set(Option<i64>, Option<i32>),
    Fund,
    /// Assigns an amount of one's own.
    Give(i64),
    Pause,
    Resume,
    Buy,
    UndoBuying,
    Archive,
    BringBack,
    Remove,
    NewMonth,
}

fn step() -> impl Strategy<Value = Step> {
    let amount = prop::option::weighted(0.7, prop::sample::select(vec![300_i64, 500, 1000]));
    let months = prop::option::weighted(0.7, 0..5_i32);
    prop_oneof![
        4 => (amount, months).prop_map(|(amount, months)| Step::Set(amount, months)),
        4 => Just(Step::Fund),
        3 => prop::sample::select(vec![40_i64, 400, 1000]).prop_map(Step::Give),
        1 => Just(Step::Pause),
        2 => Just(Step::Resume),
        4 => Just(Step::Buy),
        2 => Just(Step::UndoBuying),
        3 => Just(Step::Archive),
        2 => Just(Step::BringBack),
        1 => Just(Step::Remove),
        3 => Just(Step::NewMonth),
    ]
}

struct Goal<'a> {
    world: &'a World,
    diagram: &'a Diagram,
    state: &'static str,
}

impl Goal<'_> {
    fn view(&self) -> Value {
        self.world
            .done("get_category", json!({"category": "Camera"}))["category"]
            .clone()
    }

    /// What the budget says of it. That it was spent is no status of its own: it is a goal whose
    /// money went where it was meant to go.
    fn says(&self) -> &'static str {
        let view = self.view();
        if view["hidden"] == true {
            return "Archived";
        }
        match view["target"]["state"].as_str() {
            None => OUTSIDE,
            Some("on_track") => "OnTrack",
            Some("behind") => "Behind",
            Some("reached") => "Reached",
            Some(_) => "Paused",
        }
    }

    /// A step that leads to a state. From On track it may go on by itself, when the month needs
    /// more or everything is there.
    fn goes(&mut self, to: &'static str, words: &str) {
        self.diagram.take(self.state, to, words);
        self.state = to;
        let says = self.says();
        if to == "OnTrack" && says != to {
            if says == "Reached" {
                self.diagram.take(to, says, "reaches the amount");
            } else {
                assert_eq!(says, "Behind", "after {words}");
            }
            self.state = says;
        }
        if to != "Spent" {
            assert_eq!(says, self.state, "after {words}");
        }
    }

    fn assigned(&self) -> i64 {
        milli(&self.view()["assigned"])
    }

    /// The figures of a goal agree with its state, and its months get it there.
    fn adds_up(&self) {
        let view = self.view();
        let target = &view["target"];
        if target.is_null() || self.state == "Archived" {
            return;
        }
        let amount = |name: &str| milli(&target[name]);
        let to_go = (amount("amount") - milli(&view["available"])).max(0);
        assert_eq!(amount("to_go"), to_go);
        assert_eq!(target["state"] == "behind", amount("more_needed") > 0);
        assert!(amount("more_needed") <= to_go);
        if target["state"] != "paused" {
            assert_eq!(target["state"] == "reached", to_go == 0);
        }
        let month = self.world.today().month();
        let due: Month = target["due"].as_str().unwrap().parse().unwrap();
        let months = i64::from(due.since(month).max(0) + 1);
        assert!(
            amount("monthly") * months >= amount("amount") - milli(&view["carried"]),
            "{} for {months} months is not enough",
            amount("monthly")
        );
    }
}

fn walk(diagram: &Diagram, steps: &[Step]) {
    let world = World::started();
    let mut goal = Goal {
        world: &world,
        diagram,
        state: OUTSIDE,
    };
    let mut bought: Option<(Id, Month)> = None;
    let write = |name: &str, input: Value| {
        let done = world.change(name, input);
        done.unwrap_or_else(|problem| panic!("{name}: {problem}"))
    };
    let camera = |field: &str, value: Value| {
        let mut input = json!({"category": "Camera"});
        input[field] = value;
        input
    };
    for step in steps {
        let from = goal.state;
        let this_month = world.today().month();
        match (step, from) {
            (Step::Set(amount, months), OUTSIDE) => {
                let by = this_month.plus(months.unwrap_or(3));
                let amount = amount.unwrap_or(500);
                write(
                    "set_goal",
                    json!({"category": "Camera", "amount": amount, "by": by}),
                );
                goal.goes("OnTrack", "add a goal");
            }
            (Step::Set(amount, months), "OnTrack" | "Behind" | "Reached" | "Spent") => {
                let mut input = json!({"category": "Camera"});
                if let Some(amount) = amount {
                    input["amount"] = json!(amount);
                }
                if let Some(months) = months {
                    input["by"] = json!(this_month.plus(*months));
                }
                if world.change("set_goal", input).is_err() {
                    // It is that already.
                    continue;
                }
                match (from, goal.says()) {
                    ("OnTrack", _) => goal.goes("OnTrack", "change the amount or date"),
                    ("Spent", _) => goal.goes("OnTrack", "set a new amount"),
                    ("Behind", "Behind") | ("Reached", "Reached") => {}
                    ("Behind", _) => goal.goes("OnTrack", "move the date or lower"),
                    _ => goal.goes("OnTrack", "raise the amount"),
                }
            }
            (Step::Fund, "Behind") => {
                write("fund_targets", json!({}));
                goal.goes("OnTrack", "fund this month");
            }
            // One that has what it asks for, is paused or is put away gets nothing.
            (Step::Fund, "OnTrack" | "Reached" | "Paused" | "Archived") => {
                let before = goal.assigned();
                world.refused("fund_targets", json!({}));
                assert_eq!(goal.assigned(), before);
            }
            (Step::Give(amount), "Behind" | "OnTrack" | "Paused") => {
                write("assign", camera("add", json!(amount)));
                match (from, goal.says()) {
                    ("Behind", "Behind") | ("Paused", _) | ("OnTrack", "OnTrack") => {}
                    ("Behind", _) => goal.goes("OnTrack", "fund this month"),
                    _ => goal.goes("Reached", "reaches the amount"),
                }
            }
            (Step::Pause, "OnTrack" | "Behind") => {
                write("set_goal", camera("paused", json!(true)));
                goal.goes("Paused", "pause");
                assert_eq!(milli(&goal.view()["target"]["more_needed"]), 0);
            }
            (Step::Resume, "Paused") => {
                write("set_goal", camera("paused", json!(false)));
                goal.goes("OnTrack", "resume");
            }
            (Step::Buy, "Reached") => {
                let saved = milli(&goal.view()["available"]) / 1000;
                let input = json!({
                    "amount": saved, "account": "Current", "title": "Camera shop",
                    "category": "Camera"
                });
                bought = Some((write("add_transaction", input), this_month));
                goal.goes("Spent", "spend it");
                assert_eq!(milli(&goal.view()["available"]), 0);
            }
            (Step::UndoBuying, "Spent") => {
                let (change, _) = bought.expect("it was bought");
                write("undo", json!({"change": change}));
                goal.goes("OnTrack", "undo the purchase");
            }
            (Step::Archive, "Spent") => {
                write(
                    "manage_setup",
                    json!({"action": "hide", "what": "category", "target": "Camera"}),
                );
                goal.goes("Archived", "archive");
            }
            (Step::BringBack, "Archived") => {
                write(
                    "manage_setup",
                    json!({"action": "show", "what": "category", "target": "Camera"}),
                );
                goal.goes("Spent", "bring it back");
            }
            (Step::Remove, "OnTrack") => {
                let before = goal.view();
                write("set_goal", camera("remove", json!(true)));
                goal.goes(OUTSIDE, "remove the goal");
                assert_eq!(goal.view()["available"], before["available"], "it stays");
            }
            (Step::NewMonth, _) => {
                world.go_to(this_month.next().day(5));
                if let ("OnTrack", "Behind") = (from, goal.says()) {
                    goal.goes("Behind", "a new month starts");
                }
            }
            _ => continue,
        }
        goal.adds_up();
        match goal.state {
            "Spent" => {
                // The month it was bought in asks for nothing more.
                if bought.is_some_and(|(_, month)| month == world.today().month()) {
                    assert_eq!(milli(&goal.view()["target"]["more_needed"]), 0);
                }
            }
            state => assert_eq!(goal.says(), state, "after {step:?} from {from}"),
        }
        if goal.state == "Archived" {
            let overview = world.done("get_overview", json!({}));
            assert_eq!(
                overview["to_do"]["underfunded"],
                json!([]),
                "it is put away"
            );
            let month = world.done("get_month", json!({}));
            assert_eq!(milli(&month["to_fund"]), 0, "it is put away");
        }
    }
}

#[test]
fn a_goal_goes_where_the_reference_says() {
    let diagram = Diagram::read("goal", &[]);
    let steps = prop::collection::vec(step(), 1..24);
    diagram.walk(200, steps, |steps| walk(&diagram, steps));
}
