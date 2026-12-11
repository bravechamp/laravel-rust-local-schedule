//! Run [Laravel Rust](https://crates.io/crates/laravel-rust) scheduled tasks at local wall-clock
//! times, such as `07:30` in `Europe/Berlin` all year, across daylight-saving changes.
//!
//! The framework's scheduler reads every cron expression in UTC. [`LocalTimeExt`] adds methods
//! to [`Task`] that set a UTC cron expression listing every UTC minute the local time can fall
//! on, and add a [`when`](Task::when) predicate that lets only the right one through:
//!
//! ```
//! use laravel::schedule::Weekday;
//! use laravel_rust_local_schedule::LocalTimeExt;
//!
//! laravel::Application::configure().with_schedule(|schedule, _| {
//!     schedule.command("inspire").daily_at_local("07:30", "Europe/Berlin");
//!     schedule.command("inspire").weekly_on_local(Weekday::Monday, "00:30", "Europe/Berlin");
//! });
//! ```
//!
//! [`LocalSchedule`] and [`Plan`] hold the time math as pure functions of explicit instants, so
//! you may check when a schedule runs without the scheduler.

mod local;

use laravel::schedule::{Task, Weekday};
use laravel::time::{Timestamp, ToSpan};

pub use local::{Error, LocalSchedule, Plan};

/// Schedule a [`Task`] at a local time in an IANA time zone.
///
/// Each method replaces the task's cron expression with UTC candidates and adds a `when`
/// predicate, so chain it instead of the framework's frequency methods, and don't chain those
/// afterwards: a later `daily_at` or `weekdays` changes the cron expression in UTC.
///
/// An invalid time, or an invalid day of the month, stops the application from starting with
/// the same error the framework reports for `daily_at` or `monthly_on`. An unknown time zone, or
/// an empty list of weekdays, panics while the schedule is defined, because the framework has no
/// public way for an extension to mark a task invalid.
pub trait LocalTimeExt {
    /// Run every day at a local `HH:MM` time in the named time zone.
    ///
    /// ```
    /// use laravel_rust_local_schedule::LocalTimeExt;
    ///
    /// laravel::Application::configure().with_schedule(|schedule, _| {
    ///     schedule.command("inspire").daily_at_local("07:30", "Europe/Berlin");
    /// });
    /// ```
    fn daily_at_local(&mut self, time: impl AsRef<str>, zone: impl AsRef<str>) -> &mut Self;

    /// Run on the given local weekdays at a local `HH:MM` time in the named time zone.
    ///
    /// ```
    /// use laravel::schedule::Weekday::{Friday, Monday, Thursday, Tuesday, Wednesday};
    /// use laravel_rust_local_schedule::LocalTimeExt;
    ///
    /// laravel::Application::configure().with_schedule(|schedule, _| {
    ///     schedule
    ///         .command("inspire")
    ///         .days_at_local([Monday, Tuesday, Wednesday, Thursday, Friday], "07:30", "Europe/Berlin");
    /// });
    /// ```
    fn days_at_local(
        &mut self,
        days: impl IntoIterator<Item = Weekday>,
        time: impl AsRef<str>,
        zone: impl AsRef<str>,
    ) -> &mut Self;

    /// Run once a week on a local weekday at a local `HH:MM` time in the named time zone.
    fn weekly_on_local(
        &mut self,
        day: Weekday,
        time: impl AsRef<str>,
        zone: impl AsRef<str>,
    ) -> &mut Self {
        self.days_at_local([day], time, zone)
    }

    /// Run monthly on a local day from 1 to 31 at a local `HH:MM` time in the named time zone.
    ///
    /// Months without that day are skipped, as with the framework's `monthly_on`.
    fn monthly_on_local(
        &mut self,
        day: u8,
        time: impl AsRef<str>,
        zone: impl AsRef<str>,
    ) -> &mut Self;

    /// Run on a [`LocalSchedule`] you built, for example to handle its errors yourself.
    ///
    /// The cron candidates cover the local dates from yesterday to two years from now, by the
    /// system clock. Each `schedule:run` defines the schedule again, so the range moves along.
    fn local_schedule(&mut self, schedule: &LocalSchedule) -> &mut Self;
}

impl LocalTimeExt for Task {
    fn daily_at_local(&mut self, time: impl AsRef<str>, zone: impl AsRef<str>) -> &mut Self {
        let time = time.as_ref();
        match LocalSchedule::daily(time, zone.as_ref()) {
            Ok(schedule) => self.local_schedule(&schedule),
            Err(error) => reject(self, &error, time),
        }
    }

    fn days_at_local(
        &mut self,
        days: impl IntoIterator<Item = Weekday>,
        time: impl AsRef<str>,
        zone: impl AsRef<str>,
    ) -> &mut Self {
        let time = time.as_ref();
        match LocalSchedule::days(days, time, zone.as_ref()) {
            Ok(schedule) => self.local_schedule(&schedule),
            Err(error) => reject(self, &error, time),
        }
    }

    fn monthly_on_local(
        &mut self,
        day: u8,
        time: impl AsRef<str>,
        zone: impl AsRef<str>,
    ) -> &mut Self {
        let time = time.as_ref();
        match LocalSchedule::monthly(day, time, zone.as_ref()) {
            Ok(schedule) => self.local_schedule(&schedule),
            Err(error) => reject(self, &error, time),
        }
    }

    fn local_schedule(&mut self, schedule: &LocalSchedule) -> &mut Self {
        // The range only decides which UTC minutes the cron expression lists; `is_due` reads
        // the application's clock, which tests may move.
        let now = Timestamp::now();
        let plan = schedule.plan(
            now.checked_sub(24.hours()).unwrap_or(now),
            now.checked_add(17_544.hours()).unwrap_or(now),
        );
        self.cron(plan.expression())
            .when(move || std::future::ready(plan.is_due(laravel::now().timestamp())))
    }
}

/// Stop the application from starting: through the framework's own validation for the errors
/// it has a method for, and with a panic for the others.
fn reject<'t>(task: &'t mut Task, error: &Error, time: &str) -> &'t mut Task {
    match *error {
        Error::InvalidTime(_) => task.at(time),
        Error::InvalidDayOfMonth(day) => task.monthly_on(day, time),
        _ => panic!("laravel-rust-local-schedule: {error}"),
    }
}
