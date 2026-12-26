//! The main server whose place this machine took hears that it did (R41 in `docs/architecture/sync.md`).
//! It may be off for months, and come back with a budget that nobody follows any more.

use std::sync::Arc;
use std::time::Duration;

use kanz_commands::{Commands, Heard, Hello, ToTell};
use kanz_ops::Problem;
use tokio::sync::{mpsc, watch};
use tokio::time::sleep;

use crate::Server;
use crate::around::Around;
use crate::client::{Says, Trouble};
use crate::follower::{LOOK, Order, client, is_true};
use crate::view::OldIs;

/// Tells it for as long as there is one, in any role. It ends with the server.
pub(crate) async fn tells<S: Server>(
    server: S,
    orders: mpsc::WeakSender<Order>,
    mut stopped: watch::Receiver<bool>,
) {
    let every = server.around().tells_every();
    let (mut was_raised, mut refused) = (false, false);
    loop {
        // What it says to those who look, and how long until it is asked again.
        let (says, wait) = match tell(&server).await {
            Ok(None) => (Some(None), None),
            // It is told of the new count at once. Not again and again: something that answers what it is
            // asked would have the count go up for ever.
            Ok(Some((_, Heard::Raised))) => {
                server.changed_its_role();
                let wait = if was_raised { every } else { Duration::ZERO };
                (Some(None), Some(wait))
            }
            Ok(Some((_, Heard::Stopped))) => {
                server.changed_its_role();
                (Some(None), Some(Duration::ZERO))
            }
            Ok(Some((_, Heard::Knows | Heard::Elsewhere))) => (Some(None), Some(Duration::ZERO)),
            Ok(Some((told, Heard::Two))) => {
                let address = told.old.main.address;
                (Some(Some(OldIs::OneToo(address))), Some(every))
            }
            Ok(Some((told, Heard::Refuses))) => {
                let address = told.old.main.address;
                (Some(Some(OldIs::Refuses(address))), Some(every))
            }
            // One that refused and is silent now was turned off, as the person was asked to.
            Ok(Some((_, Heard::NotYet))) => (refused.then_some(None), Some(every)),
            // The budget cannot be opened now. The server tries it again.
            Err(_) => (None, Some(LOOK)),
        };
        was_raised = wait == Some(Duration::ZERO);
        if let Some(says) = &says {
            refused = matches!(says, Some(OldIs::Refuses(_)));
        }
        if let Some((says, orders)) = Option::zip(says, orders.upgrade()) {
            let _ = orders.send(Order::OldIs(says)).await;
        }
        let Some(wait) = wait else { return };
        tokio::select! {
            biased;
            () = is_true(&mut stopped) => return,
            () = sleep(wait) => {}
        }
    }
}

/// Tells it once. Nothing when there is nobody to tell.
async fn tell<S: Server>(server: &S) -> Result<Option<(ToTell, Heard)>, Problem> {
    let Some(told) = server.run(Commands::whom_to_tell).await? else {
        return Ok(None);
    };
    let hello = match asks(server.around(), &told).await {
        Ok(hello) => hello,
        Err(trouble) => return Ok(Some((told, of_none(trouble)))),
    };
    let about = told.clone();
    let said = move |commands: &Commands| commands.old_main_said(&about, &hello);
    Ok(Some((told, server.run(said).await?)))
}

/// What it means when it did not say hello.
pub(crate) fn of_none(trouble: Trouble) -> Heard {
    match trouble {
        Trouble::Unauthorized => Heard::Refuses,
        // It hears of the count before it looks at its disk, and says so once there is room.
        Trouble::Full | Trouble::Replaced | Trouble::Silent => Heard::NotYet,
    }
}

/// Says hello to it with the count here, which it keeps.
pub(crate) async fn asks(around: Arc<dyn Around>, told: &ToTell) -> Result<Hello, Trouble> {
    let says = Says {
        budget: Some((told.budget.clone(), told.count)),
        ..Says::default()
    };
    client(around, &told.old.main)?
        .hello(&says, None, None)
        .await
}
