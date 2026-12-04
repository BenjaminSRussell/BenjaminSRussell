//! Number and date formatting, ported from `fmt_n`, `fmt_date`, `fmt_time`, `fmt_k` and `fmt_days`
//! in scripts/render_readme.py. Output matches the Python functions for every input the README uses.

use regex::Regex;
use std::sync::OnceLock;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `16234` -> `"16,234"`; negative numbers keep their sign.
pub fn fmt_n(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// `16234` -> `"16k"`, `950` -> `"950"`, `1_200_000` -> `"1.2M"`. Thousands round half to even, as Python's `round` does.
pub fn fmt_k(n: i64) -> String {
    if n >= 1_000_000 {
        let s = format!("{:.1}", n as f64 / 1_000_000.0);
        let s = s.trim_end_matches('0').trim_end_matches('.');
        format!("{s}M")
    } else if n >= 1000 {
        let k = (n as f64 / 1000.0).round_ties_even() as i64;
        format!("{k}k")
    } else {
        n.to_string()
    }
}

fn date_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\d{4})-(\d{2})(?:-(\d{2}))?").expect("valid regex"))
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(y) => 29,
        _ => 28,
    }
}

/// A calendar date that has passed the same validity check as Python's `datetime.date`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub year: i64,
    pub month: u32,
    pub day: u32,
}

impl Date {
    pub fn new(year: i64, month: u32, day: u32) -> Option<Date> {
        if year < 1 || !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
            return None;
        }
        Some(Date { year, month, day })
    }

    fn next_day(&self) -> Date {
        let (mut y, mut m, mut d) = (self.year, self.month, self.day + 1);
        if d > days_in_month(y, m) {
            d = 1;
            m += 1;
            if m > 12 {
                m = 1;
                y += 1;
            }
        }
        Date {
            year: y,
            month: m,
            day: d,
        }
    }
}

/// `'2026-10-07T06:34:12Z'` -> `"7 Oct 2026"`; `'2024-10'` or `month_only` -> `"Oct 2024"`.
/// Anything that does not start with a valid date passes through unchanged.
pub fn fmt_date(s: &str, month_only: bool) -> String {
    if s.is_empty() {
        return String::new();
    }
    let Some(caps) = date_re().captures(s) else {
        return s.to_string();
    };
    let year: i64 = caps[1].parse().unwrap_or(0);
    let month: u32 = caps[2].parse().unwrap_or(0);
    let day_part = caps.get(3).map(|m| m.as_str());
    // Python: dt.date(y, mo, int(d) if d else 1); an invalid date (or day 00) raises, so the string passes through.
    let day: u32 = match day_part {
        Some(d) if !d.is_empty() => d.parse().unwrap_or(0),
        _ => 1,
    };
    let Some(date) = Date::new(year, month, day) else {
        return s.to_string();
    };
    let mon = MONTHS[(date.month - 1) as usize];
    if month_only || day_part.is_none() {
        format!("{mon} {}", date.year)
    } else {
        format!("{} {mon} {}", date.day, date.year)
    }
}

/// `'2026-10-09T19:39:04Z'` -> `"19:39 UTC"`; no time in the string gives `""`.
pub fn fmt_time(s: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"T(\d{2}):(\d{2})").expect("valid regex"));
    match re.captures(s) {
        Some(c) => format!("{}:{} UTC", &c[1], &c[2]),
        None => String::new(),
    }
}

/// ISO dates to prose: `["2025-11-09", "2025-11-10", "2026-10-01", "2026-10-07"]` ->
/// `"9–10 Nov 2025, 1 and 7 Oct 2026"`. Consecutive days in one month become an en-dash run.
/// Strings that are not valid dates are skipped (Python raises on them).
pub fn fmt_days<S: AsRef<str>>(dates: &[S]) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^(\d{4})-(\d{2})-(\d{2})").expect("valid regex"));
    let mut days: Vec<Date> = dates
        .iter()
        .filter_map(|d| {
            let c = re.captures(d.as_ref())?;
            Date::new(c[1].parse().ok()?, c[2].parse().ok()?, c[3].parse().ok()?)
        })
        .collect();
    days.sort();
    days.dedup();

    // Months in chronological order; each holds its runs of days.
    let mut months: Vec<((i64, u32), Vec<String>)> = Vec::new();
    let mut i = 0;
    while i < days.len() {
        let mut j = i;
        while j + 1 < days.len()
            && days[j + 1] == days[j].next_day()
            && days[j + 1].month == days[j].month
        {
            j += 1;
        }
        let run = if j > i {
            format!("{}–{}", days[i].day, days[j].day)
        } else {
            days[i].day.to_string()
        };
        let key = (days[i].year, days[i].month);
        match months.last_mut() {
            Some((k, runs)) if *k == key => runs.push(run),
            _ => months.push((key, vec![run])),
        }
        i = j + 1;
    }

    months
        .into_iter()
        .map(|((y, mo), runs)| {
            let joined = match runs.len() {
                1 => runs[0].clone(),
                n => format!("{} and {}", runs[..n - 1].join(", "), runs[n - 1]),
            };
            format!("{joined} {} {y}", MONTHS[(mo - 1) as usize])
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fmt_n_groups_thousands() {
        assert_eq!(fmt_n(0), "0");
        assert_eq!(fmt_n(999), "999");
        assert_eq!(fmt_n(1000), "1,000");
        assert_eq!(fmt_n(1_619), "1,619");
        assert_eq!(fmt_n(1_234_567), "1,234,567");
        assert_eq!(fmt_n(-1234), "-1,234");
    }

    #[test]
    fn fmt_k_matches_python() {
        assert_eq!(fmt_k(950), "950");
        assert_eq!(fmt_k(1000), "1k");
        assert_eq!(fmt_k(16_234), "16k");
        assert_eq!(fmt_k(2_500), "2k"); // round half to even: 2.5 -> 2
        assert_eq!(fmt_k(3_500), "4k");
        assert_eq!(fmt_k(1_000_000), "1M");
        assert_eq!(fmt_k(1_200_000), "1.2M");
    }

    #[test]
    fn fmt_date_full_and_month_only() {
        assert_eq!(fmt_date("2026-10-07T06:34:12Z", false), "7 Oct 2026");
        assert_eq!(fmt_date("2025-11-08", false), "8 Nov 2025");
        assert_eq!(fmt_date("2024-10", false), "Oct 2024");
        assert_eq!(fmt_date("2024-10-08", true), "Oct 2024");
    }

    #[test]
    fn fmt_date_passes_through_bad_input() {
        assert_eq!(fmt_date("", false), "");
        assert_eq!(fmt_date("sometime", false), "sometime");
        assert_eq!(fmt_date("2026-02-30", false), "2026-02-30");
        assert_eq!(fmt_date("2026-13-01", false), "2026-13-01");
        assert_eq!(fmt_date("2026-10-00", false), "2026-10-00");
    }

    #[test]
    fn fmt_date_leap_day() {
        assert_eq!(fmt_date("2024-02-29", false), "29 Feb 2024");
        assert_eq!(fmt_date("2025-02-29", false), "2025-02-29");
    }

    #[test]
    fn fmt_time_extracts_hh_mm() {
        assert_eq!(fmt_time("2026-10-09T19:39:04Z"), "19:39 UTC");
        assert_eq!(fmt_time("2026-10-09"), "");
    }

    #[test]
    fn fmt_days_runs_and_months() {
        assert_eq!(
            fmt_days(&["2025-11-09", "2025-11-10", "2026-10-01", "2026-10-07"]),
            "9–10 Nov 2025, 1 and 7 Oct 2026"
        );
        assert_eq!(fmt_days(&["2026-10-07"]), "7 Oct 2026");
        assert_eq!(
            fmt_days(&["2026-10-01", "2026-10-02", "2026-10-03"]),
            "1–3 Oct 2026"
        );
        assert_eq!(fmt_days::<&str>(&[]), "");
    }

    #[test]
    fn fmt_days_run_does_not_cross_month() {
        assert_eq!(
            fmt_days(&["2026-01-31", "2026-02-01"]),
            "31 Jan 2026, 1 Feb 2026"
        );
    }

    #[test]
    fn fmt_days_dedupes_and_sorts() {
        assert_eq!(
            fmt_days(&["2026-10-07", "2026-10-01", "2026-10-07"]),
            "1 and 7 Oct 2026"
        );
    }
}
