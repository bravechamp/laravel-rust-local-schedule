# laravel-rust-local-schedule

Run [Laravel Rust](https://crates.io/crates/laravel-rust) scheduled tasks at a local wall-clock
time in an IANA time zone, such as 07:30 in `Europe/Berlin` all year, including on the days the
clocks change.

The framework's scheduler reads every cron expression in UTC, so `daily_at("06:30")` runs at
07:30 in Berlin in winter and at 08:30 in summer. Scheduling both UTC hours and checking the
local hour in a `when` predicate fixes the ordinary days, but skips the run on the spring
change when the time falls in the skipped hour, and runs twice on the autumn change when it
falls in the repeated hour. This crate handles both.

## Install

```toml
[dependencies]
laravel-rust = "0.3"
laravel-rust-local-schedule = "0.1"
```

## Usage

Import the `LocalTimeExt` trait and chain one of its methods on a task instead of a framework
frequency method. Times are `HH:MM`; zones are IANA names.

```rust
use laravel::schedule::{self, Schedule, Weekday};
use laravel_rust_local_schedule::LocalTimeExt;

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    // Every day at 07:30 Berlin time.
    schedule.command("reports:send").daily_at_local("07:30", "Europe/Berlin");

    // Monday to Friday at 07:30 Berlin time.
    use Weekday::{Friday, Monday, Thursday, Tuesday, Wednesday};
    schedule
        .command("reports:send")
        .days_at_local([Monday, Tuesday, Wednesday, Thursday, Friday], "07:30", "Europe/Berlin");

    // Every Monday at 00:30 Berlin time, which is Sunday evening in UTC.
    schedule
        .command("reports:weekly")
        .weekly_on_local(Weekday::Monday, "00:30", "Europe/Berlin");

    // On the first of each month at 06:00 New York time.
    schedule.command("invoices:send").monthly_on_local(1, "06:00", "America/New_York");
}
```

To handle invalid input yourself, build a `LocalSchedule` and pass it to `local_schedule`:

```rust
use laravel_rust_local_schedule::{LocalSchedule, LocalTimeExt};

let zone = std::env::var("REPORT_TIME_ZONE").unwrap_or_else(|_| "UTC".to_owned());
match LocalSchedule::daily("07:30", &zone) {
    Ok(local) => {
        schedule.command("reports:send").local_schedule(&local);
    }
    Err(error) => eprintln!("reports are not scheduled: {error}"),
}
```

`LocalSchedule::due_on(date)` returns the UTC instant a schedule is due on a local date, and
`LocalSchedule::plan(from, until)` returns the cron expression and the exact check
(`Plan::is_due(now)`) for a range of dates, so you may test a schedule with explicit instants:

```rust
use laravel::time::civil::date;
use laravel_rust_local_schedule::LocalSchedule;

let schedule = LocalSchedule::daily("02:30", "Europe/Berlin")?;

// 02:30 doesn't exist on 2027-03-28 in Berlin; the run moves to 03:30 CEST.
assert_eq!(schedule.due_on(date(2027, 3, 28)).unwrap().to_string(), "2027-03-28T01:30:00Z");
// 02:30 happens twice on 2027-10-31; the run is at the first, 02:30 CEST.
assert_eq!(schedule.due_on(date(2027, 10, 31)).unwrap().to_string(), "2027-10-31T00:30:00Z");
```

## How it works

Each method does two things to the task:

1. It sets the task's cron expression to every UTC hour and minute the local time falls on
   between yesterday and two years from now, with `*` day fields. For 07:30 in `Europe/Berlin`
   that is `30 5,6 * * *`.
2. It adds a `when` predicate that reads `laravel::now()` and lets the task run only when the
   latest of those UTC minutes at or before now is the local due instant, on a local date the
   schedule includes.

Weekdays and days of the month are local dates, checked in the predicate, so a time just after
local midnight runs on the right day even though it starts on the previous UTC day.

## Behaviour notes

- **Spring gap.** A time that doesn't exist on a day runs once, the length of the gap later:
  02:30 becomes 03:30 when clocks jump from 02:00 to 03:00.
- **Autumn fold.** A time that happens twice on a day runs once, at the first occurrence.
- **Day 29 to 31.** `monthly_on_local` skips months without that day, as the framework's
  `monthly_on` and cron do. Day 31 runs seven times a year.
- **Late checks.** The predicate counts a check as a check of the latest candidate minute
  before it, so a check made late, for example behind a `blocking` task, still passes until the
  next candidate minute: one hour later for 07:30 Berlin, thirty minutes for zones with a
  thirty-minute shift such as `Australia/Lord_Howe`, and a day for zones without daylight
  saving. A check delayed past the next candidate minute counts as a check of that minute: it
  misses the run, or, when an earlier candidate's check is delayed past the due instant, the
  task runs twice that day. In zones with whole-hour shifts that takes a delay of an hour.
- **Uneven offsets.** Zones such as `Asia/Kolkata` (UTC+05:30), `Asia/Kathmandu` (UTC+05:45)
  and `Australia/Lord_Howe` work. When the candidates differ in both hour and minute, the cron
  expression is a superset (`0,30 20,21 * * *` for 07:30 on Lord Howe Island) and the predicate
  picks the one due minute.
- **Time zone data.** Zones come from the time zone database the framework's date library uses:
  the system's `/usr/share/zoneinfo` on Unix, otherwise a copy bundled into the binary. Each
  `schedule:run` is a new process that defines the schedule again, so the candidates follow the
  current date and an updated database at the next run.
- **Invalid input.** An invalid time or day of the month stops the application from starting,
  with the same error the framework reports for `daily_at` or `monthly_on`. An unknown time
  zone or an empty list of weekdays panics while the schedule is defined, because the framework
  has no public way for an extension to mark a task invalid.

## Limits

- `schedule:list` shows the UTC candidate expression and a "next due" time computed from it in
  UTC, ignoring the predicate. For 07:30 Berlin it may list the 05:30 UTC candidate on a winter
  day. The crate doesn't rename tasks to show the local time, because a task's name is also its
  description and the key of its overlap and single-runner locks.
- Don't chain a framework frequency method (`daily_at`, `weekdays`, `days`, `between`, …) after
  one of these methods: it changes the cron expression or adds a UTC window. Other options, such
  as `without_overlapping`, `on_one_runner`, `environments` and further `when` predicates,
  combine as usual.
- Sub-minute frequencies (`every_ten_seconds` and others) aren't supported with local times.

## Compatibility

| laravel-rust-local-schedule | laravel-rust |
|-----------------------------|--------------|
| 0.1                         | 0.3          |

The minimum supported Rust version is 1.99, the same as laravel-rust 0.3.

## License

MIT. See [LICENSE](LICENSE).
