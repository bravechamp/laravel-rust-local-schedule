use std::fmt;

use laravel::schedule::Weekday;
use laravel::time::Timestamp;
use laravel::time::civil::{Date, Time};
use laravel::time::tz::TimeZone;

/// A wall-clock time in an IANA time zone, on every day, on some weekdays, or on one day of
/// the month.
///
/// The days are local dates in the time zone, not UTC dates. When the local time doesn't exist
/// on a day (it falls in a daylight-saving gap), the task is due at the same distance after the
/// gap: `02:30` becomes `03:30` when clocks jump from `02:00` to `03:00`. When the local time
/// happens twice (it falls in a daylight-saving fold), the task is due at the first of the two.
///
/// ```
/// use laravel_rust_local_schedule::LocalSchedule;
/// use laravel::time::civil::date;
///
/// let schedule = LocalSchedule::daily("07:30", "Europe/Berlin")?;
///
/// let winter = schedule.due_on(date(2027, 1, 15)).unwrap();
/// let summer = schedule.due_on(date(2027, 7, 15)).unwrap();
///
/// assert_eq!(winter.to_string(), "2027-01-15T06:30:00Z");
/// assert_eq!(summer.to_string(), "2027-07-15T05:30:00Z");
/// # Ok::<(), laravel_rust_local_schedule::Error>(())
/// ```
#[derive(Clone, Debug)]
pub struct LocalSchedule {
    time: Time,
    zone: TimeZone,
    days: Days,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Days {
    Every,
    /// A bit per weekday, Monday first.
    Week(u8),
    Month(i8),
}

impl LocalSchedule {
    /// Every day at a local `HH:MM` time in the named time zone, such as `Europe/Berlin`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidTime`] or [`Error::UnknownTimeZone`].
    pub fn daily(time: &str, zone: &str) -> Result<Self, Error> {
        Self::new(time, zone, Days::Every)
    }

    /// On the given local weekdays, at a local `HH:MM` time in the named time zone.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NoDays`] when `days` is empty, [`Error::InvalidTime`], or
    /// [`Error::UnknownTimeZone`].
    pub fn days(
        days: impl IntoIterator<Item = Weekday>,
        time: &str,
        zone: &str,
    ) -> Result<Self, Error> {
        let mask = days
            .into_iter()
            .fold(0, |mask, day| mask | 1 << day.to_monday_zero_offset());
        if mask == 0 {
            parse_time(time)?;
            return Err(Error::NoDays);
        }
        Self::new(time, zone, Days::Week(mask))
    }

    /// On one local day of the month, from 1 to 31, at a local `HH:MM` time in the named time
    /// zone.
    ///
    /// Months without that day are skipped, as in cron: day `31` runs seven times a year.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidDayOfMonth`] for a day outside 1 to 31, [`Error::InvalidTime`],
    /// or [`Error::UnknownTimeZone`].
    pub fn monthly(day: u8, time: &str, zone: &str) -> Result<Self, Error> {
        parse_time(time)?;
        match i8::try_from(day) {
            Ok(day @ 1..=31) => Self::new(time, zone, Days::Month(day)),
            _ => Err(Error::InvalidDayOfMonth(day)),
        }
    }

    fn new(time: &str, zone: &str, days: Days) -> Result<Self, Error> {
        let time = parse_time(time)?;
        let zone = TimeZone::get(zone).map_err(|source| Error::UnknownTimeZone {
            name: zone.to_owned(),
            source,
        })?;
        Ok(Self { time, zone, days })
    }

    /// The instant the task is due on a local date, or `None` when the schedule skips that date.
    pub fn due_on(&self, date: Date) -> Option<Timestamp> {
        let runs = match self.days {
            Days::Every => true,
            Days::Week(mask) => mask >> date.weekday().to_monday_zero_offset() & 1 == 1,
            Days::Month(day) => date.day() == day,
        };
        if !runs {
            return None;
        }
        self.zone.to_timestamp(date.to_datetime(self.time)).ok()
    }

    /// The UTC minutes this schedule may be due at between two instants, inclusive of the local
    /// dates they fall on.
    ///
    /// The plan's cron expression lists every UTC hour and minute the local time maps to on any
    /// day in the range, whatever the days of the schedule, so the scheduler checks the task on
    /// every candidate minute and [`Plan::is_due`] picks the right one.
    #[must_use]
    pub fn plan(&self, from: Timestamp, until: Timestamp) -> Plan {
        let mut plan = Plan {
            schedule: self.clone(),
            hours: 0,
            minutes: 0,
        };
        let mut date = self.zone.to_datetime(from).date();
        let last = self.zone.to_datetime(until).date();
        loop {
            if let Ok(due) = self.zone.to_timestamp(date.to_datetime(self.time)) {
                let utc = TimeZone::UTC.to_datetime(due);
                plan.hours |= 1 << utc.hour();
                plan.minutes |= 1 << utc.minute();
            }
            match date.tomorrow() {
                Ok(next) if date < last => date = next,
                _ => break,
            }
        }
        plan
    }
}

/// A [`LocalSchedule`] turned into UTC cron candidates for a range of dates, with the exact
/// check that picks the one due candidate.
#[derive(Clone, Debug)]
pub struct Plan {
    schedule: LocalSchedule,
    /// A bit per UTC hour.
    hours: u32,
    /// A bit per UTC minute.
    minutes: u64,
}

impl Plan {
    /// The five-field UTC cron expression, such as `30 5,6 * * *` for `07:30` in `Europe/Berlin`.
    ///
    /// The day fields are always `*`, because a local date can start on the previous UTC day.
    #[must_use]
    pub fn expression(&self) -> String {
        format!("{} {} * * *", bits(self.minutes), bits(self.hours.into()))
    }

    /// Whether a check at `now` belongs to the schedule's due instant.
    ///
    /// The check counts as a check of the latest candidate minute at or before `now`, and it
    /// passes when that minute is the due instant of a local date the schedule runs on. A check
    /// made late, because the scheduler was busy, still passes until the next candidate minute.
    #[must_use]
    pub fn is_due(&self, now: Timestamp) -> bool {
        let Some(minute) = self.latest_candidate(now) else {
            return false;
        };
        // A time in a daylight-saving gap can move past midnight onto the next local date.
        let date = self.schedule.zone.to_datetime(minute).date();
        [Some(date), date.yesterday().ok()]
            .into_iter()
            .flatten()
            .any(|date| self.schedule.due_on(date) == Some(minute))
    }

    fn latest_candidate(&self, now: Timestamp) -> Option<Timestamp> {
        const DAY: i64 = 86_400;
        let fires = |minute: &i64| {
            self.hours >> (minute / 60) & 1 == 1 && self.minutes >> (minute % 60) & 1 == 1
        };
        let second = now.as_second();
        let day = second.div_euclid(DAY);
        let today = (0..=second.rem_euclid(DAY) / 60).rev().find(fires);
        let (day, minute) = match today {
            Some(minute) => (day, minute),
            None => (day - 1, (0..DAY / 60).rev().find(fires)?),
        };
        Timestamp::from_second(day * DAY + minute * 60).ok()
    }
}

fn bits(set: u64) -> String {
    (0..64)
        .filter(|bit| set >> bit & 1 == 1)
        .map(|bit: u32| bit.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// Parse `HH:MM` the way the framework's `daily_at` does, so both accept the same times.
fn parse_time(value: &str) -> Result<Time, Error> {
    let invalid = || Error::InvalidTime(value.to_owned());
    let (hour, minute) = value.split_once(':').ok_or_else(invalid)?;
    let hour = hour.parse::<i8>().map_err(|_| invalid())?;
    let minute = minute.parse::<i8>().map_err(|_| invalid())?;
    Time::new(hour, minute, 0, 0).map_err(|_| invalid())
}

/// Why a [`LocalSchedule`] can't be built.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The time isn't a valid `HH:MM` time.
    InvalidTime(String),
    /// The time zone database has no zone with this name.
    UnknownTimeZone {
        /// The name that was given.
        name: String,
        /// Why the lookup failed.
        source: laravel::time::Error,
    },
    /// The day of the month isn't between 1 and 31.
    InvalidDayOfMonth(u8),
    /// No weekdays were given.
    NoDays,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTime(time) => write!(f, "invalid time `{time}`; expected `HH:MM`"),
            Self::UnknownTimeZone { name, source } => {
                write!(f, "unknown time zone `{name}`: {source}")
            }
            Self::InvalidDayOfMonth(day) => {
                write!(f, "invalid day of the month `{day}`; expected 1 to 31")
            }
            Self::NoDays => f.write_str("a local schedule needs at least one weekday"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::UnknownTimeZone { source, .. } => Some(source),
            _ => None,
        }
    }
}
