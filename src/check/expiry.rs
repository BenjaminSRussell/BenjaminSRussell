//! Port of scripts/checks/expiry.py: copy whose `[copy.review]` date has passed (a warning, never a fail).

use super::pytext::{toml_datetime, toml_repr, toml_str};
use super::{CheckResult, Ctx, Finding, warn};
use crate::pyv::strip;
use chrono::NaiveDate;
use serde_json::Value;

/// `_DATE.match(...)`: `^(\d{4})-(\d{2})(?:-(\d{2}))?$`
fn fields(s: &str) -> Option<(i32, u32, Option<u32>)> {
    let digits = |t: &str| t.len() == 2 && t.bytes().all(|b| b.is_ascii_digit());
    let b = s.as_bytes();
    if b.len() < 7 || !b[..4].iter().all(u8::is_ascii_digit) || b[4] != b'-' {
        return None;
    }
    let y: i32 = s[..4].parse().ok()?;
    match b.len() {
        7 if digits(&s[5..7]) => Some((y, s[5..7].parse().ok()?, None)),
        10 if digits(&s[5..7]) && b[7] == b'-' && digits(&s[8..10]) => {
            Some((y, s[5..7].parse().ok()?, Some(s[8..10].parse().ok()?)))
        }
        _ => None,
    }
}

fn date(y: i32, m: u32, d: u32) -> Option<NaiveDate> {
    if !(1..=9999).contains(&y) {
        return None;
    }
    NaiveDate::from_ymd_opt(y, m, d)
}

/// `parse(s)`: the review date ("YYYY-MM" is the end of that month), or None.
pub fn parse(s: &str) -> Result<Option<NaiveDate>, String> {
    let Some((y, mo, d)) = fields(strip(s)) else {
        return Ok(None);
    };
    if let Some(d) = d {
        return Ok(date(y, mo, d));
    }
    let Some(nxt) = date(y + (mo / 12) as i32, mo % 12 + 1, 1) else {
        return Ok(None);
    };
    nxt.pred_opt()
        .filter(|p| chrono::Datelike::year(p) >= 1)
        .map(Some)
        .ok_or_else(|| "OverflowError: date value out of range".to_string())
}

pub fn check(ctx: &Ctx) -> CheckResult {
    let mut out: Vec<Finding> = Vec::new();
    let copy = ctx.cfg_table("copy");
    let review = copy.get("review");
    let (ty, tm, td) = ctx.today;
    let today = NaiveDate::from_ymd_opt(ty, tm, td).ok_or("bad today")?;
    let Some(review) = review
        .filter(|r| toml_datetime(r).is_none())
        .and_then(Value::as_object)
    else {
        return Ok(out);
    };
    for (key, when) in review {
        let Some(d) = parse(&toml_str(when))? else {
            out.push(warn(
                "EXPIRY-FORMAT",
                format!(
                    "[copy.review] {key} = {} is not YYYY-MM or YYYY-MM-DD",
                    toml_repr(when)
                ),
            ));
            continue;
        };
        let entry = copy.get(key.as_str());
        if entry.is_none() {
            out.push(warn(
                "EXPIRY-KEY",
                format!("[copy.review] {key} names no [copy] key"),
            ));
        }
        if d < today {
            let shown = entry.map(toml_repr).unwrap_or_else(|| "''".into());
            out.push(warn(
                "EXPIRY-PASSED",
                format!(
                    "[copy] {key} was due for review by {}: re-read it ({shown})",
                    toml_str(when)
                ),
            ));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::parse;
    use chrono::NaiveDate;

    #[test]
    fn month_ends() {
        let d = |y, m, d| Some(NaiveDate::from_ymd_opt(y, m, d).unwrap());
        assert_eq!(parse("2027-06").unwrap(), d(2027, 6, 30));
        assert_eq!(parse("2027-12").unwrap(), d(2027, 12, 31));
        assert_eq!(parse("2027-00").unwrap(), d(2026, 12, 31));
        assert_eq!(parse("2027-13").unwrap(), d(2028, 1, 31));
        assert_eq!(parse(" 2027-02-03 ").unwrap(), d(2027, 2, 3));
        assert_eq!(parse("2027-02-30").unwrap(), None);
        assert_eq!(parse("2027-6").unwrap(), None);
    }
}
