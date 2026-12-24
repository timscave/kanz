//! `kanz mcp`: the assistant's way in. It has a token of its own, so that it has limits and can be
//! cut off, and it starts a server when the app is closed.

use std::sync::Arc;

use kanz_api::client::Client;
use kanz_commands::admin::{ADMIN, ASSISTANT_FILE};
use kanz_mcp::Reach;
use kanz_ops::{Code, Problem};
use serde_json::{Map, Value};

use crate::place::Place;
use crate::reach::server_or_start;
use crate::stop::{Stop, failed};

struct Here(Place);

impl Here {
    fn token(&self) -> Option<String> {
        let file = std::fs::read_to_string(self.0.folder().join(ASSISTANT_FILE)).ok()?;
        let kept: Value = serde_json::from_str(&file).ok()?;
        kept["token"].as_str().map(str::to_owned)
    }
}

impl Reach for Here {
    fn client(&self) -> Result<Client, Problem> {
        let address = server_or_start(&self.0)?;
        if self.token().is_none() {
            // The first time. Once it was revoked the file is still there, and this does not make
            // another: only the owner lets it in again.
            let connect = ADMIN
                .iter()
                .find(|one| one.definition.name == "connect_assistant")
                .ok_or_else(|| Problem::new(Code::Internal, "It cannot be connected."))?;
            Client::new(address.url.clone(), address.token, "mcp")
                .run(&connect.definition, Map::new())?;
        }
        let token = self.token().ok_or_else(|| {
            Problem::new(Code::Internal, "The token of the assistant cannot be read.")
                .next("Make it again with kanz connections assistant.")
        })?;
        Ok(Client::new(address.url, token, "mcp"))
    }
}

pub(crate) fn serve(place: Place) -> Result<(), Stop> {
    kanz_mcp::serve(Arc::new(Here(place)))
        .map_err(|error| failed("The assistant was cut off", error).into())
}
