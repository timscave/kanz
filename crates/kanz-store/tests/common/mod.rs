//! Builds a budget again from its log alone, as another machine does, and compares the two files.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use kanz_store::{Logged, Store, open_reader, to_send, whole_after};
use rusqlite::types::Value;
use rusqlite::{Connection, params};

/// Every table with all its rows, in the order of the file, and how each is made.
fn all_of(sql: &Connection) -> BTreeMap<String, (String, Vec<Vec<Value>>)> {
    let mut tables = sql
        .prepare("SELECT name, sql FROM sqlite_schema WHERE type = 'table'")
        .unwrap();
    let tables = tables.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
    tables
        .unwrap()
        .map(|table| {
            let (name, made): (String, String) = table.unwrap();
            // A migration took rows out, and only the order of the others means something.
            let what = if name == "application_rows" {
                "version, row_number() OVER (PARTITION BY version ORDER BY position), \
                 entity, record_id, before, after"
            } else {
                "*"
            };
            let mut select = (sql.prepare(&format!("SELECT {what} FROM \"{name}\""))).unwrap();
            let columns = select.column_count();
            let rows = select
                .query_map([], |row| (0..columns).map(|at| row.get(at)).collect())
                .unwrap();
            let mut rows: Vec<Vec<Value>> = rows.map(Result::unwrap).collect();
            rows.sort_by_key(|row| format!("{row:?}"));
            (name, (made, rows))
        })
        .collect()
}

/// The budget at `path` is the same when it is built again from what its log says, and so is
/// everything else in the file.
pub fn is_built_again_from_its_log(path: &Path) {
    let folder = tempfile::tempdir().unwrap();
    let (sent, built) = (
        folder.path().join("sent.db"),
        folder.path().join("built.db"),
    );
    let mut made = to_send(path).unwrap();
    let mut content = Vec::new();
    made.file.read_to_end(&mut content).unwrap();
    std::fs::write(&sent, content).unwrap();
    let sent = open_reader(&sent).unwrap();

    let store = Store::open(&built).unwrap();
    let whose: (String, i64) = sent
        .query_row("SELECT identity, replaced FROM budget", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    store
        .connection()
        .execute(
            "UPDATE budget SET identity = ?1, replaced = ?2",
            params![whose.0, whose.1],
        )
        .unwrap();
    drop(store);

    let mut store = Store::open(&built).unwrap();
    // A test need not wait for the disk.
    (store.connection())
        .pragma_update(None, "synchronous", "off")
        .unwrap();
    loop {
        let page = whole_after(&sent, store.budget().version).unwrap();
        if page.is_empty() {
            break;
        }
        // As they go over the network, and some of them together.
        let page: Vec<Logged> = page
            .iter()
            .map(|one| serde_json::from_str(&serde_json::to_string(one).unwrap()).unwrap())
            .collect();
        for some in page.chunks(7) {
            let accepted = store.accept_all(some).unwrap();
            if let Some(error) = accepted.stopped {
                panic!("{error}: {:?}", some[accepted.applied.len()]);
            }
        }
    }
    assert_eq!(store.budget().version, made.version);
    assert_eq!(store.check().unwrap().problems, Vec::<String>::new());
    // What is in memory is what the next start reads.
    let held = store.budget();
    drop(store);
    let again = Store::open(&built).unwrap();
    assert_eq!(again.budget().snapshot().accounts, held.snapshot().accounts);

    let (sent, built) = (all_of(&sent), all_of(again.connection()));
    assert!(sent.keys().eq(built.keys()));
    for (name, (made, rows)) in &sent {
        let (also, others) = &built[name];
        assert_eq!(made, also);
        for (row, other) in rows.iter().zip(others) {
            assert_eq!(row, other, "in {name}");
        }
        assert_eq!(rows.len(), others.len(), "in {name}");
    }
}
