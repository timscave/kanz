//! Those who came to the network address without the token of a device: how long each waits for its
//! refusal, and the lines about them in the admin log.
//!
//! Only a refusal waits. A good token is looked up first and let in at once, so nobody can slow a
//! device down by trying wrong ones, also not from its own address.

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

/// An address may be wrong this often without a wait: a device that was revoked learns it at once.
const AT_ONCE: u32 = 3;
const FIRST: Duration = Duration::from_millis(250);
/// Less than the 3 seconds after which a copy takes the main server for gone.
const LONGEST: Duration = Duration::from_secs(2);
/// An address that did nothing wrong for this long starts again.
const FORGOTTEN: Duration = Duration::from_secs(600);
/// The most addresses that are known at once. With more, all the others wait the longest.
const KNOWN: usize = 1024;
/// One line at most in this time, however many there are: the log has other things to show.
const DAY: Duration = Duration::from_secs(24 * 3600);

struct Tried {
    times: u32,
    last: Instant,
}

/// What the admin log gets a line about, now and then.
#[derive(Default)]
struct Told {
    /// Those that the log does not have yet, and where the last one was from.
    untold: Option<(u64, IpAddr)>,
    last: Option<Instant>,
}

impl Told {
    fn note(&mut self, from: IpAddr) {
        let before = self.untold.map_or(0, |(count, _)| count);
        self.untold = Some((before.saturating_add(1), from));
    }

    /// Those that a line is due about. The first comes at once, and the next has all of the day after
    /// it.
    fn due(&mut self, now: Instant) -> Option<(u64, IpAddr)> {
        let is_soon = |last: &Instant| now.duration_since(*last) < DAY;
        if self.last.as_ref().is_some_and(is_soon) {
            return None;
        }
        let due = self.untold.take()?;
        self.last = Some(now);
        Some(due)
    }
}

#[derive(Default)]
pub(crate) struct Tries {
    known: HashMap<IpAddr, Tried>,
    wrong: Told,
    /// Those from an address that is on no private network.
    outside: Told,
}

/// How long the refusal waits when it is an address's nth.
fn wait(times: u32) -> Duration {
    match times.checked_sub(AT_ONCE + 1) {
        None => Duration::ZERO,
        Some(more) => FIRST.saturating_mul(1 << more.min(8)).min(LONGEST),
    }
}

impl Tries {
    /// Notes one, and says how long its answer waits.
    pub(crate) fn wrong(&mut self, from: IpAddr, now: Instant) -> Duration {
        self.wrong.note(from);
        self.slow(from, now)
    }

    /// The same for one that nobody could look at. It may be a device, so the log gets no line.
    pub(crate) fn slow(&mut self, from: IpAddr, now: Instant) -> Duration {
        let is_over = |tried: &Tried| now.duration_since(tried.last) >= FORGOTTEN;
        if self.known.len() >= KNOWN && !self.known.contains_key(&from) {
            self.known.retain(|_, tried| !is_over(tried));
            if self.known.len() >= KNOWN {
                return LONGEST;
            }
        }
        let tried = self.known.entry(from).or_insert(Tried {
            times: 0,
            last: now,
        });
        if is_over(tried) {
            tried.times = 0;
        }
        tried.times = tried.times.saturating_add(1);
        tried.last = now;
        wait(tried.times)
    }

    /// Notes one that came from outside the private networks. It got no answer.
    pub(crate) fn outside(&mut self, from: IpAddr) {
        self.outside.note(from);
    }

    /// The lines that are due.
    pub(crate) fn lines(&mut self, now: Instant) -> Vec<String> {
        let wrong = self.wrong.due(now).map(|(count, from)| match count {
            1 => format!("refused a request without the token of a device, from {from}"),
            many => format!(
                "refused {many} requests without the token of a device, the last from {from}"
            ),
        });
        let outside = self.outside.due(now).map(|(count, from)| {
            let who = match count {
                1 => format!("a connection from {from}"),
                many => format!("{many} connections, the last from {from}"),
            };
            format!(
                "closed {who}, which is not on a private network. The port may be open to the \
                 internet: look at the router"
            )
        });
        wrong.into_iter().chain(outside).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(number: u32) -> IpAddr {
        IpAddr::from((0x0a00_0000 + number).to_be_bytes())
    }

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn an_address_waits_longer_each_time_and_never_as_long_as_a_copy() {
        let mut tries = Tries::default();
        let now = Instant::now();
        let mut waits = |from| tries.wrong(from, now).as_millis();
        let first: Vec<_> = (0..9).map(|_| waits(address(1))).collect();
        assert_eq!(first, [0, 0, 0, 250, 500, 1000, 2000, 2000, 2000]);
        assert_eq!(waits(address(2)), 0, "it is slowed for nobody else");
        for _ in 0..1000 {
            assert_eq!(waits(address(1)), 2000);
        }
        assert_eq!(tries.wrong(address(1), now + FORGOTTEN), Duration::ZERO);
    }

    #[test]
    fn one_that_nobody_could_look_at_waits_and_is_in_no_line() {
        let mut tries = Tries::default();
        let now = Instant::now();
        let first: Vec<_> = (0..5).map(|_| tries.slow(address(1), now)).collect();
        assert_eq!(first[3..], [FIRST, FIRST * 2]);
        assert_eq!(tries.lines(now), Vec::<String>::new());
    }

    #[test]
    fn another_address_each_time_does_not_help_and_takes_no_room() {
        let mut tries = Tries::default();
        let now = Instant::now();
        for number in 0..100_000 {
            let waits = tries.wrong(address(number), now);
            let is_new = usize::try_from(number).unwrap() < KNOWN;
            assert_eq!(waits, if is_new { Duration::ZERO } else { LONGEST });
        }
        assert_eq!(tries.known.len(), KNOWN);
        assert_eq!(
            tries.wrong(address(200_000), now + FORGOTTEN),
            Duration::ZERO
        );
        assert_eq!(tries.known.len(), 1);
    }

    #[test]
    fn the_log_gets_one_line_a_day_with_all_of_them() {
        let mut tries = Tries::default();
        let start = Instant::now();
        let minute = |number: u32| start + SECOND * 60 * number;
        assert_eq!(tries.lines(start), Vec::<String>::new());
        let mut lines = Vec::new();
        // One a minute for two days and a half, from two addresses.
        for number in 0..3600 {
            tries.wrong(address(number % 2), minute(number));
            lines.extend(tries.lines(minute(number)));
        }
        let of_a_day =
            "refused 1440 requests without the token of a device, the last from 10.0.0.0";
        assert_eq!(
            lines,
            [
                "refused a request without the token of a device, from 10.0.0.0",
                of_a_day,
                of_a_day,
            ]
        );
        // What came after the last line is told too, when nobody comes any more.
        assert!(tries.lines(minute(3600)).is_empty());
        let rest = tries.lines(minute(3 * 1440));
        assert_eq!(rest.len(), 1);
        assert!(rest[0].starts_with("refused 719 requests"), "{rest:?}");
        assert!(tries.lines(minute(9 * 1440)).is_empty());
    }

    #[test]
    fn those_from_outside_have_a_line_of_their_own() {
        let mut tries = Tries::default();
        let start = Instant::now();
        let from: IpAddr = "203.0.113.5".parse().unwrap();
        // The log had its line about wrong tokens today.
        tries.wrong(address(1), start);
        assert_eq!(tries.lines(start).len(), 1);
        let mut lines = Vec::new();
        for _ in 0..10_000 {
            tries.outside(from);
            lines.extend(tries.lines(start + SECOND));
        }
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].starts_with("closed a connection from 203.0.113.5, which is not"),
            "{lines:?}"
        );
        assert!(lines[0].contains("open to the internet"), "{lines:?}");
        let next = tries.lines(start + DAY + SECOND);
        assert!(
            next[0].starts_with("closed 9999 connections, the last from 203.0.113.5"),
            "{next:?}"
        );
        assert_eq!(next.len(), 1);
    }
}
