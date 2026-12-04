//! Five-field cron expressions (minute hour day-of-month month day-of-week)
//! evaluated in a timezone, with daylight saving handled explicitly.

use crate::error::{Error, Result};
use chrono::{Datelike, Duration, LocalResult, NaiveDateTime, TimeZone, Timelike};
use chrono_tz::Tz;

/// A parsed cron expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cron {
    minutes: Vec<bool>,
    hours: Vec<bool>,
    days: Vec<bool>,
    months: Vec<bool>,
    weekdays: Vec<bool>,
    days_any: bool,
    weekdays_any: bool,
}

fn field(text: &str, low: u32, high: u32, name: &str) -> Result<(Vec<bool>, bool)> {
    let bad = || Error::Invalid(format!("cron {name} field {text:?} is not valid"));
    let mut set = vec![false; high as usize + 1];
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => (range, step.parse::<u32>().map_err(|_| bad())?),
            None => (part, 1),
        };
        if step == 0 {
            return Err(bad());
        }
        let (from, to) = if range == "*" {
            (low, high)
        } else if let Some((from, to)) = range.split_once('-') {
            (
                from.parse().map_err(|_| bad())?,
                to.parse().map_err(|_| bad())?,
            )
        } else {
            let value: u32 = range.parse().map_err(|_| bad())?;
            (value, if part.contains('/') { high } else { value })
        };
        if from < low || to > high || from > to {
            return Err(bad());
        }
        for value in (from..=to).step_by(step as usize) {
            set[value as usize] = true;
        }
    }
    Ok((set, text == "*"))
}

impl Cron {
    /// Parse `minute hour day-of-month month day-of-week`. Sunday is 0 or 7.
    pub fn parse(expression: &str) -> Result<Cron> {
        let parts: Vec<&str> = expression.split_whitespace().collect();
        let [minute, hour, day, month, weekday] = parts[..] else {
            return Err(Error::Invalid(format!(
                "cron expression {expression:?} needs five fields"
            )));
        };
        let (mut weekdays, weekdays_any) = field(weekday, 0, 7, "day-of-week")?;
        if weekdays[7] {
            weekdays[0] = true;
        }
        let (days, days_any) = field(day, 1, 31, "day-of-month")?;
        Ok(Cron {
            minutes: field(minute, 0, 59, "minute")?.0,
            hours: field(hour, 0, 23, "hour")?.0,
            days,
            months: field(month, 1, 12, "month")?.0,
            weekdays,
            days_any,
            weekdays_any,
        })
    }

    fn day_matches(&self, at: &NaiveDateTime) -> bool {
        let day = self.days[at.day() as usize];
        let weekday = self.weekdays[at.weekday().num_days_from_sunday() as usize];
        // Classic cron: when both fields are restricted, either one matches.
        match (self.days_any, self.weekdays_any) {
            (false, false) => day || weekday,
            _ => day && weekday,
        }
    }

    /// The first instant after `after_ms` at which the expression fires in
    /// `zone`, in milliseconds since the epoch.
    ///
    /// A local time that does not exist (clocks go forward) fires once, at
    /// the first instant after the gap. A local time that occurs twice
    /// (clocks go back) fires once, at its first occurrence.
    pub fn next_after(&self, zone: Tz, after_ms: i64) -> Option<i64> {
        let after = zone.timestamp_millis_opt(after_ms).single()?;
        let mut at = after.naive_local().with_second(0)?.with_nanosecond(0)? + Duration::minutes(1);
        // Clocks going back make the local clock repeat an hour; start early enough to see it.
        at -= Duration::hours(3);
        let horizon = at + Duration::days(366 * 5);
        while at < horizon {
            if !self.months[at.month() as usize] {
                let (year, month) = if at.month() == 12 {
                    (at.year() + 1, 1)
                } else {
                    (at.year(), at.month() + 1)
                };
                at = chrono::NaiveDate::from_ymd_opt(year, month, 1)?.and_hms_opt(0, 0, 0)?;
                continue;
            }
            if !self.day_matches(&at) {
                at = (at.date() + Duration::days(1)).and_hms_opt(0, 0, 0)?;
                continue;
            }
            if !self.hours[at.hour() as usize] {
                at = at.date().and_hms_opt(at.hour(), 0, 0)? + Duration::hours(1);
                continue;
            }
            if self.minutes[at.minute() as usize] {
                let instant = match zone.from_local_datetime(&at) {
                    LocalResult::Single(instant) => Some(instant),
                    LocalResult::Ambiguous(first, _) => Some(first),
                    LocalResult::None => {
                        // Inside the gap: the first valid minute after it.
                        (1..=180).find_map(|step| {
                            zone.from_local_datetime(&(at + Duration::minutes(step)))
                                .earliest()
                        })
                    }
                };
                if let Some(instant) =
                    instant.filter(|instant| instant.timestamp_millis() > after_ms)
                {
                    return Some(instant.timestamp_millis());
                }
            }
            at += Duration::minutes(1);
        }
        None
    }
}

/// Parse an IANA timezone name such as `Europe/Amsterdam`.
pub fn zone(name: &str) -> Result<Tz> {
    name.parse()
        .map_err(|_| Error::Invalid(format!("timezone {name:?} is not known")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(zone: Tz, y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
        zone.with_ymd_and_hms(y, mo, d, h, mi, 0)
            .earliest()
            .unwrap()
            .timestamp_millis()
    }

    fn local(zone: Tz, ms: i64) -> String {
        zone.timestamp_millis_opt(ms)
            .unwrap()
            .format("%Y-%m-%d %H:%M %Z")
            .to_string()
    }

    #[test]
    fn fields_take_stars_lists_ranges_and_steps() {
        let utc = chrono_tz::UTC;
        let next = |expression: &str, from: i64| {
            local(
                utc,
                Cron::parse(expression)
                    .unwrap()
                    .next_after(utc, from)
                    .unwrap(),
            )
        };
        let start = at(utc, 2026, 11, 29, 10, 7);
        assert_eq!(next("*/30 * * * *", start), "2026-11-29 10:30 UTC");
        assert_eq!(next("0 9 * * 1-5", start), "2026-11-30 09:00 UTC");
        assert_eq!(next("15,45 23 * * *", start), "2026-11-29 23:15 UTC");
        assert_eq!(next("0 0 1 1 *", start), "2027-01-01 00:00 UTC");
        assert_eq!(next("0 12 * * 7", start), "2026-11-29 12:00 UTC");
        assert_eq!(next("0 0 13 * 5", start), "2026-12-04 00:00 UTC");
        assert_eq!(next("0 0 29 2 *", start), "2028-02-29 00:00 UTC");
        for bad in [
            "* * * *",
            "60 * * * *",
            "* * 0 * *",
            "*/0 * * * *",
            "a * * * *",
            "5-1 * * * *",
        ] {
            assert!(Cron::parse(bad).is_err(), "{bad}");
        }
        assert!(zone("Europe/Amsterdam").is_ok());
        assert!(zone("Mars/Olympus").is_err());
    }

    #[test]
    fn a_skipped_local_time_fires_once_after_the_gap() {
        let zone = chrono_tz::Europe::Amsterdam;
        let cron = Cron::parse("30 2 * * *").unwrap();
        // 2027-03-28: 02:00 jumps to 03:00.
        let first = cron.next_after(zone, at(zone, 2027, 3, 27, 12, 0)).unwrap();
        assert_eq!(local(zone, first), "2027-03-28 03:00 CEST");
        let second = cron.next_after(zone, first).unwrap();
        assert_eq!(local(zone, second), "2027-03-29 02:30 CEST");
    }

    #[test]
    fn a_repeated_local_time_fires_once() {
        let zone = chrono_tz::Europe::Amsterdam;
        let cron = Cron::parse("30 2 * * *").unwrap();
        // 2026-10-25: 03:00 goes back to 02:00, so 02:30 happens twice.
        let first = cron
            .next_after(zone, at(zone, 2026, 10, 24, 12, 0))
            .unwrap();
        assert_eq!(local(zone, first), "2026-10-25 02:30 CEST");
        let second = cron.next_after(zone, first).unwrap();
        assert_eq!(local(zone, second), "2026-10-26 02:30 CET");
    }

    /// Every fire time of `expression` in `zone` after `from` up to `to`, as
    /// local wall times with the zone abbreviation.
    fn walk(expression: &str, zone: Tz, from: i64, to: i64) -> Vec<String> {
        let cron = Cron::parse(expression).unwrap();
        let mut times = Vec::new();
        let mut after = from;
        while let Some(next) = cron.next_after(zone, after).filter(|next| *next <= to) {
            times.push(local(zone, next));
            after = next;
        }
        times
    }

    // SPEC-09 scenario 4 and C9: a time in the gap fires at the first valid
    // minute after it; a repeated time fires once, at its first occurrence,
    // also for sub-hourly expressions.

    #[test]
    fn daily_at_two_fires_once_at_three_on_the_spring_day_in_amsterdam() {
        let zone = chrono_tz::Europe::Amsterdam;
        // 2026-03-29: 02:00 CET jumps to 03:00 CEST; 02:00 does not exist.
        let times = walk(
            "0 2 * * *",
            zone,
            at(zone, 2026, 3, 28, 12, 0),
            at(zone, 2026, 3, 30, 12, 0),
        );
        assert_eq!(times, ["2026-03-29 03:00 CEST", "2026-03-30 02:00 CEST"]);
    }

    #[test]
    fn a_quarter_hourly_cron_runs_the_repeated_hour_once_in_the_autumn() {
        let zone = chrono_tz::Europe::Amsterdam;
        // 2026-10-25: 03:00 CEST goes back to 02:00 CET; 02:00-02:59 happens twice.
        let from = at(zone, 2026, 10, 25, 1, 40);
        let to = from + 3 * 3_600_000;
        let times = walk("*/15 * * * *", zone, from, to);
        let repeated: Vec<&String> = times.iter().filter(|t| t.contains(" 02:")).collect();
        // Four times in the repeated hour, not eight: only its first pass.
        assert_eq!(
            repeated,
            [
                "2026-10-25 02:00 CEST",
                "2026-10-25 02:15 CEST",
                "2026-10-25 02:30 CEST",
                "2026-10-25 02:45 CEST"
            ]
        );
        // After the first pass the next time is 03:00 CET: a gap of 75
        // minutes in real time, while the clock shows 02:00-02:59 again.
        let after = times
            .iter()
            .position(|t| t == "2026-10-25 02:45 CEST")
            .unwrap();
        assert_eq!(times[after + 1], "2026-10-25 03:00 CET");
        // Asked from inside the second pass, the next time is 03:00 CET too.
        let second_pass = chrono_tz::UTC
            .with_ymd_and_hms(2026, 10, 25, 1, 10, 0)
            .unwrap()
            .timestamp_millis();
        assert_eq!(local(zone, second_pass), "2026-10-25 02:10 CET");
        let next = Cron::parse("*/15 * * * *")
            .unwrap()
            .next_after(zone, second_pass)
            .unwrap();
        assert_eq!(local(zone, next), "2026-10-25 03:00 CET");
    }

    #[test]
    fn a_quarter_hourly_cron_runs_the_skipped_hour_once_at_its_end_in_the_spring() {
        let zone = chrono_tz::Europe::Amsterdam;
        let from = at(zone, 2026, 3, 29, 1, 40);
        let times = walk("*/15 * * * *", zone, from, from + 3_600_000);
        // 02:00, 02:15, 02:30 and 02:45 do not exist: one fire at 03:00.
        assert_eq!(
            times,
            [
                "2026-03-29 01:45 CET",
                "2026-03-29 03:00 CEST",
                "2026-03-29 03:15 CEST",
                "2026-03-29 03:30 CEST"
            ]
        );
    }

    #[test]
    fn sydney_springs_forward_in_october() {
        let zone = chrono_tz::Australia::Sydney;
        // 2026-10-04: 02:00 AEST jumps to 03:00 AEDT.
        let times = walk(
            "30 2 * * *",
            zone,
            at(zone, 2026, 10, 3, 12, 0),
            at(zone, 2026, 10, 5, 12, 0),
        );
        assert_eq!(times, ["2026-10-04 03:00 AEDT", "2026-10-05 02:30 AEDT"]);
    }

    #[test]
    fn kolkata_keeps_its_half_hour_offset() {
        let zone = chrono_tz::Asia::Kolkata;
        let first = Cron::parse("0 9 * * *")
            .unwrap()
            .next_after(zone, at(zone, 2026, 3, 28, 12, 0))
            .unwrap();
        // 09:00 IST is 03:30 UTC, all year.
        assert_eq!(local(chrono_tz::UTC, first), "2026-03-29 03:30 UTC");
        assert_eq!(local(zone, first), "2026-03-29 09:00 IST");
    }
}
