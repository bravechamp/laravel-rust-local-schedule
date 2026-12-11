# Changelog

All notable changes to this crate are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this crate
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - Unreleased

### Added

- `LocalTimeExt` for `laravel::schedule::Task`: `daily_at_local`, `days_at_local`,
  `weekly_on_local`, `monthly_on_local` and `local_schedule`, which run a task at a local
  wall-clock time in an IANA time zone, once per local day, across daylight-saving changes.
- `LocalSchedule` and `Plan`: the time math as pure functions of explicit instants
  (`due_on`, `plan`, `expression`, `is_due`).
- Support for laravel-rust 0.3.
