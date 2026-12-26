//! A copy that follows its main server: two real servers in one process, over 127.0.0.1, with a relay
//! between them. The rules are those of `docs/architecture/sync.md`.

mod alone;
mod another;
mod asleep;
mod by_hand;
mod conflicts;
mod cuts;
mod damaged;
mod disk;
mod formats;
mod joining;
mod lost;
#[path = "../common/over.rs"]
mod over;
mod pc;
mod promoted;
mod trouble;
mod waits;
mod writing;

use std::time::{Duration, Instant};

use pc::{Pc, until};
use serde_json::json;

const SECOND: Duration = Duration::from_secs(1);

/// R10, R11.
#[test]
fn a_change_on_the_main_server_is_on_the_copy_within_a_second() {
    let (main, copy) = (Pc::with_the_sample(), Pc::empty());
    let relay = copy.follow(&main);
    copy.is_like(&main);
    let sync = copy.sync();
    assert_eq!(
        sync,
        json!({
            "role": "copy", "state": "connected", "reason": null, "text": "Up to date",
            "next": null,
            "main": {
                "address": format!("http://{}", relay.address()),
                "kanz": env!("CARGO_PKG_VERSION"),
            },
            "synced": {
                "version": main.version(),
                "when": {"at": 1_797_325_920, "text": "today at 09:12"},
            },
            "queued": 0, "sending": null, "conflicts": 0,
        })
    );
    let mut events = copy.events();
    assert_eq!(events.next(), Some(("sync".to_owned(), sync)));

    for add in 1..=20 {
        let begun = Instant::now();
        let version = main.assign(add)["version"].as_u64().unwrap();
        until("the change is on the copy", || copy.version() == version);
        assert!(begun.elapsed() < SECOND, "{:?}", begun.elapsed());
    }
    let changed = events.find(|(name, _)| name == "change").unwrap().1;
    assert_eq!(changed["did"], "Assigned 1.00 to Groceries", "{changed}");
    let (status, _) = main.ask("POST", "/v1/undo", &json!({}));
    assert_eq!(status, 200);
    copy.gets_all_of(&main);
    copy.is_like(&main);
    let history = |pc: &Pc| pc.get("/v1/changes?limit=50");
    assert_eq!(history(&copy), history(&main));
    assert_eq!(copy.get("/v1/overview"), main.get("/v1/overview"));
}
