//! The trait through the framework's own schedule, with `schedule:list`, `schedule:run`, and
//! time travel.

use std::sync::atomic::{AtomicUsize, Ordering};

use laravel::foundation::{ApplicationBuilder, StartupError};
use laravel::schedule::{Schedule, Weekday};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::date;
use laravel::time::tz::TimeZone;
use laravel_rust_local_schedule::LocalTimeExt;

static DAILY: AtomicUsize = AtomicUsize::new(0);
static WEEKLY: AtomicUsize = AtomicUsize::new(0);

fn configure(define: impl FnOnce(&mut Schedule) + 'static) -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("CACHE_STORE", "memory")])
        .with_schedule(move |schedule, _| define(schedule))
}

fn application() -> Application {
    configure(|schedule| {
        schedule
            .call(|| async {
                DAILY.fetch_add(1, Ordering::SeqCst);
            })
            .name("daily-report")
            .daily_at_local("07:30", "Europe/Berlin");
        schedule
            .call(|| async {
                WEEKLY.fetch_add(1, Ordering::SeqCst);
            })
            .name("weekly-report")
            .weekly_on_local(Weekday::Monday, "00:30", "Europe/Berlin");
    })
    .create()
}

fn utc(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> Timestamp {
    TimeZone::UTC
        .to_timestamp(date(year, month, day).at(hour, minute, 5, 0))
        .unwrap()
}

/// Run `schedule:run` at `time` and return how many times each task ran.
async fn run_at(app: &Application, time: Timestamp) -> (usize, usize) {
    let (daily, weekly) = (DAILY.load(Ordering::SeqCst), WEEKLY.load(Ordering::SeqCst));
    app.travel_to(time);
    app.command("schedule:run").await.assert_successful();
    (
        DAILY.load(Ordering::SeqCst) - daily,
        WEEKLY.load(Ordering::SeqCst) - weekly,
    )
}

#[laravel::test(app = application)]
async fn tasks_run_at_the_local_time_through_the_scheduler(app: Application) {
    let list = app.command("schedule:list --json").await;
    list.assert_successful()
        .assert_output_contains(r#""expression":"30 5,6 * * *""#)
        .assert_output_contains(r#""expression":"30 22,23 * * *""#);

    // 07:30 in Berlin is 06:30 UTC in winter and 05:30 UTC in summer.
    assert_eq!(run_at(&app, utc(2027, 1, 15, 5, 30)).await, (0, 0));
    assert_eq!(run_at(&app, utc(2027, 1, 15, 6, 30)).await, (1, 0));
    assert_eq!(run_at(&app, utc(2027, 7, 15, 5, 30)).await, (1, 0));
    assert_eq!(run_at(&app, utc(2027, 7, 15, 6, 30)).await, (0, 0));

    // Monday 00:30 in Berlin starts on Sunday in UTC; Tuesday 00:30 doesn't run.
    assert_eq!(run_at(&app, utc(2027, 1, 17, 23, 30)).await, (0, 1));
    assert_eq!(run_at(&app, utc(2027, 1, 18, 23, 30)).await, (0, 0));
    assert_eq!(run_at(&app, utc(2027, 7, 18, 22, 30)).await, (0, 1));
    assert_eq!(run_at(&app, utc(2027, 7, 18, 23, 30)).await, (0, 0));
}

#[test]
fn an_invalid_time_stops_the_application_like_daily_at() {
    let ours = configure(|schedule| {
        schedule
            .command("inspire")
            .daily_at_local("25:00", "Europe/Berlin");
    })
    .try_create();
    let framework = configure(|schedule| {
        schedule.command("inspire").daily_at("25:00");
    })
    .try_create();

    let (Err(StartupError::Schedule(ours)), Err(StartupError::Schedule(framework))) =
        (ours, framework)
    else {
        panic!("both applications should fail to start");
    };
    assert_eq!(ours, framework);
}

#[test]
fn an_invalid_day_of_the_month_stops_the_application_like_monthly_on() {
    let ours = configure(|schedule| {
        schedule
            .command("inspire")
            .monthly_on_local(32, "07:30", "Europe/Berlin");
    })
    .try_create();
    let framework = configure(|schedule| {
        schedule.command("inspire").monthly_on(32, "07:30");
    })
    .try_create();

    let (Err(StartupError::Schedule(ours)), Err(StartupError::Schedule(framework))) =
        (ours, framework)
    else {
        panic!("both applications should fail to start");
    };
    assert_eq!(ours, framework);
}

#[test]
#[should_panic(expected = "laravel-rust-local-schedule: unknown time zone `Europe/Berln`")]
fn an_unknown_time_zone_panics_while_the_schedule_is_defined() {
    let _ = configure(|schedule| {
        schedule
            .command("inspire")
            .daily_at_local("07:30", "Europe/Berln");
    })
    .try_create();
}
