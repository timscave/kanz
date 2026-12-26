//! What two machines call the same thing: a copy gives what it makes a temporary number, and the main
//! server a real one (R20, R21 in `docs/architecture/sync.md`).

use std::collections::BTreeMap;

use kanz_commands::Numbered;
use kanz_core::{Change, Id};
use kanz_store::REAL_NUMBERS_END;
use serde_json::{Value, json};

/// The records that are new in a patch, in their order.
pub fn made_by(patch: &[Change]) -> Vec<Id> {
    let new = patch.iter().filter(|one| one.makes_a_record());
    new.map(Change::id).collect()
}

/// Notes that what has a temporary number here has a real one there.
pub fn pair(real: &mut BTreeMap<Id, Id>, here: Id, there: Id) {
    if Numbered::temporary(here).is_none() {
        assert_eq!(here, there, "both had it before");
        return;
    }
    assert!(there <= REAL_NUMBERS_END, "{there} is no real number");
    let before = real.insert(here, there);
    assert!(before.is_none_or(|before| before == there), "{here} is two");
}

/// The same with the real numbers, wherever they stand.
pub fn with_real(value: &mut Value, real: &BTreeMap<Id, Id>) {
    match value {
        Value::Number(number) => {
            if let Some(real) = number.as_i64().and_then(|one| real.get(&one)) {
                *value = json!(real);
            }
        }
        Value::Array(all) => all.iter_mut().for_each(|one| with_real(one, real)),
        Value::Object(fields) => fields.values_mut().for_each(|one| with_real(one, real)),
        _ => {}
    }
}
