//! What is about the main server that this machine follows: how far the budget here is, whom it follows, and
//! which changes wait for a person to choose. It is no change to the budget, so it is not in History, takes
//! no `dry_run` and is not undone with `undo`. The routes, the MCP tools and the commands are made from
//! [`SYNC`]. `kanz-sync` runs them.

use std::sync::LazyLock;

use kanz_ops::{Definition, Kind, Method};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Who;
use crate::admin::Moment;
use crate::conflicts::{ConflictList, SettleConflictInput, Settled};

/// What is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    GetSync,
    SyncNow,
    ListConflicts,
    SettleConflict,
    ConnectMain,
    DisconnectMain,
}

pub struct Syncing {
    pub definition: Definition,
    pub ask: Ask,
}

impl Syncing {
    pub fn name(&self) -> &'static str {
        self.definition.name
    }

    pub fn input_schema(&self) -> Value {
        (self.definition.input)().to_value()
    }

    pub fn output_schema(&self) -> Value {
        let output = self.definition.output;
        output.map_or(Value::Null, |output| output().to_value())
    }

    /// Whether somebody may ask it. The owner and the assistant all, a script what it can read, and another
    /// machine none: it asks its own.
    pub fn is_for(&self, who: Who) -> bool {
        match who {
            Who::Owner | Who::Assistant(_) => true,
            Who::Script(_) => match self.ask {
                Ask::GetSync | Ask::ListConflicts => true,
                Ask::SyncNow | Ask::SettleConflict | Ask::ConnectMain | Ask::DisconnectMain => {
                    false
                }
            },
            Who::Device(_) => false,
        }
    }
}

/// What this machine is to the budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// It has the budget.
    Main,
    /// It follows a main server.
    Copy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SyncState {
    /// It has everything the main server has.
    Connected,
    /// It is getting there.
    Syncing,
    /// The main server does not answer.
    Offline,
    /// A person has to do something. `reason` says why and `next` what.
    NeedsAttention,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SyncReason {
    /// The main server does not take the token of this machine any more.
    Revoked,
    /// The main server has another budget.
    OtherBudget,
    /// The two versions of Kanz do not understand each other.
    OtherFormat,
    /// The main server is another one now, or has another history.
    Replaced,
    /// Two computers are a main server of the same budget, and a person has to say which one stays.
    TwoMainServers,
    /// The main server that this one took the place of does not take its token any more, so nobody can tell it.
    OldMainServerRefuses,
    /// One of the two has no room on its disk.
    DiskFull,
    /// The budget of the main server does not add up.
    Damaged,
    /// This computer cannot read or write the files of the budget.
    Unable,
}

/// The main server that a copy follows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MainView {
    pub address: String,
    /// Its version of Kanz. Nothing before it answered once.
    pub kanz: Option<String>,
}

/// When a copy last had everything the main server had.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Synced {
    /// The version of the budget here.
    pub version: u64,
    pub when: Moment,
}

/// The change that is on its way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Sending {
    pub number: u32,
    pub of: u32,
}

/// Where the budget here comes from, and how far it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SyncView {
    pub role: Role,
    /// Nothing on a main server.
    pub state: Option<SyncState>,
    /// Why a person has to do something. A main server has one when another machine took its place, or is
    /// one too or may be.
    pub reason: Option<SyncReason>,
    /// The state in a sentence.
    pub text: String,
    /// What to do, when there is something to do. On a copy also what became of a budget file here that is
    /// damaged or gone, and where a whole one is kept.
    pub next: Option<String>,
    /// Nothing on a main server.
    pub main: Option<MainView>,
    /// Nothing on a main server, and before the first time.
    pub synced: Option<Synced>,
    /// How many changes are not on the main server yet.
    pub queued: u32,
    pub sending: Option<Sending>,
    /// How many choices there are to make.
    pub conflicts: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NothingToSay {}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectMainInput {
    /// The file that `kanz devices add` wrote on the main server: the whole path of it, on this
    /// computer.
    pub file: String,
    /// Put the budget of the main server in the place of another one that is here. That one is kept in
    /// `backups/`.
    #[serde(default)]
    pub replace: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DisconnectMainInput {
    /// Do it also when changes are queued. They are made in the budget here then, and sent no more.
    #[serde(default)]
    pub even_if_queued: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Connected {
    pub did: String,
    /// Where the budget is kept that was replaced.
    pub kept: Option<String>,
    /// Where the list is kept of what waited for that budget. It is there also when the file of the
    /// budget was lost.
    pub kept_queue: Option<String>,
    /// How many changes came into the list of conflicts with it. Only this computer had them. One that needs
    /// another of them is listed with that one, and is not counted.
    pub only_here: u32,
    pub sync: SyncView,
}

/// Defines one of [`SYNC`]. Each is at every door.
macro_rules! sync {
    ($ask:ident $name:literal ($input:ty) -> $output:ty, $method:ident $path:literal, $kind:ident,
     $title:literal, $description:literal) => {
        Syncing {
            definition: Definition {
                name: $name,
                method: Method::$method,
                path: $path,
                kind: Kind::$kind,
                title: $title,
                description: $description,
                not_at: &[],
                input: || schemars::schema_for!($input),
                output: Some(|| schemars::schema_for!($output)),
            },
            ask: Ask::$ask,
        }
    };
}

pub static SYNC: LazyLock<Vec<Syncing>> = LazyLock::new(|| {
    vec![
        sync!(GetSync "get_sync"(NothingToSay) -> SyncView, Get "/sync", Read, "Syncing",
            "Whether the budget here is a copy of one on a main server, how far it is, and what to do \
             when it cannot go on."),
        sync!(SyncNow "sync_now"(NothingToSay) -> SyncView, Post "/sync/now", Write, "Sync now",
            "Asks the main server now, instead of waiting for the next try. Answers once that is over, \
             or after 10 seconds."),
        sync!(ListConflicts "list_conflicts"(NothingToSay) -> ConflictList, Get "/sync/conflicts", Read,
            "Conflicts",
            "The changes of this computer that are in no budget, because somebody else changed the same \
             thing or because they do not fit any more. Each has what was done here, what was done there, \
             what waits with it, and the choices there are. A person chooses with `settle_conflict`."),
        sync!(SettleConflict "settle_conflict"(SettleConflictInput) -> Settled,
            Post "/sync/conflicts/{conflict}", Write, "Settle a conflict",
            "Keeps `mine`, so that the change is made on top of the budget as it is, with those that wait \
             for it. Or keeps `theirs`, so that it is left out with them. Ask the person first which one \
             they want. What was left out can still be kept later, by its number."),
        sync!(ConnectMain "connect_main"(ConnectMainInput) -> Connected, Put "/sync/main",
            Destructive, "Connect to a main server",
            "Makes this computer a copy of the budget on a main server, with the file that `kanz \
             devices add` wrote there. What only this computer has of the same budget comes into the \
             list of conflicts, and `only_here` counts the choices there. When another budget is here, it is refused \
             with what would happen to that one, and `replace` goes on. The budget that was here is kept \
             in `backups/`."),
        sync!(DisconnectMain "disconnect_main"(DisconnectMainInput) -> Connected,
            Delete "/sync/main", Destructive, "Disconnect from the main server",
            "Lets this computer go on by itself, with the budget as it is here. What is changed on one \
             of the two is not on the other any more."),
    ]
});

/// One of [`SYNC`], by its name.
pub fn syncing(name: &str) -> Option<&'static Syncing> {
    SYNC.iter().find(|one| one.name() == name)
}
