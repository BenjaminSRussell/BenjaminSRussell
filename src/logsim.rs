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

// ---------------------------------------------------------------- check_log (the gate's half of logsim.py)
//
// A faithful port of `check_log` and the parts of `simulate` it runs, with Python's dynamic typing: stored
// numbers stay JSON values, and every exception the Python would raise is raised here (a `ValueError` inside
// `simulate` becomes a finding, anything else crashes the plug-in).

mod gate {
    use crate::pyfmt::fixed;
    use crate::pyops::{self as py, eq};
    use crate::pyv::{PyErr, PyResult, char_slice, int_of_str, repr, to_str, truthy, type_name};
    use regex::Regex;
    use serde_json::Value;
    use std::sync::LazyLock;

    const MAX_ENTRIES: usize = super::MAX_ENTRIES;
    const MAX_RPS: f64 = super::MAX_RPS_PER_HOST;
    const KINDS: [&str; 7] = ["cmd", "out", "crawl", "health", "remark", "beat", "watch"];
    const SOURCES: [&str; 3] = ["computed", "session", "cc-index"];
    static BANNED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)example\.com").unwrap());

    fn type_err(m: String) -> PyErr {
        PyErr::other(format!("TypeError: {m}"))
    }

    fn fval(f: f64) -> Value {
        py::val(crate::pyfmt::Num::F(f))
    }

    fn get<'a>(d: &'a Value, k: &str) -> PyResult<&'a Value> {
        py::get(d, k)
    }

    /// `math.ceil(f)` as an int.
    fn ceil(f: f64) -> PyResult<i128> {
        if f.is_nan() {
            Err(PyErr::value("cannot convert float NaN to integer"))
        } else if f.is_infinite() {
            Err(PyErr::other(
                "OverflowError: cannot convert float infinity to integer",
            ))
        } else {
            Ok(f.ceil() as i128)
        }
    }

    /// `a / b` for Python numbers (a float result).
    fn div(a: &Value, b: f64) -> PyResult<f64> {
        let x = py::num(a).ok_or_else(|| {
            type_err(format!(
                "unsupported operand type(s) for /: '{}' and 'float'",
                type_name(a)
            ))
        })?;
        if b == 0.0 {
            return Err(PyErr::other("ZeroDivisionError: float division by zero"));
        }
        Ok(x.f() / b)
    }

    fn fdiv(a: f64, b: f64) -> PyResult<f64> {
        if b == 0.0 {
            return Err(PyErr::other("ZeroDivisionError: float division by zero"));
        }
        Ok(a / b)
    }

    /// `min(a, b)` / `max(a, b)` on floats: the first unless the second is strictly smaller / larger.
    fn fmin(a: f64, b: f64) -> f64 {
        if b < a { b } else { a }
    }
    fn fmax(a: f64, b: f64) -> f64 {
        if b > a { b } else { a }
    }

    fn rate_of(profile: &Value, hosts: i128) -> PyResult<f64> {
        let mut r = py::float(py::get_or(profile, "rate_rps", &fval(MAX_RPS))?)?;
        let permits = get(profile, "permits")?;
        let p95 = py::float(py::or(get(profile, "p95_fetch_ms")?, &Value::from(0)))? / 1000.0;
        if truthy(permits) && p95 > 0.0 {
            r = fmin(r, div(permits, p95)?);
        }
        Ok(fmin(r, MAX_RPS * (hosts.max(1) as f64)))
    }

    fn ramp_of(profile: &Value) -> PyResult<f64> {
        Ok(fmax(
            0.0,
            py::float(py::get_or(profile, "ramp_s", &Value::from(0))?)?,
        ))
    }

    fn position(t: i128, profile: &Value, hosts: i128) -> PyResult<f64> {
        if t <= 0 {
            return Ok(0.0);
        }
        let r = rate_of(profile, hosts)?;
        let ramp = ramp_of(profile)?;
        let tf = t as f64;
        let p = if ramp != 0.0 && tf < ramp {
            r * tf * tf / (2.0 * ramp)
        } else {
            r * (tf - ramp / 2.0)
        };
        let total = get(profile, "urls_total")?;
        Ok(if truthy(total) {
            fmin(p, py::float(total)?)
        } else {
            p
        })
    }

    fn t_complete(profile: &Value, hosts: i128) -> PyResult<Option<f64>> {
        let total = get(profile, "urls_total")?;
        if !truthy(total) {
            return Ok(None);
        }
        let r = rate_of(profile, hosts)?;
        let ramp = ramp_of(profile)?;
        Ok(Some(if py::ge(total, &fval(r * ramp / 2.0))? {
            div(total, r)? + ramp / 2.0
        } else {
            let x = fdiv(2.0 * ramp * py::num(total).unwrap().f(), r)?;
            if x < 0.0 {
                return Err(PyErr::value("math domain error"));
            }
            x.sqrt()
        }))
    }

    fn in_flight(profile: &Value, hosts: i128) -> PyResult<Option<i128>> {
        let p95 = get(profile, "p95_fetch_ms")?;
        if p95.is_null() {
            return Ok(None);
        }
        let r = rate_of(profile, hosts)?;
        Ok(Some(ceil(r * py::float(p95)? / 1000.0)?))
    }

    /// `wind(profile)`, run for its exceptions only.
    fn wind(profile: &Value) -> PyResult<()> {
        let keys = ["timeout_ratio", "failed_ratio", "r429_ratio"];
        if !keys.iter().any(|k| crate::pyv::has(profile, k)) {
            return Ok(());
        }
        for k in keys {
            py::float(py::get_or(profile, k, &Value::from(0))?)?;
        }
        Ok(())
    }

    /// `start[a:b]` for the start time.
    fn slice(v: &Value, a: usize, b: usize) -> PyResult<String> {
        match v {
            Value::String(s) => Ok(char_slice(s, a, b)),
            Value::Array(_) => Err(type_err(
                "int() argument must be a string, a bytes-like object or a real number, not 'list'"
                    .into(),
            )),
            Value::Object(_) => Err(type_err("unhashable type: 'slice'".into())),
            _ => Err(type_err(format!(
                "'{}' object is not subscriptable",
                type_name(v)
            ))),
        }
    }

    fn is_four_digits(s: &str) -> bool {
        s.chars().count() == 4 && s.chars().all(|c| c.is_ascii_digit())
    }

    fn time_str(e: &Value) -> PyResult<String> {
        Ok(to_str(py::get_or(e, "time", &Value::from(""))?))
    }

    fn resolve_times(
        entries: &[Value],
        profile: &Value,
        start: &Value,
        hosts: i128,
    ) -> PyResult<Vec<Option<i128>>> {
        let base = int_of_str(&slice(start, 0, 2)?)? * 3600
            + int_of_str(&slice(start, 2, usize::MAX)?)? * 60;
        let done = t_complete(profile, hosts)?;
        let mut out = Vec::new();
        let mut prev: Option<i128> = None;
        for e in entries {
            let tm = time_str(e)?;
            let n = tm.chars().count();
            let t = if tm == "complete" {
                match done {
                    Some(d) => Some(ceil(d)?),
                    None => None,
                }
            } else if tm.starts_with('+') && tm.ends_with('m') {
                Some(prev.unwrap_or(0) + int_of_str(&char_slice(&tm, 1, n - 1))? * 60)
            } else if tm.starts_with('+') && tm.ends_with('s') {
                Some(prev.unwrap_or(0) + int_of_str(&char_slice(&tm, 1, n - 1))?)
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

    /// `f"{v:,}"`.
    fn comma(v: &Value) -> PyResult<()> {
        match v {
            Value::Number(_) | Value::Bool(_) => Ok(()),
            Value::String(_) => Err(PyErr::value("Cannot specify ',' with 's'.")),
            _ => Err(type_err(format!(
                "unsupported format string passed to {}.__format__",
                type_name(v)
            ))),
        }
    }

    /// `health_text(profile, log, inflight)`, run for its exceptions only.
    fn health_text(profile: &Value, log: &Value) -> PyResult<()> {
        comma(log)?;
        if crate::pyv::has(profile, "timeout_ratio") || crate::pyv::has(profile, "failed_ratio") {
            py::float(py::get_or(profile, "timeout_ratio", &Value::from(0))?)?;
            py::float(py::get_or(profile, "failed_ratio", &Value::from(0))?)?;
        }
        for k in ["p95_fetch_ms", "wal_fsync_p95_ms"] {
            if !get(profile, k)?.is_null() {
                py::int(py::index(profile, k)?)?;
            }
        }
        let permits = get(profile, "permits")?;
        if truthy(permits) {
            py::int(permits)?;
        }
        Ok(())
    }

    pub struct Row {
        pub t: Option<i128>,
        pub kind: Value,
        pub log: Value,
        pub speed: Value,
    }

    fn simulate(
        profile: &Value,
        entries: &[Value],
        hosts: i128,
        start: &Value,
        measured: bool,
    ) -> PyResult<Vec<Row>> {
        if entries.len() > MAX_ENTRIES {
            return Err(PyErr::value(format!(
                "log has {} entries; the sheet refuses more than {MAX_ENTRIES}",
                entries.len()
            )));
        }
        let start: Value = if truthy(start) {
            start.clone()
        } else {
            let mut found: Option<String> = None;
            for e in entries {
                if eq(get(e, "kind")?, &Value::from("crawl")) {
                    found = Some(to_str(py::index(e, "time")?));
                    break;
                }
            }
            match found.filter(|s| !s.is_empty()) {
                Some(f) => Value::from(f),
                None => {
                    let mut four = None;
                    for e in entries {
                        let t = time_str(e)?;
                        if is_four_digits(&t) {
                            four = Some(t);
                            break;
                        }
                    }
                    Value::from(four.unwrap_or_else(|| "0000".into()))
                }
            }
        };
        let r = rate_of(profile, hosts)?;
        let done = t_complete(profile, hosts)?;
        let flight = in_flight(profile, hosts)?;
        wind(profile)?;
        let times = resolve_times(entries, profile, &start, hosts)?;
        let mut rows = Vec::new();
        for (e, t) in entries.iter().zip(times) {
            let kind = py::get_or(e, "kind", &Value::from("out"))?.clone();
            let mut log = Value::Null;
            let mut speed = Value::Null;
            if let Some(tt) = t.filter(|t| *t >= 0) {
                let p = position(tt, profile, hosts)?;
                if !p.is_finite() {
                    return Err(if p.is_nan() {
                        PyErr::value("cannot convert float NaN to integer")
                    } else {
                        PyErr::other("OverflowError: cannot convert float infinity to integer")
                    });
                }
                log = Value::from(p.round_ties_even() as i64);
                let k_out = !(eq(&kind, &"cmd".into()) || eq(&kind, &"crawl".into()));
                if k_out {
                    match done {
                        Some(d) if (tt as f64) >= d => {
                            if tt == ceil(d)? {
                                speed = fval(0.0);
                            }
                        }
                        _ => speed = fval(r),
                    }
                }
            }
            if measured {
                log = py::get_or(e, "log", &log)?.clone();
                speed = py::get_or(e, "speed", &speed)?.clone();
            }
            if let Some(d) = done.filter(|d| *d != 0.0)
                && d.is_infinite()
            {
                return Err(PyErr::other(
                    "OverflowError: cannot convert float infinity to integer",
                ));
            }
            let text = py::or(get(e, "text")?, &Value::String(String::new())).clone();
            if eq(&kind, &"health".into()) && !truthy(&text) {
                health_text(profile, py::or(&log, &Value::from(0)))?;
            } else if !text.is_string() {
                return Err(type_err(format!(
                    "expected string or bytes-like object, got '{}'",
                    type_name(&text)
                )));
            }
            if flight.is_some() && !speed.is_null() {
                py::gt(&speed, &Value::from(0))?;
            }
            rows.push(Row {
                t,
                kind,
                log,
                speed,
            });
        }
        Ok(rows)
    }

    /// `prev.speed * dt * 1.02`.
    fn cap_of(speed: &Value, dt: i128) -> PyResult<f64> {
        match py::num(speed) {
            Some(crate::pyfmt::Num::I(i)) => Ok((i as i128 * dt) as f64 * 1.02),
            Some(crate::pyfmt::Num::F(f)) => Ok(f * dt as f64 * 1.02),
            None => match speed {
                Value::String(_) | Value::Array(_) => Err(type_err(
                    "can't multiply sequence by non-int of type 'float'".into(),
                )),
                _ => Err(type_err(format!(
                    "unsupported operand type(s) for *: '{}' and 'int'",
                    type_name(speed)
                ))),
            },
        }
    }

    /// `check_log(log)`: every violated rule as one line.
    pub fn check_log(log: &Value) -> PyResult<Vec<String>> {
        let mut errs: Vec<String> = Vec::new();
        let empty_obj = Value::Object(Default::default());
        let empty_list = Value::Array(Vec::new());
        if !eq(get(log, "schema")?, &Value::from(2)) {
            errs.push("schema must be 2".into());
        }
        let src = get(log, "source")?;
        let measured = truthy(get(log, "measured")?);
        if !SOURCES.iter().any(|s| eq(src, &Value::from(*s))) {
            errs.push(format!(
                "source must be one of ('computed', 'session', 'cc-index'), got {}",
                repr(src)
            ));
        }
        if eq(src, &"computed".into()) && measured {
            errs.push("source computed cannot be measured:true".into());
        }
        if (eq(src, &"session".into()) || eq(src, &"cc-index".into())) && !measured {
            errs.push(format!("source {} must be measured:true", to_str(src)));
        }
        let machine = py::or(get(log, "machine")?, &empty_obj);
        let cores = get(machine, "cores")?;
        if !cores.is_null() {
            let is_int = cores.is_boolean() || cores.is_i64() || cores.is_u64();
            if !is_int || py::lt(cores, &Value::from(1))? {
                errs.push("machine.cores must be a positive integer or null".into());
            }
        }
        let profile = py::or(get(log, "profile")?, &empty_obj);
        let hosts = py::int(py::or(get(log, "hosts")?, &Value::from(1)))?;
        if hosts < 1 {
            errs.push("hosts must be ≥ 1".into());
        }
        if !cores.is_null() && !eq(get(profile, "shards")?, cores) {
            errs.push(format!(
                "profile.shards {} != machine.cores {} (decision 14)",
                to_str(get(profile, "shards")?),
                to_str(cores)
            ));
        }
        let entries_v = py::or(get(log, "entries")?, &empty_list);
        let n = py::len(entries_v)?;
        if n > MAX_ENTRIES {
            errs.push(format!("{n} entries > {MAX_ENTRIES}"));
        }
        let entries = py::iter(entries_v)?;
        for (i, e) in entries.iter().enumerate() {
            let kind = get(e, "kind")?;
            if !KINDS.iter().any(|k| eq(kind, &Value::from(*k))) {
                errs.push(format!("entries[{i}].kind {} invalid", repr(kind)));
            }
            if BANNED.is_match(&to_str(py::get_or(e, "text", &Value::from(""))?)) {
                errs.push(format!("entries[{i}] mentions example.com"));
            }
            if !measured
                && ["log", "speed", "position", "wind", "inflight"]
                    .iter()
                    .any(|k| crate::pyv::has(e, k))
            {
                errs.push(format!("entries[{i}] stores numbers while measured:false"));
            }
        }
        if BANNED.is_match(&to_str(py::get_or(log, "target", &Value::from(""))?)) {
            errs.push("target is example.com".into());
        }
        let r = py::float(py::get_or(profile, "rate_rps", &Value::from(0))?)?;
        if r > MAX_RPS * hosts as f64 {
            errs.push(format!(
                "profile.rate_rps {} > 2.0·hosts",
                crate::pyv::float_repr(r)
            ));
        }
        let permits = get(profile, "permits")?;
        let p95 = py::float(py::or(get(profile, "p95_fetch_ms")?, &Value::from(0)))? / 1000.0;
        let flight = in_flight(profile, hosts)?;
        if let (true, Some(fl)) = (truthy(permits), flight) {
            let allowed = py::int(permits)?.min(ceil(rate_of(profile, hosts)? * p95)? + 1);
            if fl > allowed {
                errs.push(format!("in_flight {fl} > {allowed}"));
            }
        }
        let rows = match simulate(profile, &entries, hosts, get(log, "start")?, measured) {
            Ok(r) => r,
            Err(PyErr::Value(m)) => {
                errs.push(m);
                Vec::new()
            }
            Err(e) => return Err(e),
        };
        let cap_all = MAX_RPS * hosts as f64;
        let mut prev: Option<&Row> = None;
        for (i, row) in rows.iter().enumerate() {
            if !row.speed.is_null() && py::gt(&row.speed, &fval(cap_all))? {
                errs.push(format!(
                    "entries[{i}] speed {} > 2.0·hosts",
                    to_str(&row.speed)
                ));
            }
            if let Some(p) = prev.filter(|p| !row.log.is_null() && !p.log.is_null()) {
                if py::lt(&row.log, &p.log)? {
                    errs.push(format!(
                        "entries[{i}] position {} < previous {}",
                        to_str(&row.log),
                        to_str(&p.log)
                    ));
                }
                if let (Some(rt), Some(pt)) = (row.t, p.t)
                    && rt > pt
                {
                    let dt = rt - pt;
                    let mut cap = if p.speed.is_null() {
                        cap_all * dt as f64 * 1.02
                    } else {
                        cap_of(&p.speed, dt)?
                    };
                    if measured {
                        cap = fmax(cap, cap_all * dt as f64 * 1.02);
                    }
                    let d = py::sub(&row.log, &p.log)?;
                    if py::gt(&d, &fval(cap + 1.0))? {
                        errs.push(format!(
                            "entries[{i}] Δposition {} > rate·Δt·1.02 = {}",
                            to_str(&d),
                            fixed(cap, 0)
                        ));
                    }
                }
            }
            if measured
                && !(eq(&row.kind, &"cmd".into()) || eq(&row.kind, &"crawl".into()))
                && row.t.is_some_and(|t| t >= 0)
                && !crate::pyv::has(&entries[i], "log")
            {
                errs.push(format!("entries[{i}] measured:true but no stored log"));
            }
            if !row.log.is_null() {
                prev = Some(row);
            }
        }
        Ok(errs)
    }
}

pub use gate::check_log;
