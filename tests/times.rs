//! The time math, checked by simulating the scheduler minute by minute with explicit instants.

use laravel::schedule::Weekday;
use laravel::time::civil::{Date, DateTime, date};
use laravel::time::tz::TimeZone;
use laravel::time::{Timestamp, ToSpan};
use laravel_rust_local_schedule::{Error, LocalSchedule, Plan};

/// The instant of a UTC date and time.
fn utc(date: Date, hour: i8, minute: i8, second: i8) -> Timestamp {
    TimeZone::UTC
        .to_timestamp(date.at(hour, minute, second, 0))
        .unwrap()
}

/// The UTC minutes from `from` until `until` (exclusive) that the plan's cron expression
/// matches and whose check, made `delay` after the minute starts, passes.
fn runs(
    plan: &Plan,
    from: Timestamp,
    until: Timestamp,
    delay: laravel::time::Span,
) -> Vec<Timestamp> {
    let expression = plan.expression();
    let fields: Vec<&str> = expression.split(' ').collect();
    assert_eq!(fields[2..], ["*", "*", "*"], "{expression}");
    let list = |field: &str| {
        field
            .split(',')
            .map(|n| n.parse::<i8>().unwrap())
            .collect::<Vec<_>>()
    };
    let (minutes, hours) = (list(fields[0]), list(fields[1]));

    let mut minute = from;
    let mut due = Vec::new();
    while minute < until {
        let time = TimeZone::UTC.to_datetime(minute);
        if hours.contains(&time.hour())
            && minutes.contains(&time.minute())
            && plan.is_due(minute.checked_add(delay).unwrap())
        {
            due.push(minute);
        }
        minute = minute.checked_add(1.minute()).unwrap();
    }
    due
}

/// The local date and time of each run.
fn local(runs: &[Timestamp], zone: &str) -> Vec<DateTime> {
    let zone = TimeZone::get(zone).unwrap();
    runs.iter().map(|run| zone.to_datetime(*run)).collect()
}

/// The plan for a whole year, as the trait builds it from the system clock.
fn plan_for(schedule: &LocalSchedule, year: i16) -> Plan {
    schedule.plan(
        utc(date(year, 1, 1), 0, 0, 0),
        utc(date(year, 12, 31), 23, 59, 0),
    )
}

fn year(schedule: &LocalSchedule, year: i16) -> Vec<Timestamp> {
    let plan = plan_for(schedule, year);
    runs(
        &plan,
        utc(date(year, 1, 1), 0, 0, 0),
        utc(date(year + 1, 1, 1), 0, 0, 0),
        5.seconds(),
    )
}

/// Every local date of the year once, at `hour:minute` local time.
fn assert_daily(runs: &[DateTime], first: Date, count: usize, hour: i8, minute: i8) {
    assert_eq!(runs.len(), count);
    let mut expected = first;
    for run in runs {
        assert_eq!(
            (run.date(), run.hour(), run.minute()),
            (expected, hour, minute)
        );
        expected = expected.tomorrow().unwrap();
    }
}

#[test]
fn berlin_morning_runs_once_per_local_day_in_winter_and_summer() {
    let schedule = LocalSchedule::daily("07:30", "Europe/Berlin").unwrap();
    let plan = plan_for(&schedule, 2027);
    assert_eq!(plan.expression(), "30 5,6 * * *");

    let runs = year(&schedule, 2027);

    assert!(runs.contains(&utc(date(2027, 1, 15), 6, 30, 0)));
    assert!(runs.contains(&utc(date(2027, 7, 15), 5, 30, 0)));
    assert_daily(&local(&runs, "Europe/Berlin"), date(2027, 1, 1), 365, 7, 30);
}

#[test]
fn a_time_in_the_spring_gap_runs_once_an_hour_later() {
    let schedule = LocalSchedule::daily("02:30", "Europe/Berlin").unwrap();
    let plan = plan_for(&schedule, 2027);
    assert_eq!(plan.expression(), "30 0,1 * * *");

    let runs = runs(
        &plan,
        utc(date(2027, 3, 27), 0, 0, 0),
        utc(date(2027, 3, 30), 0, 0, 0),
        5.seconds(),
    );

    // 2027-03-28 02:30 doesn't exist in Berlin; the run moves to 03:30 CEST, 01:30 UTC.
    assert_eq!(
        runs,
        [
            utc(date(2027, 3, 27), 1, 30, 0),
            utc(date(2027, 3, 28), 1, 30, 0),
            utc(date(2027, 3, 29), 0, 30, 0),
        ]
    );
}

#[test]
fn a_time_in_the_autumn_fold_runs_once_at_its_first_occurrence() {
    let schedule = LocalSchedule::daily("02:30", "Europe/Berlin").unwrap();
    let plan = plan_for(&schedule, 2027);

    let runs = runs(
        &plan,
        utc(date(2027, 10, 30), 0, 0, 0),
        utc(date(2027, 11, 2), 0, 0, 0),
        5.seconds(),
    );

    // 2027-10-31 02:30 happens at 00:30 UTC (CEST) and again at 01:30 UTC (CET).
    assert_eq!(
        runs,
        [
            utc(date(2027, 10, 30), 0, 30, 0),
            utc(date(2027, 10, 31), 0, 30, 0),
            utc(date(2027, 11, 1), 1, 30, 0),
        ]
    );
}

#[test]
fn weekly_runs_on_the_local_weekday_when_it_starts_on_the_previous_utc_day() {
    let schedule = LocalSchedule::days([Weekday::Monday], "00:30", "Europe/Berlin").unwrap();

    let runs = year(&schedule, 2027);
    let local = local(&runs, "Europe/Berlin");

    assert_eq!(local.len(), 52);
    for run in &local {
        assert_eq!(
            (run.weekday(), run.hour(), run.minute()),
            (Weekday::Monday, 0, 30)
        );
    }
    // Monday 2027-01-04 00:30 CET is Sunday 23:30 UTC; Monday 2027-07-05 00:30 CEST is 22:30 UTC.
    assert_eq!(runs[0], utc(date(2027, 1, 3), 23, 30, 0));
    assert!(runs.contains(&utc(date(2027, 7, 4), 22, 30, 0)));
}

#[test]
fn weekdays_skip_the_local_weekend() {
    use Weekday::{Friday, Monday, Thursday, Tuesday, Wednesday};
    let schedule = LocalSchedule::days(
        [Monday, Tuesday, Wednesday, Thursday, Friday],
        "07:30",
        "Europe/Berlin",
    )
    .unwrap();

    let local = local(&year(&schedule, 2027), "Europe/Berlin");

    assert_eq!(local.len(), 261);
    assert!(
        local
            .iter()
            .all(|run| !matches!(run.weekday(), Weekday::Saturday | Weekday::Sunday))
    );
}

#[test]
fn monthly_runs_on_the_local_day_when_it_starts_on_the_previous_utc_day() {
    let schedule = LocalSchedule::monthly(1, "00:30", "Europe/Berlin").unwrap();

    let runs = year(&schedule, 2027);
    let local = local(&runs, "Europe/Berlin");

    // 2027-01-01 00:30 CET is still 2026 in UTC, and 2028-01-01 00:30 CET is 2027.
    let months: Vec<i8> = local.iter().map(|run| run.month()).collect();
    assert_eq!(months, [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 1]);
    for run in &local {
        assert_eq!((run.day(), run.hour(), run.minute()), (1, 0, 30));
    }
    assert_eq!(runs[0], utc(date(2027, 1, 31), 23, 30, 0));
    assert_eq!(runs[2], utc(date(2027, 3, 31), 22, 30, 0));
    assert_eq!(runs[11], utc(date(2027, 12, 31), 23, 30, 0));
}

#[test]
fn monthly_skips_months_without_the_day() {
    let days = |day, year_| {
        let schedule = LocalSchedule::monthly(day, "12:00", "Europe/Berlin").unwrap();
        local(&year(&schedule, year_), "Europe/Berlin")
            .iter()
            .map(|run| run.month())
            .collect::<Vec<_>>()
    };

    assert_eq!(days(31, 2027), [1, 3, 5, 7, 8, 10, 12]);
    assert_eq!(days(29, 2027), [1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    assert_eq!(days(29, 2028), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
}

#[test]
fn a_half_hour_offset_runs_at_the_half_hour_utc() {
    let schedule = LocalSchedule::daily("09:00", "Asia/Kolkata").unwrap();
    assert_eq!(plan_for(&schedule, 2027).expression(), "30 3 * * *");

    assert_daily(
        &local(&year(&schedule, 2027), "Asia/Kolkata"),
        date(2027, 1, 1),
        365,
        9,
        0,
    );
}

#[test]
fn a_quarter_hour_offset_runs_at_the_quarter_hour_utc() {
    let schedule = LocalSchedule::daily("09:00", "Asia/Kathmandu").unwrap();
    assert_eq!(plan_for(&schedule, 2027).expression(), "15 3 * * *");

    assert_daily(
        &local(&year(&schedule, 2027), "Asia/Kathmandu"),
        date(2027, 1, 1),
        365,
        9,
        0,
    );
}

#[test]
fn a_thirty_minute_daylight_saving_shift_runs_once_per_local_day() {
    // Lord Howe Island is UTC+10:30 in winter and UTC+11 in summer, so 07:30 local is 21:00 or
    // 20:30 UTC on the previous UTC day. The cron lists four minutes; the check picks one.
    let schedule = LocalSchedule::daily("07:30", "Australia/Lord_Howe").unwrap();
    let plan = plan_for(&schedule, 2027);
    assert_eq!(plan.expression(), "0,30 20,21 * * *");

    let runs = year(&schedule, 2027);

    // The first run in 2027 UTC is 2027-01-02 07:30 local; 2028-01-01 is in 2027 UTC.
    let local = local(&runs, "Australia/Lord_Howe");
    assert_daily(&local, date(2027, 1, 2), 365, 7, 30);
    // DST ends on 2027-04-04 and starts on 2027-10-03.
    // 2027-04-03 local (UTC+11) and 2027-04-04 local (UTC+10:30).
    assert!(runs.contains(&utc(date(2027, 4, 2), 20, 30, 0)));
    assert!(runs.contains(&utc(date(2027, 4, 3), 21, 0, 0)));
    // 2027-10-02 local (UTC+10:30) and 2027-10-03 local (UTC+11).
    assert!(runs.contains(&utc(date(2027, 10, 1), 21, 0, 0)));
    assert!(runs.contains(&utc(date(2027, 10, 2), 20, 30, 0)));
}

#[test]
fn new_york_runs_at_local_time_across_both_changes() {
    let schedule = LocalSchedule::daily("08:00", "America/New_York").unwrap();
    assert_eq!(plan_for(&schedule, 2027).expression(), "0 12,13 * * *");

    let runs = year(&schedule, 2027);

    assert_daily(
        &local(&runs, "America/New_York"),
        date(2027, 1, 1),
        365,
        8,
        0,
    );
    assert!(runs.contains(&utc(date(2027, 3, 13), 13, 0, 0)));
    assert!(runs.contains(&utc(date(2027, 3, 14), 12, 0, 0)));
    assert!(runs.contains(&utc(date(2027, 11, 6), 12, 0, 0)));
    assert!(runs.contains(&utc(date(2027, 11, 7), 13, 0, 0)));
}

#[test]
fn utc_runs_at_one_minute() {
    let schedule = LocalSchedule::daily("07:30", "UTC").unwrap();
    assert_eq!(plan_for(&schedule, 2027).expression(), "30 7 * * *");

    assert_daily(
        &local(&year(&schedule, 2027), "UTC"),
        date(2027, 1, 1),
        365,
        7,
        30,
    );
}

#[test]
fn a_late_check_passes_until_the_next_candidate_minute() {
    let schedule = LocalSchedule::daily("07:30", "Europe/Berlin").unwrap();
    let plan = plan_for(&schedule, 2027);
    let summer = date(2027, 7, 15);

    // Due at 05:30 UTC; the next candidate is 06:30 UTC.
    assert!(!plan.is_due(utc(summer, 5, 29, 59)));
    assert!(plan.is_due(utc(summer, 5, 30, 0)));
    assert!(plan.is_due(utc(summer, 6, 29, 59)));
    assert!(!plan.is_due(utc(summer, 6, 30, 0)));

    // Lord Howe's candidates are thirty minutes apart, and so is its window.
    let schedule = LocalSchedule::daily("07:30", "Australia/Lord_Howe").unwrap();
    let plan = plan_for(&schedule, 2027);
    let winter = date(2027, 7, 14);
    assert!(plan.is_due(utc(winter, 21, 29, 59)));
    assert!(!plan.is_due(utc(winter, 21, 30, 0)));
}

#[test]
fn checks_up_to_a_minute_before_the_next_candidate_still_run_once_per_day() {
    let schedule = LocalSchedule::daily("07:30", "Australia/Lord_Howe").unwrap();
    let plan = plan_for(&schedule, 2027);

    let runs = runs(
        &plan,
        utc(date(2027, 1, 1), 0, 0, 0),
        utc(date(2028, 1, 1), 0, 0, 0),
        29.minutes().seconds(59),
    );

    assert_daily(
        &local(&runs, "Australia/Lord_Howe"),
        date(2027, 1, 2),
        365,
        7,
        30,
    );
}

#[test]
fn invalid_input_is_rejected() {
    assert!(matches!(
        LocalSchedule::daily("25:00", "Europe/Berlin"),
        Err(Error::InvalidTime(time)) if time == "25:00"
    ));
    assert!(matches!(
        LocalSchedule::daily("7.30", "Europe/Berlin"),
        Err(Error::InvalidTime(_))
    ));

    let error = LocalSchedule::daily("07:30", "Europe/Berln").unwrap_err();
    assert!(matches!(error, Error::UnknownTimeZone { ref name, .. } if name == "Europe/Berln"));
    assert!(
        error
            .to_string()
            .starts_with("unknown time zone `Europe/Berln`"),
        "{error}"
    );

    assert!(matches!(
        LocalSchedule::monthly(0, "07:30", "Europe/Berlin"),
        Err(Error::InvalidDayOfMonth(0))
    ));
    assert!(matches!(
        LocalSchedule::monthly(32, "07:30", "Europe/Berlin"),
        Err(Error::InvalidDayOfMonth(32))
    ));
    assert!(matches!(
        LocalSchedule::days([], "07:30", "Europe/Berlin"),
        Err(Error::NoDays)
    ));
}
