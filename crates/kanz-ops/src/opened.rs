//! Which budget file an answer is of and a write is for, as `Kanz-Opened` has it:
//! `<history>-<random>`. The first part stays for as long as the numbers of the records mean the
//! same, and the second is another text each time a file is served (R50).

use crate::{Code, Problem};

/// The header, on every answer and on a write.
pub const OPENED: &str = "kanz-opened";

/// The history that an opening is of. Two of one history give a number to the same record.
pub fn history(opened: &str) -> &str {
    opened
        .split_once('-')
        .map_or(opened, |(history, _)| history)
}

/// The refusal of a write that was made for another history: its numbers may stand for other records
/// by now (R49). The page says it too, of a write that it does not even send.
pub fn replaced() -> Problem {
    Problem::new(
        Code::Stale,
        "The budget was replaced by another one in the meantime.",
    )
    .next(
        "Look at it again, then make the change again. A number may stand for something else now.",
    )
}
