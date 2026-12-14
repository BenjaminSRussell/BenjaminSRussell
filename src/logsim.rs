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

fn simulate_core(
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
    let rows = simulate_core(profile, entries, hosts, start_s.as_deref(), measured)?;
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

    pub(super) fn fval(f: f64) -> Value {
        py::val(crate::pyfmt::Num::F(f))
    }

    fn get<'a>(d: &'a Value, k: &str) -> PyResult<&'a Value> {
        py::get(d, k)
    }

    /// `math.ceil(f)` as an int.
    pub(super) fn ceil(f: f64) -> PyResult<i128> {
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

    pub(super) fn rate_of(profile: &Value, hosts: i128) -> PyResult<f64> {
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

    pub(super) fn position(t: i128, profile: &Value, hosts: i128) -> PyResult<f64> {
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

    pub(super) fn t_complete(profile: &Value, hosts: i128) -> PyResult<Option<f64>> {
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

    pub(super) fn in_flight(profile: &Value, hosts: i128) -> PyResult<Option<i128>> {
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
    pub(super) fn slice(v: &Value, a: usize, b: usize) -> PyResult<String> {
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

    pub(super) fn resolve_times(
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

// ---------------------------------------------------------------- the rest of logsim.py (build_stats, the sheets)
//
// `simulate` with the row text, `fill`, `health_text`, `wind`, `elapsed_label`, `rows_to_dict` and `default_log`,
// over the gate's Python-exact arithmetic. Stored numbers stay JSON values, as in the Python.

use crate::pyfmt::float_value;
use crate::pyops as py;
use serde_json::{Map, json};

/// `logsim.Row` with every field: `kind`, `log`, `speed` and `wind` are whatever the entry or the arithmetic
/// gave (a measured log keeps its stored values verbatim).
#[derive(Debug, Clone, PartialEq)]
pub struct LogRow {
    pub time: String,
    pub t: Option<i128>,
    pub kind: Value,
    pub text: String,
    pub log: Value,
    pub speed: Value,
    pub wind: Value,
    pub in_flight: Option<i128>,
}

fn int_value(i: i128) -> Value {
    match i64::try_from(i) {
        Ok(x) => Value::from(x),
        Err(_) => match u64::try_from(i) {
            Ok(u) => Value::from(u),
            Err(_) => float_value(i as f64),
        },
    }
}

fn type_err(m: String) -> PyErr {
    PyErr::other(format!("TypeError: {m}"))
}

/// `in_flight(profile, hosts)`: `ceil(rate × p95)`, Little's law; `None` without a p95.
pub fn in_flight(profile: &Value, hosts: i128) -> PyResult<Option<i128>> {
    gate::in_flight(profile, hosts)
}

/// `wind(profile)`: the WIND column from the measured ratios; `""` when the profile carries none.
pub fn wind(profile: &Value) -> PyResult<String> {
    let keys = ["timeout_ratio", "failed_ratio", "r429_ratio"];
    let mut any = false;
    for k in keys {
        if py::has_key(profile, k)? {
            any = true;
            break;
        }
    }
    if !any {
        return Ok(String::new());
    }
    let zero = Value::from(0);
    let timeout = py::float(py::get_or(profile, "timeout_ratio", &zero)?)?;
    let failed = py::float(py::get_or(profile, "failed_ratio", &zero)?)?;
    let r429 = py::float(py::get_or(profile, "r429_ratio", &zero)?)?;
    // max(a, b, c): the first of the largest (NaN never compares greater).
    let mut m = timeout;
    for x in [failed, r429] {
        if x > m {
            m = x;
        }
    }
    Ok(if r429 >= 0.01 {
        "fresh · 429s"
    } else if m >= 0.01 {
        "fresh"
    } else if timeout == 0.0 && r429 == 0.0 && failed == 0.0 {
        "calm"
    } else {
        "light"
    }
    .to_string())
}

/// `elapsed_label(seconds)`: `"1h 44m"` or `"3m 05s"`.
pub fn elapsed_label(seconds: f64) -> PyResult<String> {
    if seconds.is_nan() {
        return Err(PyErr::value("cannot convert float NaN to integer"));
    }
    if seconds.is_infinite() {
        return Err(PyErr::other(
            "OverflowError: cannot convert float infinity to integer",
        ));
    }
    let s = seconds.round_ties_even() as i128;
    let (h, m) = (s.div_euclid(3600), s.rem_euclid(3600).div_euclid(60));
    Ok(if h != 0 {
        format!("{h}h {m:02}m")
    } else {
        format!("{m}m {:02}s", s.rem_euclid(60))
    })
}

/// Digits of a formatted number with `,` between thousands in its leading integer part.
fn group_leading(s: &str) -> String {
    let (sign, body) = match s.strip_prefix('-') {
        Some(b) => ("-", b),
        None => ("", s),
    };
    let n = body.chars().take_while(|c| c.is_ascii_digit()).count();
    if n == 0 {
        return s.to_string();
    }
    let digits = &body[..n];
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (n - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    format!("{sign}{out}{}", &body[n..])
}

/// `f"{v:,}"`.
fn comma(v: &Value) -> PyResult<String> {
    match v {
        Value::Bool(b) => Ok((*b as i32).to_string()),
        Value::Number(_) => Ok(group_leading(&to_str(v))),
        Value::String(_) => Err(PyErr::value("Cannot specify ',' with 's'.")),
        _ => Err(type_err(format!(
            "unsupported format string passed to {}.__format__",
            type_name(v)
        ))),
    }
}

fn is_py_int(v: &Value) -> bool {
    v.is_boolean() || v.is_i64() || v.is_u64()
}

/// `fill(text, ctx)`: `{key}` replaced by `ctx[key]` (thousands-grouped for the counts) unless it is `None`.
pub fn fill(text: &Value, ctx: &Map<String, Value>) -> PyResult<String> {
    static FIELD: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"\{(\w+)\}").unwrap());
    let Value::String(text) = text else {
        return Err(type_err(format!(
            "expected string or bytes-like object, got '{}'",
            type_name(text)
        )));
    };
    let mut out = String::new();
    let mut last = 0;
    for c in FIELD.captures_iter(text) {
        let m = c.get(0).unwrap();
        let key = &c[1];
        out.push_str(&text[last..m.start()]);
        last = m.end();
        match ctx.get(key) {
            None | Some(Value::Null) => out.push_str(m.as_str()),
            Some(v) => {
                if is_py_int(v) && ["log", "urls_total", "permits", "fetched"].contains(&key) {
                    out.push_str(&comma(v)?);
                } else {
                    out.push_str(&to_str(v));
                }
            }
        }
    }
    out.push_str(&text[last..]);
    Ok(out)
}

/// `health_text(profile, log, inflight)`: the position and the permits, plus what a measured p95 brings.
pub fn health_text(profile: &Value, log: &Value, inflight: Option<i128>) -> PyResult<String> {
    let mut parts = vec![format!("fetched {}", comma(log)?)];
    let zero = Value::from(0);
    if py::has_key(profile, "timeout_ratio")? || py::has_key(profile, "failed_ratio")? {
        let t = py::float(py::get_or(profile, "timeout_ratio", &zero)?)?;
        parts.push(format!("timeout {}", py::pct(&float_value(t), 0)?));
        let f = py::float(py::get_or(profile, "failed_ratio", &zero)?)?;
        parts.push(format!("failed {}", py::pct(&float_value(f), 1)?));
    }
    if !py::get(profile, "p95_fetch_ms")?.is_null() {
        let v = py::int(py::index(profile, "p95_fetch_ms")?)?;
        parts.push(format!("p95 {v} ms"));
    }
    if !py::get(profile, "wal_fsync_p95_ms")?.is_null() {
        let v = py::int(py::index(profile, "wal_fsync_p95_ms")?)?;
        parts.push(format!("wal fsync {v} ms"));
    }
    let permits = py::get(profile, "permits")?;
    if truthy(permits) {
        let p = group_thousands(py::int(permits)?);
        parts.push(match inflight {
            Some(i) => format!("{i} of {p} permits"),
            None => format!("{p} permits"),
        });
    }
    Ok(parts.join(" · "))
}

/// `simulate(profile, entries, hosts, start, context, measured)`: one row per entry. `start` is the Python
/// argument as given (`None` or a falsy value means "from the entries").
pub fn simulate(
    profile: &Value,
    entries: &[Value],
    hosts: i128,
    start: &Value,
    context: Option<&Map<String, Value>>,
    measured: bool,
) -> PyResult<Vec<LogRow>> {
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
            if py::eq(py::get(e, "kind")?, &Value::from("crawl")) {
                found = Some(to_str(py::index(e, "time")?));
                break;
            }
        }
        match found.filter(|s| !s.is_empty()) {
            Some(f) => Value::from(f),
            None => {
                let mut four = None;
                for e in entries {
                    let t = to_str(py::get_or(e, "time", &Value::from(""))?);
                    if is_four_digits(&t) {
                        four = Some(t);
                        break;
                    }
                }
                Value::from(four.unwrap_or_else(|| "0000".into()))
            }
        }
    };
    let r = gate::rate_of(profile, hosts)?;
    let done = gate::t_complete(profile, hosts)?;
    let flight = gate::in_flight(profile, hosts)?;
    let w = wind(profile)?;
    let times = gate::resolve_times(entries, profile, &start, hosts)?;
    // resolve_times sliced `start` and read two ints from it, so it is a string here.
    let start_s = to_str(&start);
    let empty = Map::new();
    let context = context.unwrap_or(&empty);
    let mut rows = Vec::new();
    for (e, t) in entries.iter().zip(times) {
        let kind = py::get_or(e, "kind", &Value::from("out"))?.clone();
        let mut log = Value::Null;
        let mut speed = Value::Null;
        let mut rw = Value::Null;
        if let Some(tt) = t.filter(|t| *t >= 0) {
            let p = gate::position(tt, profile, hosts)?;
            if p.is_nan() {
                return Err(PyErr::value("cannot convert float NaN to integer"));
            }
            if p.is_infinite() {
                return Err(PyErr::other(
                    "OverflowError: cannot convert float infinity to integer",
                ));
            }
            log = int_value(p.round_ties_even() as i128);
            if !(py::eq(&kind, &"cmd".into()) || py::eq(&kind, &"crawl".into())) {
                match done {
                    Some(d) if (tt as f64) >= d || d.is_nan() => {
                        if tt == gate::ceil(d)? {
                            speed = float_value(0.0);
                        }
                    }
                    _ => speed = float_value(r),
                }
                if !speed.is_null() {
                    rw = Value::from(w.clone());
                }
            }
        }
        if measured {
            log = py::get_or(e, "log", &log)?.clone();
            speed = py::get_or(e, "speed", &speed)?.clone();
            rw = py::get_or(e, "wind", &rw)?.clone();
        }
        let elapsed = match done {
            Some(d) if d != 0.0 => Value::from(elapsed_label(d)?),
            _ => Value::Null,
        };
        let mut ctx = context.clone();
        for (k, v) in [
            ("log", log.clone()),
            ("elapsed", elapsed),
            ("in_flight", flight.map_or(Value::Null, int_value)),
            ("permits", py::get(profile, "permits")?.clone()),
            ("shards", py::get(profile, "shards")?.clone()),
            ("hosts", int_value(hosts)),
            ("urls_total", py::get(profile, "urls_total")?.clone()),
            ("speed", speed.clone()),
        ] {
            ctx.insert(k.to_string(), v);
        }
        let mut text = py::or(py::get(e, "text")?, &Value::String(String::new())).clone();
        if py::eq(&kind, &"health".into()) && !truthy(&text) {
            text = Value::String(health_text(profile, py::or(&log, &Value::from(0)), flight)?);
        }
        let text = fill(&text, &ctx)?;
        let time = match t {
            Some(tt) => hhmm(&start_s, tt)?,
            None => to_str(py::get_or(e, "time", &Value::from(""))?),
        };
        let row_flight = match flight {
            Some(f) if !speed.is_null() && py::gt(&speed, &Value::from(0))? => Some(f),
            _ => None,
        };
        rows.push(LogRow {
            time,
            t,
            kind,
            text,
            log,
            speed,
            wind: if truthy(&rw) { rw } else { Value::Null },
            in_flight: row_flight,
        });
    }
    Ok(rows)
}

/// `rows_to_dict(rows)`: `Row._asdict()` for each, in field order.
pub fn rows_to_dict(rows: &[LogRow]) -> Value {
    Value::Array(
        rows.iter()
            .map(|r| {
                json!({
                    "time": r.time,
                    "t": r.t.map_or(Value::Null, int_value),
                    "kind": r.kind,
                    "text": r.text,
                    "log": r.log,
                    "speed": r.speed,
                    "wind": r.wind,
                    "in_flight": r.in_flight.map_or(Value::Null, int_value),
                })
            })
            .collect(),
    )
}

/// `default_log(version, date, cores, host, target)`: assets/log.json v2, source "computed". The arguments are
/// the Python values as given (`cores` defaults to 8 and `host` to `None` there; pass those for the defaults).
pub fn default_log(
    version: &Value,
    date: &Value,
    cores: &Value,
    host: &Value,
    target: &str,
) -> Value {
    let shards = if truthy(cores) {
        cores.clone()
    } else {
        Value::from(8)
    };
    let version_s = to_str(version);
    json!({
        "schema": 2,
        "vessel": "rustmapper",
        "version": version,
        "target": target,
        "hosts": 1,
        "date": date,
        "measured": false,
        "source": "computed",
        "machine": {"cores": cores, "host": host},
        "profile": {"rate_rps": float_value(2.0), "ramp_s": 10, "urls_total": 12440, "permits": 512, "shards": shards},
        "start": "1403",
        "entries": [
            {"time": "1402", "kind": "cmd", "text": "pip install rustmapper"},
            {"time": "1402", "kind": "out", "text": format!("Successfully installed rustmapper-{version_s}")},
            {"time": "1403", "kind": "crawl", "text": format!("rustmapper crawl --start-url {target} --workers 512")},
            {"time": "1403", "kind": "out",
             "text": "seeded · sitemap · {hosts} host · robots.txt read · delay 0.5 s · frontier {shards} shards · wal on"},
            {"time": "1405", "kind": "health"},
            {"time": "1430", "kind": "remark", "text": "remarks · nothing to report"},
            {"time": "1431", "kind": "beat", "text": "Nothing on fire."},
            {"time": "complete", "kind": "out", "text": "crawl complete · plateau · {log} urls"},
            {"time": "+2m", "kind": "cmd", "text": "rustmapper export-sitemap --data-dir ./data --output sitemap.xml"},
            {"time": "+0m", "kind": "out", "text": "wrote sitemap.xml · {log} urls"},
        ],
        "signoff": {"text": "Log closed", "time": "+2m", "initials": "B.S.R."},
        "heartbeat": {"template": "{HHMM} UTC · watch kept by cron · {commits} commits · {repos} repositories"},
    })
}

/// `default_log`'s Python default target.
pub const DEFAULT_TARGET: &str = "http://127.0.0.1:8080";
