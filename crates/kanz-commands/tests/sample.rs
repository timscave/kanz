//! The sample budget has the figures of the mocks.

use std::sync::LazyLock;

use jiff::tz::TimeZone;
use kanz_commands::{Caller, Commands, sample};
use serde_json::{Value, json};

struct Seeded {
    commands: Commands,
    _folder: tempfile::TempDir,
}

static SAMPLE: LazyLock<Seeded> = LazyLock::new(|| {
    let folder = tempfile::tempdir().unwrap();
    let commands = sample::seed(&folder.path().join("kanz.db"), TimeZone::UTC).unwrap();
    Seeded {
        commands,
        _folder: folder,
    }
});

fn ask(name: &str, input: Value) -> Value {
    SAMPLE
        .commands
        .call(name, input, Caller::OWNER)
        .unwrap_or_else(|problem| panic!("{problem}"))
}

fn text(value: &Value) -> String {
    value["text"]
        .as_str()
        .unwrap_or_default()
        .replace('\u{202f}', " ")
}

fn plain(value: &Value) -> String {
    value.as_str().unwrap_or_default().replace('\u{202f}', " ")
}

#[test]
fn the_books_add_up() {
    assert_eq!(SAMPLE.commands.check().unwrap(), Vec::<String>::new());
}

#[test]
fn every_category_is_as_in_the_mocks() {
    let sample: Value =
        serde_json::from_str(include_str!("../../../docs/design/sample.json")).unwrap();
    let month = ask("get_month", json!({}));
    for (group, wanted) in month["groups"]
        .as_array()
        .unwrap()
        .iter()
        .zip(sample["groups"].as_array().unwrap())
    {
        assert_eq!(group["name"], wanted["name"]);
        assert_eq!(group["colour"], wanted["colour"]);
        for (category, wanted) in group["categories"]
            .as_array()
            .unwrap()
            .iter()
            .zip(wanted["categories"].as_array().unwrap())
        {
            assert_eq!(category["name"], wanted["name"]);
            for field in ["assigned", "activity", "available"] {
                assert_eq!(
                    category[field]["milli"].as_i64().unwrap(),
                    wanted[field].as_i64().unwrap() * 1000,
                    "{field} of {}",
                    wanted["name"]
                );
            }
            let more = wanted
                .get("moreNeeded")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            assert_eq!(
                category["to_fund"]["milli"].as_i64().unwrap(),
                more * 1000,
                "more needed for {}",
                wanted["name"]
            );
        }
    }
    assert_eq!(text(&month["ready_to_assign"]["amount"]), "1 250.00");
    assert_eq!(text(&month["assigned"]), "25 289.00");
    assert_eq!(text(&month["spent"]), "16 051.00");
    assert_eq!(text(&month["overspent"]), "186.00");
    assert_eq!(text(&month["to_fund"]), "1 041.00");
    assert_eq!(
        month["counts"],
        json!({"overspent": 2, "underfunded": 4, "with_money": 34})
    );
}

#[test]
fn home_is_as_in_its_mock() {
    let home = ask("get_overview", json!({}));
    assert_eq!(home["title"], "Tuesday 15 December");
    let to_do = &home["to_do"];
    assert_eq!(to_do["count"], 9);
    let names = |list: &Value| -> Vec<String> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|one| {
                one.get("name")
                    .or(one.get("title"))
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect()
    };
    assert_eq!(names(&to_do["needs_category"]), ["Pharmacie Atlas"]);
    assert_eq!(
        names(&to_do["overspent"]),
        ["Eating out", "Software subscriptions"]
    );
    assert_eq!(
        names(&to_do["underfunded"]),
        ["Family loan", "New laptop", "Car insurance", "Domains"]
    );
    assert_eq!(names(&to_do["reconcile"]), ["Cash", "Savings"]);
    assert_eq!(
        names(&home["pinned"]),
        ["Emergency fund", "Groceries", "Fuel"]
    );
    let accounts: Vec<_> = home["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| (one["name"].as_str().unwrap(), text(&one["balance"])))
        .collect();
    assert_eq!(
        accounts,
        [
            ("Cash", "1 750.00".to_owned()),
            ("Current account", "14 320.00".to_owned()),
            // The mock has 32 000.00, which its own categories do not add up to.
            ("Savings", "35 043.00".to_owned()),
            ("Car loan", "−48 500.00".to_owned()),
            ("Family loan", "−15 000.00".to_owned()),
            ("Lent to a friend", "3 000.00".to_owned()),
        ]
    );
}

#[test]
fn goals_and_loans_are_as_in_their_mocks() {
    let goals = ask("list_goals", json!({}));
    for (field, wanted) in [
        ("saved", "41 350.00"),
        ("wanted", "86 900.00"),
        ("owed", "63 500.00"),
        ("monthly", "8 625.00"),
        ("more_needed", "1 041.00"),
    ] {
        assert_eq!(text(&goals[field]), wanted, "{field}");
    }
    assert_eq!(goals["behind"], 4);
    assert_eq!(goals["goals"].as_array().unwrap().len(), 13);
    let laptop = &goals["goals"][9];
    assert_eq!(laptop["name"], "New laptop");
    assert_eq!(
        plain(&laptop["target"]["outlook"]),
        "600.00 a month gets you there by Nov 2027. At this month’s 400.00, you get there by May 2028."
    );
    assert_eq!(goals["paying_off"][0]["colour"], "#BC4A22");
    assert_eq!(text(&goals["paying_off"][0]["paid"]), "31 500.00");

    let car = ask("get_loan", json!({"loan": "Car loan", "extra": 500}));
    assert_eq!(text(&car["loan"]["owed"]), "48 500.00");
    assert_eq!(text(&car["loan"]["paid"]), "31 500.00");
    assert_eq!(car["rate_text"], "6.5%");
    assert_eq!(car["plan"]["payments"], 38);
    assert_eq!(text(&car["plan"]["interest"]), "5 153.48");
    assert_eq!(car["plan"]["paid_off_text"], "Feb 2030");
    assert_eq!(car["what_if"]["plan"]["paid_off_text"], "Mar 2029");
    assert_eq!(car["what_if"]["months_sooner"], 11);
    assert_eq!(text(&car["what_if"]["less_interest"]), "1 417.95");
    assert_eq!(car["payment_text"], "On the 5th, from Car loan payment");
    assert_eq!(
        plain(&car["plan"]["text"]),
        "38 payments, 5 153.48 of interest still to pay"
    );
    assert_eq!(
        car["what_if"]["headline"],
        "Paid off Mar 2029, 11 months sooner"
    );
    assert_eq!(
        plain(&car["what_if"]["text"]),
        "1 417.95 less interest, at 1 950.00 a month"
    );
    let first = &car["transactions"][0];
    assert_eq!(first["title"], "Payment from Current account");
    let interest: Vec<_> = car["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|one| one["title"] == "Interest")
        .take(4)
        .map(|one| text(&one["amount"]))
        .collect();
    assert_eq!(interest, ["−269.10", "−275.47", "−281.79", "−288.09"]);

    let family = ask("get_loan", json!({"loan": "Family loan", "payment": 3000}));
    assert_eq!(text(&family["loan"]["monthly"]), "2 143.00");
    assert_eq!(text(&family["loan"]["more_needed"]), "643.00");
    assert_eq!(family["what_if"]["plan"]["payments"], 5);
    assert_eq!(family["what_if"]["plan"]["paid_off_text"], "May 2027");
    assert_eq!(family["what_if"]["headline"], "Done May 2027");
    assert_eq!(plain(&family["what_if"]["text"]), "5 payments of 3 000.00");
    assert_eq!(family["transactions"][1]["title"], "Borrowed");

    let friend = ask("get_loan", json!({"loan": "Lent to a friend"}));
    let lent = &friend["transactions"][0];
    assert_eq!(lent["title"], "Lent from Current account");
}

#[test]
fn reports_are_as_in_their_mocks() {
    let report = ask("spending_report", json!({}));
    assert_eq!(report["title"], "Jul to Dec 2026");
    let row = |row: &Value| {
        (
            row["name"].as_str().unwrap().to_owned(),
            text(&row["average"]),
            text(row["months"].as_array().unwrap().last().unwrap()),
        )
    };
    let rows: Vec<_> = report["rows"].as_array().unwrap().iter().map(row).collect();
    let wanted = [
        ("Bills", "5 467.00", "5 161.00"),
        ("Everyday", "4 805.00", "4 170.00"),
        ("Debt", "2 450.00", "1 450.00"),
        ("Kids", "1 522.00", "1 350.00"),
        ("Parents", "883.00", "800.00"),
        ("Work", "761.00", "716.00"),
        ("Giving", "700.00", "700.00"),
        ("Education", "450.00", "450.00"),
        ("Health", "521.00", "345.00"),
        ("Home", "450.00", "300.00"),
        ("Fun", "629.00", "245.00"),
        ("Subscriptions", "180.00", "180.00"),
        ("Pets", "171.00", "120.00"),
        ("Car", "284.00", "64.00"),
    ]
    .map(|(a, b, c)| (a.to_owned(), b.to_owned(), c.to_owned()));
    assert_eq!(rows[..14], wanted);
    let total: Vec<_> = report["total"]["months"]
        .as_array()
        .unwrap()
        .iter()
        .map(text)
        .collect();
    assert_eq!(
        total,
        [
            "18 719.00",
            "24 889.00",
            "18 409.00",
            "17 359.00",
            "22 734.00",
            "16 051.00"
        ]
    );
    assert_eq!(text(&report["total"]["average"]), "20 422.00");

    let one = ask("spending_report", json!({"category": "Eating out"}));
    assert_eq!(text(&one["total"]["average"]), "277.00");
    assert_eq!(one["said"][5], "Spent on Eating out in December so far.");
    let group = ask("spending_report", json!({"group": "Everyday"}));
    assert_eq!(group["said"][5], "Spent in Everyday in December so far.");
    assert_eq!(report["said"][0], "Spent in July.");
    let titles: Vec<_> = report["periods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        [
            "Jul to Dec 2026",
            "Jan to Jun 2026",
            "Jul to Dec 2025",
            "Jan to Jun 2025",
            "Jul to Dec 2024"
        ]
    );
    let earlier = ask("spending_report", json!({"last": "2025-12"}));
    assert_eq!(earlier["title"], "Jul to Dec 2025");
    assert_eq!(earlier["periods"], report["periods"]);
    assert_eq!(earlier["said"][5], "Spent in December 2025.");

    let income = ask("income_report", json!({}));
    let left: Vec<_> = income["months"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| text(&one["left"]))
        .collect();
    assert_eq!(
        left,
        [
            "5 781.00",
            "−389.00",
            "7 591.00",
            "7 141.00",
            "1 766.00",
            "4 949.00"
        ]
    );
    assert_eq!(text(&income["average_left"]), "4 378.00");
    let said = |input| ask("income_report", input)["said"].clone();
    assert_eq!(
        said(json!({})),
        "left over in an average month, from July to November."
    );
    assert_eq!(
        said(json!({"last": "2025-12"})),
        "left over in an average month, from July to December 2025."
    );
    assert_eq!(
        said(json!({"last": "2026-03"})),
        "left over in an average month, from October 2025 to March."
    );
    assert_eq!(said(json!({"months": 1})), "left over in December so far.");
}

#[test]
fn history_begins_as_in_its_mock() {
    let changes = ask("list_changes", json!({"limit": 14}));
    let said: Vec<_> = changes["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| {
            let words = one["did"].as_str().unwrap().replace('\u{202f}', " ");
            format!(
                "{} {} {words}",
                one["day"].as_str().unwrap(),
                one["time"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(
        said,
        [
            "Today 09:12 Added −120.00 at Marché central in Groceries",
            "Today 08:40 Moved 300.00 from Eating out to Groceries",
            "Yesterday 21:04 Reconciled Current account at 14 320.00",
            "Yesterday 20:58 Marked 6 transactions cleared in Current account",
            "Yesterday 19:30 Added −85.00 at Pharmacie Atlas, with no category yet",
            "Yesterday 08:15 Assigned 150.00 to Clothing",
            "Sun 13 Dec 18:42 Added −64.00 at Café du coin in Eating out",
            "Sun 13 Dec 11:05 Changed the Vacation goal to 12 000.00 by Aug 2027",
            "Sat 12 Dec 17:20 Added −642.50 at Supermarché, split over Groceries and Household",
            "Sat 12 Dec 17:02 Added −300.00 at Station service in Fuel",
            "Sat 12 Dec 09:48 Added −14.00 at Parking in Parking and tolls",
            "Fri 11 Dec 20:11 Added −312.00 at Eau et électricité in Electricity and water",
            "Fri 11 Dec 08:03 Added −38.00 at Boulangerie in Groceries",
            "Thu 10 Dec 12:30 Transferred 2 000.00 from Current account to Savings",
        ]
    );
    assert_eq!(changes["changes"][5]["undone"], true);
    let funded = ask("list_changes", json!({"text": "funded 14"}));
    assert_eq!(
        funded["changes"][0]["did"]
            .as_str()
            .unwrap()
            .replace('\u{202f}', " "),
        "Funded 14 targets with 9 240.00"
    );
}

#[test]
fn an_account_has_its_running_balance() {
    let found = ask("find_transactions", json!({"account": "Cash", "limit": 13}));
    let rows: Vec<_> = found["transactions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| {
            format!(
                "{} {} {} {}",
                one["date_text"].as_str().unwrap(),
                one["title"].as_str().unwrap(),
                text(&one["balance"]),
                text(&one["amount"])
            )
        })
        .collect();
    assert_eq!(rows[0], "Today Marché central 1 750.00 −120.00");
    assert_eq!(rows[8], "Sat 5 From Current account 2 282.00 1 500.00");
    assert_eq!(rows[12], "Tue 1 Association 1 142.00 −200.00");
    assert_eq!(found["months"][0]["count"], 13);
    assert_eq!(found["months"][0]["name"], "December");
    assert_eq!(found["needs_category"], 1);
    assert_eq!(found["not_cleared"], 2);
}
