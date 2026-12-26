//! Four things a person asks for often, written out for the assistant.

use rmcp::model::{Prompt, PromptArgument};
use serde_json::{Map, Value};

struct Written {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    /// The name, what it is, and whether it has to be given.
    asks: &'static [(&'static str, &'static str, bool)],
    text: &'static str,
}

/// `{month}` and the others are what the person gave.
const ALL: &[Written] = &[
    Written {
        name: "monthly-review",
        title: "Monthly review",
        description: "How a month went, and what to do for the next one.",
        asks: &[("month", "Like 2026-12. Without it, the month it is", false)],
        text: "Review the month {month} of my budget with me.

Read get_month, spending_report and income_report for it. Then tell me, in a few plain sentences: \
what came in and what went out, where I spent most, which categories went below zero, and how my \
goals and loans moved. Say what differs from the months before it, and only when the difference is \
large enough to matter.

Then propose what to do: cover what is overspent, and set aside for the targets. Show each proposal \
with a dry run, and make none of them before I say yes.",
    },
    Written {
        name: "weekly-check-in",
        title: "Weekly check-in",
        description: "Five minutes with the budget: what happened, and what needs you.",
        asks: &[],
        text: "Do the weekly check-in of my budget with me.

Read get_overview, and find_transactions for the last seven days. Tell me what I spent and on what, \
in two or three sentences. Then go through what needs attention, one thing at a time: transactions \
without a category, overspent categories, accounts to reconcile, conflicts to settle. Suggest an \
answer for each, and make a change only when I agree with it. For a conflict only ask: list_conflicts \
says what was done on both sides and what each choice leaves.",
    },
    Written {
        name: "clear-to-dos",
        title: "Clear the to-dos",
        description: "Work through what the budget waits for.",
        asks: &[],
        text: "Clear the to-dos of my budget with me.

get_overview lists them, and counts the conflicts that list_conflicts has. For a transaction \
without a category, look with list_titles at how I filed that title before and suggest that \
category. For an overspent category, suggest where the money can come from. For targets, say what \
they still need and whether Ready to assign covers it. For an account to reconcile, ask me for its \
real balance. For a conflict, tell me both sides and what each choice leaves, and ask me which one \
to keep.

Take similar ones together and ask me once for the lot. Make the changes I agree to, and end with \
what is left.",
    },
    Written {
        name: "can-i-afford",
        title: "Can I afford it?",
        description: "Whether the budget has room for something, and what it would cost elsewhere.",
        asks: &[
            ("amount", "What it costs", true),
            ("what", "What it is", false),
        ],
        text: "Can I afford {what} for {amount}?

Read get_month. Find the category it belongs to and say what is available there. When that is not \
enough, look at Ready to assign first, then at categories that have more than they need this month, \
and leave alone what is set aside for bills, loans and goals with a date. Answer with yes or no \
first, then where the money would come from and what that delays. Change nothing.",
    },
];

pub(crate) fn all() -> Vec<Prompt> {
    ALL.iter()
        .map(|one| {
            let asks: Vec<_> = one
                .asks
                .iter()
                .map(|&(name, what, needed)| {
                    PromptArgument::new(name)
                        .with_description(what)
                        .with_required(needed)
                })
                .collect();
            Prompt::new(one.name, Some(one.description), Some(asks)).with_title(one.title)
        })
        .collect()
}

/// The description and the text of a prompt, or what is wrong.
pub(crate) fn find(
    name: &str,
    given: &Map<String, Value>,
) -> Result<(&'static str, String), String> {
    let one = ALL.iter().find(|one| one.name == name);
    let one = one.ok_or_else(|| format!("There is no prompt {name}."))?;
    let mut text = one.text.to_owned();
    for &(name, _, needed) in one.asks {
        let value = given.get(name).and_then(Value::as_str).map(str::trim);
        let value = match value.filter(|value| !value.is_empty()) {
            Some(value) => value,
            None if needed => return Err(format!("Say the {name}.")),
            None if name == "month" => "it is now",
            None => "something",
        };
        text = text.replace(&format!("{{{name}}}"), value);
    }
    Ok((one.description, text))
}
