//! Five-field cron expressions (`minute hour day-of-month month day-of-week`)
//! for scheduled tasks, on `jiff` so no other date library comes in.
//!
//! Each field takes `*`, a value, a range `a-b`, a step `*/n`, `a-b/n` or
//! `a/n`, and lists of those (`1,15,30-40/5`). Months and weekdays take
//! three-letter names (`jan`, `mon`); weekday `0` and `7` are both Sunday.
//! `@hourly`, `@daily` (`@midnight`), `@weekly`, `@monthly` and `@yearly`
//! (`@annually`) stand for their usual expressions.
//!
//! As in Vixie cron, when both the day of the month and the day of the week
//! are restricted (neither starts with `*`), a day matching either runs.
//!
//! Times are wall-clock times in the schedule's zone. A time that a
//! daylight-saving change skips is skipped that day; a time it repeats runs
//! once, at its first occurrence.

use jiff::civil::{Date, DateTime};
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{Timestamp, Zoned};

/// How far ahead the next run is looked for: an expression such as
/// `0 0 29 2 *` runs every four years, and one such as `0 0 31 2 *` never.
const SEARCH_DAYS: i32 = 366 * 4 + 1;

/// A parsed expression: the values each field allows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cron {
    minutes: u64,
    hours: u32,
    days: u32,
    months: u16,
    weekdays: u8,
    /// Whether the day-of-month and day-of-week fields were each restricted.
    days_restricted: bool,
    weekdays_restricted: bool,
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

struct Field {
    name: &'static str,
    min: u32,
    max: u32,
    names: &'static [&'static str],
}

impl Field {
    fn value(&self, text: &str) -> Result<u32, String> {
        let lower = text.to_ascii_lowercase();
        if let Some(i) = self.names.iter().position(|n| *n == lower) {
            return Ok(self.min + i as u32);
        }
        let value: u32 = text
            .parse()
            .map_err(|_| format!("`{text}` is not a {}", self.name))?;
        if value < self.min || value > self.max {
            return Err(format!(
                "{} {value} is outside {}-{}",
                self.name, self.min, self.max
            ));
        }
        Ok(value)
    }

    /// The bits of the values `text` allows (bit `n` for value `n`), and
    /// whether it was restricted (did not start with `*`).
    fn parse(&self, text: &str) -> Result<(u64, bool), String> {
        let mut bits = 0u64;
        for part in text.split(',') {
            if part.is_empty() {
                return Err(format!("an empty item in the {} field", self.name));
            }
            let (range, step) = match part.split_once('/') {
                Some((range, step)) => {
                    let step: u32 = step
                        .parse()
                        .ok()
                        .filter(|s| *s > 0)
                        .ok_or_else(|| format!("`{step}` is not a step"))?;
                    (range, Some(step))
                }
                None => (part, None),
            };
            let (from, to) = if range == "*" {
                (self.min, self.max)
            } else if let Some((a, b)) = range.split_once('-') {
                let (a, b) = (self.value(a)?, self.value(b)?);
                if a > b {
                    return Err(format!("the {} range {range} runs backwards", self.name));
                }
                (a, b)
            } else {
                let a = self.value(range)?;
                // `a/n` runs from `a` to the end of the field.
                (a, if step.is_some() { self.max } else { a })
            };
            let step = step.unwrap_or(1);
            let mut v = from;
            while v <= to {
                bits |= 1 << v;
                v += step;
            }
        }
        Ok((bits, !text.starts_with('*')))
    }
}

const MINUTE: Field = Field {
    name: "minute",
    min: 0,
    max: 59,
    names: &[],
};
const HOUR: Field = Field {
    name: "hour",
    min: 0,
    max: 23,
    names: &[],
};
const DAY: Field = Field {
    name: "day of the month",
    min: 1,
    max: 31,
    names: &[],
};
const MONTH: Field = Field {
    name: "month",
    min: 1,
    max: 12,
    names: &MONTHS,
};
const WEEKDAY: Field = Field {
    name: "day of the week",
    min: 0,
    max: 7,
    names: &WEEKDAYS,
};

impl Cron {
    /// Parses an expression; `Err` says what is wrong with it.
    pub fn parse(expression: &str) -> Result<Cron, String> {
        let expanded = match expression.trim().to_ascii_lowercase().as_str() {
            "@hourly" => "0 * * * *".to_owned(),
            "@daily" | "@midnight" => "0 0 * * *".to_owned(),
            "@weekly" => "0 0 * * 0".to_owned(),
            "@monthly" => "0 0 1 * *".to_owned(),
            "@yearly" | "@annually" => "0 0 1 1 *".to_owned(),
            other if other.starts_with('@') => {
                return Err(format!("`{}` is not a cron shorthand", expression.trim()));
            }
            _ => expression.trim().to_owned(),
        };
        let fields: Vec<&str> = expanded.split_whitespace().collect();
        let [minute, hour, day, month, weekday] = fields.as_slice() else {
            return Err(format!(
                "a cron expression has five fields (minute hour day month weekday); this one has {}",
                fields.len()
            ));
        };
        let (minutes, _) = MINUTE.parse(minute)?;
        let (hours, _) = HOUR.parse(hour)?;
        let (days, days_restricted) = DAY.parse(day)?;
        let (months, _) = MONTH.parse(month)?;
        let (mut weekdays, weekdays_restricted) = WEEKDAY.parse(weekday)?;
        // 7 is Sunday too.
        if weekdays & (1 << 7) != 0 {
            weekdays = (weekdays | 1) & 0x7f;
        }
        Ok(Cron {
            minutes,
            hours: hours as u32,
            days: days as u32,
            months: months as u16,
            weekdays: weekdays as u8,
            days_restricted,
            weekdays_restricted,
        })
    }

    fn runs_on(&self, date: Date) -> bool {
        if self.months & (1 << date.month()) == 0 {
            return false;
        }
        let day = self.days & (1 << date.day()) != 0;
        let weekday = self.weekdays & (1 << date.weekday().to_sunday_zero_offset()) != 0;
        if self.days_restricted && self.weekdays_restricted {
            day || weekday
        } else {
            day && weekday
        }
    }

    /// The first run strictly after `from`, in `zone`; `None` when there is
    /// none in the next four years.
    pub fn next_after(&self, from: Timestamp, zone: &TimeZone) -> Option<Timestamp> {
        let start: Zoned = from.to_zoned(zone.clone());
        let mut date = start.date();
        for _ in 0..SEARCH_DAYS {
            if self.runs_on(date) {
                for hour in (0..24i8).filter(|h| self.hours & (1 << h) != 0) {
                    for minute in (0..60i8).filter(|m| self.minutes & (1 << m) != 0) {
                        let civil: DateTime = date.at(hour, minute, 0, 0);
                        let ambiguous = zone.to_ambiguous_zoned(civil);
                        let at = match ambiguous.offset() {
                            AmbiguousOffset::Gap { .. } => continue,
                            AmbiguousOffset::Unambiguous { .. } | AmbiguousOffset::Fold { .. } => {
                                ambiguous.earlier().ok()?.timestamp()
                            }
                        };
                        if at > from {
                            return Some(at);
                        }
                    }
                }
            }
            date = date.tomorrow().ok()?;
        }
        None
    }
}

/// The zone a schedule names (an IANA name), or the server's when it names none.
pub fn zone(name: Option<&str>) -> Result<TimeZone, String> {
    match name.map(str::trim).filter(|n| !n.is_empty()) {
        None => Ok(TimeZone::system()),
        Some(name) => TimeZone::get(name).map_err(|_| format!("`{name}` is not a time zone")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(expression: &str, from: &str, zone: &str) -> Option<String> {
        let tz = TimeZone::get(zone).unwrap();
        let from: Timestamp = from.parse().unwrap();
        Cron::parse(expression)
            .unwrap()
            .next_after(from, &tz)
            .map(|t| t.to_zoned(tz).strftime("%Y-%m-%dT%H:%M%:z").to_string())
    }

    #[test]
    fn fields_take_lists_ranges_steps_and_names() {
        let utc = "UTC";
        assert_eq!(
            next("*/15 * * * *", "2026-01-01T10:07:00Z", utc).as_deref(),
            Some("2026-01-01T10:15+00:00")
        );
        assert_eq!(
            next("5,10-12 9 * * *", "2026-01-01T09:10:30Z", utc).as_deref(),
            Some("2026-01-01T09:11+00:00")
        );
        assert_eq!(
            next("0 8-18/5 * * *", "2026-01-01T13:00:00Z", utc).as_deref(),
            Some("2026-01-01T18:00+00:00")
        );
        assert_eq!(
            next("30 7 * * mon-fri", "2026-01-02T08:00:00Z", utc).as_deref(),
            Some("2026-01-05T07:30+00:00"),
            "Friday after 07:30 runs next on Monday"
        );
        assert_eq!(
            next("0 0 1 feb *", "2026-01-15T00:00:00Z", utc).as_deref(),
            Some("2026-02-01T00:00+00:00")
        );
        assert_eq!(
            next("0 12 * * 7", "2026-01-01T00:00:00Z", utc),
            next("0 12 * * 0", "2026-01-01T00:00:00Z", utc),
            "7 is Sunday"
        );
        assert_eq!(
            next("@daily", "2026-01-01T00:00:00Z", utc).as_deref(),
            Some("2026-01-02T00:00+00:00"),
            "strictly after"
        );
    }

    #[test]
    fn a_restricted_day_and_weekday_run_on_either() {
        // The 13th, or any Friday.
        assert_eq!(
            next("0 9 13 * fri", "2026-02-01T00:00:00Z", "UTC").as_deref(),
            Some("2026-02-06T09:00+00:00")
        );
        // A day of the month alone.
        assert_eq!(
            next("0 9 13 * *", "2026-02-01T00:00:00Z", "UTC").as_deref(),
            Some("2026-02-13T09:00+00:00")
        );
    }

    #[test]
    fn leap_days_and_impossible_dates() {
        assert_eq!(
            next("0 0 29 2 *", "2026-03-01T00:00:00Z", "UTC").as_deref(),
            Some("2028-02-29T00:00+00:00")
        );
        assert_eq!(next("0 0 31 2 *", "2026-03-01T00:00:00Z", "UTC"), None);
    }

    #[test]
    fn daylight_saving_skips_a_missing_time_and_runs_a_repeated_one_once() {
        let warsaw = "Europe/Warsaw";
        // 2026-03-29 02:30 does not exist in Warsaw: that day is skipped.
        assert_eq!(
            next("30 2 * * *", "2026-03-28T12:00:00Z", warsaw).as_deref(),
            Some("2026-03-30T02:30+02:00")
        );
        // 2026-10-25 02:30 happens twice: it runs at the first.
        let first = next("30 2 * * *", "2026-10-24T12:00:00Z", warsaw);
        assert_eq!(first.as_deref(), Some("2026-10-25T02:30+02:00"));
        // From the first, the next is the day after, not the repeat.
        assert_eq!(
            next("30 2 * * *", "2026-10-25T00:30:00Z", warsaw).as_deref(),
            Some("2026-10-26T02:30+01:00")
        );
        // Local 07:00 stays 07:00 across the change.
        assert_eq!(
            next("0 7 * * *", "2026-03-29T00:00:00Z", warsaw).as_deref(),
            Some("2026-03-29T07:00+02:00")
        );
    }

    #[test]
    fn bad_expressions_say_what_is_wrong() {
        for (bad, says) in [
            ("* * * *", "five fields"),
            ("60 * * * *", "outside 0-59"),
            ("* 24 * * *", "outside 0-23"),
            ("* * 0 * *", "outside 1-31"),
            ("* * * 13 *", "outside 1-12"),
            ("* * * * 8", "outside 0-7"),
            ("*/0 * * * *", "not a step"),
            ("5-1 * * * *", "backwards"),
            ("1,,2 * * * *", "empty item"),
            ("x * * * *", "not a minute"),
            ("@often", "shorthand"),
        ] {
            let error = Cron::parse(bad).unwrap_err();
            assert!(error.contains(says), "{bad}: {error}");
        }
        assert!(zone(Some("Mars/Olympus")).is_err());
        assert!(zone(Some("")).is_ok() && zone(None).is_ok());
    }
}
