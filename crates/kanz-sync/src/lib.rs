//! A copy of the budget that follows the main server. The design is in `docs/architecture/sync.md`.
//!
//! [`states`] decides, with no input and no output. The connection, the download and the log come with
//! the rest of [#116](https://github.com/timscave/kanz/issues/116).

pub mod states;
