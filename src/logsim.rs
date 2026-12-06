//! The numeric core of `scripts/data/logsim.py` and `sheets/log.py::_rows`: the ship's log positions and
//! close time. (Row text is not needed by the README; the figures port fills the rest in.)

use crate::pyv::*;
use regex::Regex;
use serde_json::Value;

pub const MAX_ENTRIES: usize = 10;
pub const MAX_RPS_PER_HOST: f64 = 2.0;

#[derive(Debug, Clone)]
pub struct Row {
    pub time: String,
    pub t: Option<i128>,
    pub log: Option<i128>,
    pub kind: String,
}

fn fnum(v: &Value, key: &str, default: f64) -> PyResult<f64> {
    if has(v, key) {
        float_of(get(v, key))
    } else {
        Ok(default)
    }
}

pub fn rate_of(profile: &Value, hosts: i128) -> PyResult<f64> {
    let mut r = fnum(profile, "rate_rps", MAX_RPS_PER_HOST)?;
    let permits = get(profile, "permits");
    let p95v = get(profile, "p95_fetch_ms");
    let p95 = if truthy(p95v) { float_of(p95v)? } else { 0.0 } / 1000.0;
    if truthy(permits) && p95 > 0.0 {
        r = r.min(float_of(permits)? / p95);
    }
    Ok(r.min(MAX_RPS_PER_HOST * (hosts.max(1) as f64)))
}

pub fn position(t: f64, profile: &Value, hosts: i128) -> PyResult<f64> {
    if t <= 0.0 {
        return Ok(0.0);
    }
    let r = rate_of(profile, hosts)?;
    let ramp = fnum(profile, "ramp_s", 0.0)?.max(0.0);
    let p = if ramp != 0.0 && t < ramp {
        r * t * t / (2.0 * ramp)
    } else {
        r * (t - ramp / 2.0)
    };
    let total = get(profile, "urls_total");
    Ok(if truthy(total) {
        p.min(float_of(total)?)
    } else {
        p
    })
}

pub fn t_complete(profile: &Value, hosts: i128) -> PyResult<Option<f64>> {
    let totalv = get(profile, "urls_total");
    if !truthy(totalv) {
        return Ok(None);
    }
    if !is_num(totalv) {
        return Err(PyErr::other("TypeError: unsupported operand type(s)"));
    }
    let total = as_f64(totalv).unwrap();
    let r = rate_of(profile, hosts)?;
    let ramp = fnum(profile, "ramp_s", 0.0)?.max(0.0);
    Ok(Some(if total >= r * ramp / 2.0 {
        total / r + ramp / 2.0
    } else {
        (2.0 * ramp * total / r).sqrt()
    }))
}

fn base_secs(start: &str) -> PyResult<i128> {
    let a = int_of_str(&char_slice(start, 0, 2))?;
    let b = int_of_str(&char_slice(start, 2, usize::MAX))?;
    Ok(a * 3600 + b * 60)
}

pub fn hhmm(start: &str, t: i128) -> PyResult<String> {
    let s = (base_secs(start)? + t).rem_euclid(86400);
    Ok(format!("{:02}{:02}", s / 3600, (s % 3600) / 60))
}

fn is_four_digits(s: &str) -> bool {
    s.chars().count() == 4 && s.chars().all(|c| c.is_ascii_digit())
}

pub fn resolve_times(
    entries: &[Value],
    profile: &Value,
    start: &str,
    hosts: i128,
) -> PyResult<Vec<Option<i128>>> {
    let base = base_secs(start)?;
    let done = t_complete(profile, hosts)?;
    let mut out = Vec::new();
    let mut prev: Option<i128> = None;
    for e in entries {
        let tm = if has(e, "time") {
            to_str(get(e, "time"))
        } else {
            String::new()
        };
        let t = if tm == "complete" {
            done.map(ceil)
        } else if tm.starts_with('+') && tm.ends_with('m') {
            let n = int_of_str(&char_slice(&tm, 1, tm.chars().count() - 1))?;
            Some(prev.unwrap_or(0) + n * 60)
        } else if tm.starts_with('+') && tm.ends_with('s') {
            let n = int_of_str(&char_slice(&tm, 1, tm.chars().count() - 1))?;
            Some(prev.unwrap_or(0) + n)
        } else if is_four_digits(&tm) {
            Some(
                int_of_str(&char_slice(&tm, 0, 2))? * 3600
                    + int_of_str(&char_slice(&tm, 2, 4))? * 60
                    - base,
            )
        } else {
            None
        };
        out.push(t);
        if t.is_some() {
            prev = t;
        }
    }
    Ok(out)
}

fn simulate(
    profile: &Value,
    entries: &[Value],
    hosts: i128,
    start: Option<&str>,
    measured: bool,
) -> PyResult<Vec<Row>> {
    if entries.len() > MAX_ENTRIES {
        return Err(PyErr::value(format!(
            "log has {} entries; the sheet refuses more than {MAX_ENTRIES}",
            entries.len()
        )));
    }
    let start: String = match start.filter(|s| !s.is_empty()) {
        Some(s) => s.to_string(),
        None => {
            let mut found: Option<String> = None;
            for e in entries {
                if get(e, "kind") == &Value::String("crawl".into()) {
                    found = Some(to_str(idx(e, "time")?));
                    break;
                }
            }
            match found.filter(|s| !s.is_empty()) {
                Some(f) => f,
                None => entries
                    .iter()
                    .map(|e| {
                        if has(e, "time") {
                            to_str(get(e, "time"))
                        } else {
                            String::new()
                        }
                    })
                    .find(|t| is_four_digits(t))
                    .unwrap_or_else(|| "0000".to_string()),
            }
        }
    };
    let done = t_complete(profile, hosts)?;
    let times = resolve_times(entries, profile, &start, hosts)?;
    let mut rows = Vec::new();
    for (e, t) in entries.iter().zip(times) {
        let kind = if has(e, "kind") {
            to_str(get(e, "kind"))
        } else {
            "out".to_string()
        };
        let mut log: Option<i128> = None;
        let mut speed_some = false;
        if let Some(tt) = t.filter(|t| *t >= 0) {
            log = Some(round_half_even(position(tt as f64, profile, hosts)?));
            if kind != "cmd" && kind != "crawl" && done.is_none_or(|d| (tt as f64) < d) {
                speed_some = true;
            }
        }
        let _ = speed_some;
        if measured && has(e, "log") {
            let l = get(e, "log");
            log = if l.is_null() {
                None
            } else if is_num(l) {
                Some(int_of(l)?)
            } else {
                return Err(PyErr::other("TypeError: unsupported log value"));
            };
        }
        let time = match t {
            Some(tt) => hhmm(&start, tt)?,
            None => {
                if has(e, "time") {
                    to_str(get(e, "time"))
                } else {
                    String::new()
                }
            }
        };
        rows.push(Row { time, t, log, kind });
    }
    Ok(rows)
}

/// `sheets/log.py::_rows`: (rows, sign-off HHMM, start).
pub fn rows(log: &Value) -> PyResult<(Vec<Row>, String, String)> {
    let profile = get(log, "profile");
    let entries = list(get(log, "entries"));
    let hosts = if truthy(get(log, "hosts")) {
        int_of(get(log, "hosts"))?
    } else {
        1
    };
    let start_v = get(log, "start");
    let start_s = if truthy(start_v) {
        Some(to_str(start_v))
    } else {
        None
    };
    let measured = truthy(get(log, "measured"));
    let rows = simulate(profile, entries, hosts, start_s.as_deref(), measured)?;
    let start = match start_s {
        Some(s) => s,
        None => rows
            .iter()
            .find(|r| r.t == Some(0))
            .map(|r| r.time.clone())
            .or_else(|| rows.first().map(|r| r.time.clone()))
            .unwrap_or_else(|| "0000".into()),
    };
    let so = get(log, "signoff");
    let tm = if has(so, "time") {
        to_str(get(so, "time"))
    } else {
        String::new()
    };
    let last_t = rows.iter().filter_map(|r| r.t).max().unwrap_or(0);
    let four = Regex::new(r"^[0-9]{4}$").unwrap();
    let close = if four.is_match(&tm) {
        tm
    } else if tm.starts_with('+') && tm.ends_with('m') {
        let n = int_of_str(&char_slice(&tm, 1, tm.chars().count() - 1))?;
        hhmm(&start, last_t + n * 60)?
    } else {
        hhmm(&start, last_t)?
    };
    Ok((rows, close, start))
}
