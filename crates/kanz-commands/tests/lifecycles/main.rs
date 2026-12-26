//! Random walks over the lifecycles of the reference (`docs/reference/flows.js`), and one over every
//! operation. After each step the books add up, a client that followed holds the same budget, and
//! what was done can be taken back and put back exactly.
//!
//! `PROPTEST_CASES` sets how many walks each test makes.

mod change;
#[path = "../common/mod.rs"]
mod common;
mod diagram;
mod everything;
mod goal;
mod inputs;
mod later;
mod loan;
#[path = "../../../kanz-store/tests/common/mod.rs"]
mod rebuilt;
mod reconcile;
mod transaction;
mod world;
