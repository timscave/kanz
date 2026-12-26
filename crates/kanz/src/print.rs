//! An answer as a person reads it in a terminal. It is made from the answer's shape, so an
//! operation needs nothing for it. `--json` has everything, and in full.

use std::fmt::Write;

use serde_json::{Map, Value};

/// What only a screen needs: colours, and dates and names said a second way.
const FOR_A_SCREEN: [&str; 5] = ["colour", "date_text", "day", "reconciled_text", "title"];

/// The fields that say something here.
fn shown(fields: &Map<String, Value>) -> impl Iterator<Item = (&String, &Value)> {
    fields
        .iter()
        .filter(|(_, value)| !value.is_null() && *value != "")
        .filter(|(name, _)| !FOR_A_SCREEN.contains(&name.as_str()))
}

/// The lines of a transaction, or anything else as short: "Groceries −560.00, Household −82.50".
fn small(value: &Value) -> Option<String> {
    let fields = value.as_object()?;
    let mut cells: Vec<_> = shown(fields)
        .filter(|(name, _)| *name != "id")
        .map(|(name, value)| Some((name != "category", cell(value)?)))
        .collect::<Option<_>>()?;
    cells.sort_by_key(|(later, _)| *later);
    (1..=2).contains(&cells.len()).then(|| {
        let cells: Vec<_> = cells.into_iter().map(|(_, cell)| cell).collect();
        cells.join(" ")
    })
}

/// A field's name as a heading: "ready_to_assign" is "Ready to assign".
fn heading(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// What fits in one cell. An amount, a moment and a record are objects that have a text or a name.
fn cell(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::Bool(true) => Some("yes".to_owned()),
        Value::Bool(false) => Some("no".to_owned()),
        Value::Number(number) => Some(number.to_string()),
        Value::String(text) => (!text.is_empty()).then(|| text.replace('\n', " ")),
        Value::Array(all) => {
            let cells: Option<Vec<_>> = all
                .iter()
                .map(|one| cell(one).or_else(|| small(one)))
                .collect();
            cells
                .filter(|cells| !cells.is_empty())
                .map(|cells| cells.join(", "))
        }
        Value::Object(fields) => {
            if let (2, Some(before), Some(after)) =
                (fields.len(), fields.get("before"), fields.get("after"))
            {
                return Some(format!("{} → {}", cell(before)?, cell(after)?));
            }
            let small = fields
                .values()
                .all(|one| !one.is_object() && !one.is_array());
            let named = fields.get("text").or_else(|| fields.get("name"));
            named.filter(|_| small).and_then(cell)
        }
    }
}

fn is_figure(value: &Value) -> bool {
    value.is_number() || value.get("milli").is_some()
}

fn width(text: &str) -> usize {
    text.chars().count()
}

fn padded(text: &str, to: usize, right: bool) -> String {
    let space = " ".repeat(to.saturating_sub(width(text)));
    if right {
        format!("{space}{text}")
    } else {
        format!("{text}{space}")
    }
}

struct Column {
    title: String,
    cells: Vec<String>,
    /// Figures stand at the right.
    right: bool,
}

/// Rows of objects as columns, without the ones that are empty in every row.
fn table(rows: &[&Map<String, Value>], margin: &str, out: &mut String) {
    let mut names: Vec<&String> = Vec::new();
    for (name, _) in rows.iter().flat_map(|row| shown(row)) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    // The number first and the name next: what the next command needs, and what it is.
    names.sort_by_key(|name| match name.as_str() {
        "id" | "change" => 0,
        "name" | "date" => 1,
        _ => 2,
    });
    let mut columns = Vec::new();
    for name in names {
        let values: Vec<_> = rows.iter().map(|row| row.get(name)).collect();
        let cells: Vec<_> = values
            .iter()
            .map(|value| value.and_then(cell).unwrap_or_default())
            .collect();
        if cells.iter().all(String::is_empty) {
            continue;
        }
        let right = values.iter().flatten().any(|value| is_figure(value));
        columns.push(Column {
            title: heading(name),
            cells,
            right,
        });
    }
    let mut lines = vec![String::new(); rows.len() + 1];
    for column in columns {
        let cells = || std::iter::once(&column.title).chain(&column.cells);
        let wide = cells().map(|cell| width(cell)).max().unwrap_or(0);
        for (line, cell) in lines.iter_mut().zip(cells()) {
            line.push_str(&padded(cell, wide, column.right));
            line.push_str("  ");
        }
    }
    for line in lines {
        let _ = writeln!(out, "{margin}{}", line.trim_end());
    }
}

/// Whether some row has more under it than fits in a cell.
fn deep(row: &Map<String, Value>) -> bool {
    row.values().any(|value| {
        value
            .as_array()
            .is_some_and(|all| !all.is_empty() && cell(value).is_none())
    })
}

fn list(all: &[Value], margin: &str, out: &mut String) {
    let rows: Vec<_> = all.iter().filter_map(Value::as_object).collect();
    if rows.len() < all.len() {
        for one in all.iter().filter_map(cell) {
            let _ = writeln!(out, "{margin}{one}");
        }
    } else if rows.iter().any(|row| deep(row)) {
        for (at, row) in rows.iter().enumerate() {
            if at > 0 {
                out.push('\n');
            }
            object(row, margin, out);
        }
    } else {
        table(&rows, margin, out);
    }
}

fn object(fields: &Map<String, Value>, margin: &str, out: &mut String) {
    let (short, long): (Vec<_>, Vec<_>) = shown(fields)
        .map(|(name, value)| (heading(name), value, cell(value)))
        .partition(|(_, value, in_one)| {
            // A list of records is a table, however short.
            let record = |one: &Value| one.is_object() && cell(one).is_none();
            let records = value.as_array().is_some_and(|all| all.iter().any(record));
            !records && (in_one.is_some() || value.as_array().is_some_and(Vec::is_empty))
        });
    let wide = short
        .iter()
        .map(|(name, ..)| width(name))
        .max()
        .unwrap_or(0);
    for (name, _, cell) in &short {
        if let Some(cell) = cell {
            let _ = writeln!(out, "{margin}{}  {cell}", padded(name, wide, false));
        }
    }
    for (name, value, _) in long {
        let mut under = String::new();
        nested(value, &format!("{margin}  "), &mut under);
        if !under.trim().is_empty() {
            let _ = write!(out, "\n{margin}{name}\n{under}");
        }
    }
}

fn nested(value: &Value, margin: &str, out: &mut String) {
    match value {
        Value::Object(fields) => object(fields, margin, out),
        Value::Array(all) => list(all, margin, out),
        other => {
            let _ = writeln!(out, "{margin}{}", cell(other).unwrap_or_default());
        }
    }
}

/// What a write did: its sentence, what it changed, and how to take it back.
fn written(result: &Value) -> String {
    let mut out = String::new();
    let did = result["did"].as_str().unwrap_or_default();
    let _ = if result["dry_run"] == true {
        writeln!(out, "Would be done, and nothing was changed: {did}")
    } else if result["queued"] == true {
        writeln!(out, "Queued until the main server answers: {did}")
    } else {
        writeln!(out, "{did}")
    };
    let effect = &result["effect"];
    let mut rows = vec![("Ready to assign", &effect["ready_to_assign"])];
    for list in ["categories", "accounts"] {
        let moved = effect[list].as_array().into_iter().flatten();
        rows.extend(moved.map(|one| (one["name"].as_str().unwrap_or_default(), one)));
    }
    rows.retain(|(_, row)| row["before"] != row["after"]);
    let text = |row: &Value, side: &str| cell(&row[side]).unwrap_or_default();
    let widest = |of: &dyn Fn(&(&str, &Value)) -> usize| rows.iter().map(of).max().unwrap_or(0);
    let names = widest(&|(name, _)| width(name));
    let before = widest(&|(_, row)| width(&text(row, "before")));
    let after = widest(&|(_, row)| width(&text(row, "after")));
    for (name, row) in &rows {
        let _ = writeln!(
            out,
            "  {}  {} → {}",
            padded(name, names, false),
            padded(&text(row, "before"), before, true),
            padded(&text(row, "after"), after, true)
        );
    }
    for note in effect["notes"].as_array().into_iter().flatten() {
        let _ = writeln!(out, "{}", note.as_str().unwrap_or_default());
    }
    if let Some(change) = result["change"].as_i64() {
        let back = result["undo"]["operation"].as_str().unwrap_or("undo");
        let _ = writeln!(out, "To take it back: kanz {back} --change {change}");
    }
    out
}

/// How far a copy is: the sentence first, what to do about it, and then the rest that says something.
fn synced(sync: &Value) -> String {
    let mut out = String::new();
    for line in ["text", "next"] {
        if let Some(line) = sync[line].as_str() {
            let _ = writeln!(out, "{line}");
        }
    }
    let many = |name: &str| sync[name].as_i64().filter(|many| *many > 0);
    let rows = [
        ("Main server", cell(&sync["main"]["address"])),
        ("Last synced", cell(&sync["synced"]["when"]["text"])),
        (
            "Changes that wait",
            many("queued").map(|many| many.to_string()),
        ),
        ("Conflicts", many("conflicts").map(|many| many.to_string())),
    ];
    let rows: Vec<_> = rows
        .iter()
        .filter_map(|(name, cell)| Some((name, cell.as_ref()?)))
        .collect();
    let wide = rows.iter().map(|(name, _)| width(name)).max().unwrap_or(0);
    for (name, cell) in rows {
        let _ = writeln!(out, "{}  {cell}", padded(name, wide, false));
    }
    out
}

pub(crate) fn answer(value: &Value) -> String {
    if value["did"].is_string() && value["effect"].is_object() {
        return written(value);
    }
    if value["role"].is_string() {
        return synced(value);
    }
    if value["sync"]["role"].is_string() {
        let mut done = value.clone();
        let sync = done["sync"].take();
        return answer(&done) + &synced(&sync);
    }
    let mut out = String::new();
    match value.as_object().zip(value["did"].as_str()) {
        Some((fields, did)) => {
            let mut rest = fields.clone();
            rest.remove("did");
            let _ = writeln!(out, "{did}");
            object(&rest, "", &mut out);
        }
        None => nested(value, "", &mut out),
    }
    if out.trim().is_empty() {
        out = "Nothing.\n".to_owned();
    }
    out
}

/// A refusal: what is wrong, what a name may have meant, and what to do.
pub(crate) fn problem(problem: &kanz_ops::Problem) -> String {
    let mut out = format!("{}\n", problem.message);
    for one in &problem.candidates {
        let within = one.within.as_deref();
        let within = within.map_or(String::new(), |within| format!(", in {within}"));
        let _ = writeln!(out, "  {}  {}{within}", one.id, one.name);
    }
    for one in &problem.changes {
        let _ = writeln!(out, "  {}  {}", one.change, one.did);
    }
    if let Some(next) = &problem.next {
        let _ = writeln!(out, "{next}");
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn fields_come_before_tables() {
        let shown = answer(&json!({
            "rows": [
                {"name": "Rent", "id": 3, "available": {"milli": 1000, "text": "1.00"}, "none": null},
                {"name": "Groceries", "id": 14, "available": {"milli": -20000, "text": "-20.00"}},
            ],
            "ready_to_assign": {"milli": 0, "text": "0.00"},
            "empty": [],
        }));
        assert_eq!(
            shown,
            "Ready to assign  0.00\n\nRows\n  Id  Name       Available\n   3  Rent            1.00\n  \
             14  Groceries     -20.00\n"
        );
    }

    #[test]
    fn a_copy_says_how_far_it_is() {
        let mut sync = json!({
            "role": "copy", "state": "connected", "reason": null, "text": "Up to date", "next": null,
            "main": {"address": "http://100.64.0.10:4765", "kanz": "0.3.0"},
            "synced": {"version": 849, "when": {"at": 1, "text": "today at 09:12"}},
            "queued": 0, "sending": null, "conflicts": 0,
        });
        let rest = "Main server  http://100.64.0.10:4765\nLast synced  today at 09:12\n";
        assert_eq!(answer(&sync), format!("Up to date\n{rest}"));
        let connected = json!({"did": "Connected", "kept": "/backups/old.db", "sync": sync});
        assert_eq!(
            answer(&connected),
            format!("Connected\nKept  /backups/old.db\nUp to date\n{rest}")
        );
        sync["text"] = json!("The disk of this computer is full");
        sync["next"] = json!("Make room on it.");
        sync["queued"] = json!(2);
        assert_eq!(
            answer(&sync),
            "The disk of this computer is full\nMake room on it.\n\
             Main server        http://100.64.0.10:4765\nLast synced        today at 09:12\n\
             Changes that wait  2\n"
        );
    }

    #[test]
    fn a_write_says_what_moved() {
        let amount = |text: &str| json!({"milli": 1, "text": text});
        let shown = answer(&json!({
            "did": "Assigned 5.00 to Rent", "change": 8, "dry_run": false,
            "undo": {"operation": "undo", "change": 8},
            "effect": {
                "ready_to_assign": {"before": amount("10.00"), "after": amount("5.00")},
                "categories": [{"id": 1, "name": "Rent", "before": amount("0.00"), "after": amount("5.00")}],
                "accounts": [], "notes": ["A note."],
            },
        }));
        assert_eq!(
            shown,
            "Assigned 5.00 to Rent\n  Ready to assign  10.00 → 5.00\n  Rent              0.00 → \
             5.00\nA note.\nTo take it back: kanz undo --change 8\n"
        );
    }
}
