//! The MCP server. It calls the HTTP API and never opens the budget itself.
//!
//! The tools are made from the registry and from what can be done to the file and the connected apps,
//! so an assistant has every operation the app has, under the same name and with the same answer. An
//! operation without a tool says why in its definition.

use std::sync::Arc;

use kanz_api::client::Client;
use kanz_ops::Problem;
use rmcp::ServiceExt;

mod assistant;
mod prompts;
mod resources;
mod tools;

pub use assistant::Assistant;
pub use tools::tools;

/// How the server of the budget is reached. Asked before each call, because the app may have been
/// closed or opened since the last one.
pub trait Reach: Send + Sync + 'static {
    fn client(&self) -> Result<Client, Problem>;
}

/// Answers an assistant over the standard input and output, until it leaves.
pub fn serve(reach: Arc<dyn Reach>) -> std::io::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let served = runtime.block_on(async {
        let running = Assistant::new(reach)
            .serve(rmcp::transport::io::stdio_pipes())
            .await
            .map_err(std::io::Error::other)?;
        running.waiting().await.map_err(std::io::Error::other)?;
        Ok(())
    });
    // Reading the standard input cannot be interrupted: the process ends without it.
    runtime.shutdown_background();
    served
}
