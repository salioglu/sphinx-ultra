//! The local time Sphinx's own rules ask for, behind a clock a test
//! replaces.

use chrono::{DateTime, FixedOffset, Local};

/// What tells the local time: Python's `datetime.now().astimezone()`.
pub(crate) trait Clock: Send + Sync {
    fn now(&self) -> DateTime<FixedOffset>;
}

/// The machine's clock and time zone. Nothing else in this crate reads the
/// local time.
pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<FixedOffset> {
        Local::now().fixed_offset()
    }
}

/// A clock that stands still.
#[cfg(test)]
pub(crate) struct FixedClock(pub(crate) DateTime<FixedOffset>);

#[cfg(test)]
impl Clock for FixedClock {
    fn now(&self) -> DateTime<FixedOffset> {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_clock_returns_its_date() {
        let date = DateTime::parse_from_rfc3339("2030-06-15T12:00:00+02:00").unwrap();
        let now = FixedClock(date).now();
        assert_eq!(now, date);
        assert_eq!(now.offset(), date.offset());
    }

    /// The wiring alone: the clock has the machine's time zone.
    #[test]
    fn system_clock_is_local_time() {
        assert_eq!(SystemClock.now().offset(), Local::now().offset());
    }
}
