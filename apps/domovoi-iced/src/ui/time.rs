//! Server timestamps (RFC 3339, UTC) shown in the user's own time zone.

use jiff::{Timestamp, Zoned, tz::TimeZone};

/// `14:00` today, `Mon 14:00` within a week, `12 Mar 14:00` beyond; empty
/// when `rfc3339` doesn't parse.
pub fn local_clock(rfc3339: &str) -> String {
    let Ok(ts) = rfc3339.parse::<Timestamp>() else { return String::new() };
    let tz = TimeZone::system();
    local_clock_in(ts, &Zoned::now().with_time_zone(tz.clone()), &tz)
}

/// The same for a Unix time in ms (empty when 0 or out of range).
pub fn local_clock_ms(ms: i64) -> String {
    let Ok(ts) = Timestamp::from_millisecond(ms) else { return String::new() };
    if ms <= 0 {
        return String::new();
    }
    let tz = TimeZone::system();
    local_clock_in(ts, &Zoned::now().with_time_zone(tz.clone()), &tz)
}

/// When a scheduled task runs next: the core's relative `next_run` ("in 3h")
/// with the local clock time of `next_run_at`; `None` when it has no next run.
pub fn next_run_label(next_run: &str, next_run_at: &str) -> Option<String> {
    let relative = next_run.split('·').next().map(str::trim).filter(|r| !r.is_empty() && *r != "—");
    let clock = local_clock(next_run_at);
    match (relative, clock.is_empty()) {
        (None, true) => None,
        (None, false) => Some(clock),
        (Some("now"), _) => Some("now".into()),
        (Some(relative), true) => Some(relative.to_owned()),
        (Some(relative), false) => Some(format!("{relative} · {clock}")),
    }
}

/// When a scheduled task last ran, from the core's `last_run_age` (`2h`,
/// `now`): "2h ago", "just now"; `None` when it never has.
pub fn last_run_ago(age: &str) -> Option<String> {
    match age {
        "" => None,
        "now" => Some("just now".into()),
        age => Some(format!("{age} ago")),
    }
}

/// How long ago `rfc3339` was: "just now", "5m ago", "3h ago", "2d ago";
/// empty when it doesn't parse.
pub fn ago(rfc3339: &str) -> String {
    let Ok(ts) = rfc3339.parse::<Timestamp>() else { return String::new() };
    ago_at(ts, Timestamp::now())
}

fn ago_at(ts: Timestamp, now: Timestamp) -> String {
    let secs = now.as_second() - ts.as_second();
    match secs {
        ..60 => "just now".into(),
        60..3600 => format!("{}m ago", secs / 60),
        3600..86_400 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86_400),
    }
}

fn local_clock_in(ts: Timestamp, now: &Zoned, tz: &TimeZone) -> String {
    let at = ts.to_zoned(tz.clone());
    let days = (at.date() - now.date()).get_days();
    if days == 0 {
        at.strftime("%H:%M").to_string()
    } else if (-6..=6).contains(&days) {
        at.strftime("%a %H:%M").to_string()
    } else {
        at.strftime("%-d %b %H:%M").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_relative_to_today() {
        let tz = TimeZone::UTC;
        let now = "2026-11-23T09:00:00Z".parse::<Timestamp>().unwrap().to_zoned(tz.clone());
        let at = |s: &str| local_clock_in(s.parse().unwrap(), &now, &tz);
        assert_eq!(at("2026-11-23T14:00:00Z"), "14:00");
        assert_eq!(at("2026-11-24T14:00:00Z"), "Tue 14:00");
        assert_eq!(at("2026-12-12T08:05:00Z"), "12 Dec 08:05");
        assert_eq!(local_clock("not a time"), "");
        assert_eq!(local_clock_ms(0), "");
    }

    #[test]
    fn words_task_runs_and_ages() {
        assert_eq!(next_run_label("—", ""), None);
        assert_eq!(next_run_label("in 3h", ""), Some("in 3h".into()));
        assert_eq!(next_run_label("now", "2026-11-23T09:00:00Z"), Some("now".into()));
        assert!(next_run_label("in 3h · daily", "2026-11-23T09:00:00Z").is_some_and(|l| l.starts_with("in 3h · ")));
        assert_eq!(last_run_ago(""), None);
        assert_eq!(last_run_ago("now"), Some("just now".into()));
        assert_eq!(last_run_ago("2h"), Some("2h ago".into()));
        let now = "2026-11-23T09:00:00Z".parse::<Timestamp>().unwrap();
        let at = |s: &str| ago_at(s.parse().unwrap(), now);
        assert_eq!(at("2026-11-23T08:59:30Z"), "just now");
        assert_eq!(at("2026-11-23T08:55:00Z"), "5m ago");
        assert_eq!(at("2026-11-23T06:00:00Z"), "3h ago");
        assert_eq!(at("2026-11-21T09:00:00Z"), "2d ago");
        assert_eq!(ago("not a time"), "");
    }
}
