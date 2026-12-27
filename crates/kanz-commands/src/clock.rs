//! What day and what time it is here. The rules never ask: they are told.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

use jiff::civil;
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};
use kanz_core::Date;
use rustix::time::{ClockId, clock_gettime};

/// Seconds since 1970, and the day it is where the budget is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    pub at: i64,
    pub today: Date,
}

impl Now {
    /// For the name of a file: `2026-12-15-1797325920`.
    pub fn name(&self) -> String {
        format!("{}-{}", self.today, self.at)
    }
}

/// The clock of the budget: the computer's, or one that is set, for the sample and for tests.
#[derive(Debug)]
pub struct Clock {
    zone: TimeZone,
    /// Added to the computer's time.
    shift: AtomicI64,
    /// Instead of the computer's time.
    fixed: AtomicI64,
    /// How many seconds more the computer is said to have slept.
    slept: AtomicU64,
}

const NOT_FIXED: i64 = i64::MIN;

fn day(date: civil::Date) -> Date {
    let part = |part: i8| u8::try_from(part).unwrap_or(1);
    Date::new(date.year().into(), part(date.month()), part(date.day())).expect("a date is a date")
}

impl Clock {
    /// The computer's clock.
    pub fn system() -> Self {
        Self::shifted(TimeZone::system(), 0)
    }

    /// The computer's time of day on another day: what `KANZ_TODAY` asks for.
    pub fn on(today: Date) -> Self {
        let zone = TimeZone::system();
        let now = Timestamp::now().to_zoned(zone.clone());
        let days = today.days_since_epoch() - day(now.date()).days_since_epoch();
        Self::shifted(zone, i64::from(days) * 86_400)
    }

    /// Stands still at a moment in a zone, until it is set again.
    pub fn fixed(zone: TimeZone, at: i64) -> Self {
        Self {
            zone,
            shift: AtomicI64::new(0),
            fixed: AtomicI64::new(at),
            slept: AtomicU64::new(0),
        }
    }

    fn shifted(zone: TimeZone, shift: i64) -> Self {
        Self {
            zone,
            shift: AtomicI64::new(shift),
            fixed: AtomicI64::new(NOT_FIXED),
            slept: AtomicU64::new(0),
        }
    }

    /// Sets a clock that stands still to a time on a day.
    pub fn set(&self, date: Date, hour: u8, minute: u8) {
        self.fixed
            .store(self.moment(date, hour, minute), Ordering::Relaxed);
    }

    /// How long the computer has slept since it was started. The clocks that measure how long something
    /// took stand still meanwhile.
    pub fn slept(&self) -> Duration {
        let read = |clock| {
            let time = clock_gettime(clock);
            let part = |part: i64| u64::try_from(part).unwrap_or(0);
            Duration::from_secs(part(time.tv_sec)) + Duration::from_nanos(part(time.tv_nsec))
        };
        let stood_still = read(ClockId::Monotonic);
        read(ClockId::Boottime).saturating_sub(stood_still)
            + Duration::from_secs(self.slept.load(Ordering::Relaxed))
    }

    /// Has a clock that stands still go on as if the computer had slept that long.
    pub fn sleep(&self, seconds: u32) {
        self.slept.fetch_add(seconds.into(), Ordering::Relaxed);
        self.fixed.fetch_add(seconds.into(), Ordering::Relaxed);
    }

    /// A time on a day here, in seconds since 1970.
    pub fn moment(&self, date: Date, hour: u8, minute: u8) -> i64 {
        let part = |part: u8| i8::try_from(part).unwrap_or(0);
        civil::DateTime::new(
            i16::try_from(date.year()).unwrap_or(i16::MAX),
            part(date.month().number()),
            part(date.day()),
            part(hour),
            part(minute),
            0,
            0,
        )
        .and_then(|time| time.to_zoned(self.zone.clone()))
        .map_or(0, |time| time.timestamp().as_second())
    }

    pub fn now(&self) -> Now {
        let fixed = self.fixed.load(Ordering::Relaxed);
        let at = if fixed == NOT_FIXED {
            Timestamp::now().as_second() + self.shift.load(Ordering::Relaxed)
        } else {
            fixed
        };
        Now {
            at,
            today: self.date(at),
        }
    }

    fn here(&self, at: i64) -> Zoned {
        Timestamp::from_second(at)
            .unwrap_or_default()
            .to_zoned(self.zone.clone())
    }

    /// The day of a moment.
    pub fn date(&self, at: i64) -> Date {
        day(self.here(at).date())
    }

    /// "09:12".
    pub fn time(&self, at: i64) -> String {
        let here = self.here(at);
        format!("{:02}:{:02}", here.hour(), here.minute())
    }
}
