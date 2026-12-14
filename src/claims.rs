//! `scripts/data/claims.py`: figures about the code (workers, shards, scrape interval) that are not
//! measurements of Ben. `measured` is true only when the toml says so and a `source` and `sha` are given.
//!
//! Dicts stay `serde_json::Value`s (insertion-ordered) so `stats.json` keeps Python's key order.

use crate::pyops as py;
use crate::pyv::{PyErr, PyResult, strip, to_str, truthy, type_name};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

/// check 10: a claim may print upright only with measured:true and a source + sha.
pub fn upright_ok(claim: &Value) -> PyResult<bool> {
    let g = |k: &str| crate::pyops::get(claim, k).map(truthy);
    Ok(g("measured")? && g("source")? && g("sha")?)
}

/// `claims.DEFAULTS`, in the Python's order.
pub fn defaults() -> Value {
    json!({
        "workers": {"value": "256–1024", "unit": "permits", "source": "Rust-sitemap:src/governor.rs", "sha": null,
                    "measured": false},
        "shards": {"value": "num_cpus", "unit": "shards", "source": "Rust-sitemap:src/frontier.rs", "sha": null,
                   "measured": false},
        "scrape_interval": {"value": null, "unit": "s", "source": null, "sha": null, "measured": false},
    })
}

/// `raw.get(k) or None`.
fn or_none(raw: &Value, k: &str) -> PyResult<Value> {
    let v = py::get(raw, k)?;
    Ok(if truthy(v) { v.clone() } else { Value::Null })
}

/// `normalize(cid, raw)`.
pub fn normalize(_cid: &str, raw: &Value) -> PyResult<Value> {
    let src = or_none(raw, "source")?;
    let sha = or_none(raw, "sha")?;
    let measured = truthy(py::get(raw, "measured")?) && truthy(&src) && truthy(&sha);
    let value = py::get(raw, "value")?;
    let value = if py::eq(value, &Value::from("")) {
        Value::Null
    } else {
        value.clone()
    };
    Ok(
        json!({"value": value, "unit": or_none(raw, "unit")?, "source": src, "sha": sha, "measured": measured}),
    )
}

/// `claims(cfg)` for a loaded chart.toml (as JSON). The Python's `cfg=None` (load chart.toml) is the caller's:
/// pass the loaded table, or `{}` when it is missing or malformed.
pub fn claims(cfg: &Value) -> PyResult<Value> {
    let empty = Value::Object(Map::new());
    let cfg = py::or(cfg, &empty);
    let sec = py::or(py::get(cfg, "claims")?, &empty);
    let mut out = Map::new();
    if let Value::Object(d) = defaults() {
        for (cid, raw) in &d {
            out.insert(cid.clone(), normalize(cid, raw)?);
        }
    }
    let Value::Object(sec) = sec else {
        return Err(PyErr::other(format!(
            "AttributeError: '{}' object has no attribute 'items'",
            type_name(sec)
        )));
    };
    for (cid, raw) in sec {
        if raw.is_object() {
            out.insert(cid.clone(), normalize(cid, raw)?);
        }
    }
    Ok(Value::Object(out))
}

// ---------------------------------------------------------------- scrape_interval, read from the file it cites

fn too_big() -> PyErr {
    PyErr::other("OverflowError: int too large for this port")
}

/// Python's `int(s)` on the digits `\d+` matched (any Unicode decimal digit).
fn digits_value(s: &str) -> Option<i128> {
    let mut n: i128 = 0;
    for c in s.chars() {
        let d = unicode_digit(c)?;
        n = n.checked_mul(10)?.checked_add(d as i128)?;
    }
    Some(n)
}

/// The value of a Unicode decimal digit (`Nd`).
fn unicode_digit(c: char) -> Option<u32> {
    if let Some(d) = c.to_digit(10) {
        return Some(d);
    }
    static ND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{Nd}$").unwrap());
    let mut buf = [0u8; 4];
    if !ND.is_match(c.encode_utf8(&mut buf)) {
        return None;
    }
    // Nd comes in contiguous blocks of whole runs of ten, each starting at a zero: walk back to the block start.
    let mut z = c as u32;
    while let Some(prev) = char::from_u32(z - 1) {
        if !ND.is_match(prev.encode_utf8(&mut buf)) {
            break;
        }
        z -= 1;
    }
    Some((c as u32 - z) % 10)
}

/// `duration_s(text)`: a Prometheus duration ('30s', '1m', '1m30s') in whole seconds; `None` when it is not one.
pub fn duration_s(text: &str) -> PyResult<Option<i128>> {
    static PART: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+)(ms|s|m|h)").unwrap());
    let parts: Vec<(&str, &str)> = PART
        .captures_iter(text)
        .map(|c| (c.get(1).unwrap().as_str(), c.get(2).unwrap().as_str()))
        .collect();
    let joined: String = parts.iter().map(|(n, u)| format!("{n}{u}")).collect();
    if parts.is_empty() || joined != strip(text) {
        return Ok(None);
    }
    let mut items = Vec::new();
    for (n, u) in parts {
        let n = digits_value(n).ok_or_else(too_big)?;
        let int = |k: i128| -> PyResult<Value> {
            let x = n.checked_mul(k).ok_or_else(too_big)?;
            i64::try_from(x).map(Value::from).map_err(|_| too_big())
        };
        items.push(match u {
            "ms" => crate::pyfmt::float_value(n as f64 * 0.001),
            "s" => int(1)?,
            "m" => int(60)?,
            _ => int(3600)?,
        });
    }
    let total = py::sum(&items)?;
    Ok(Some(match total {
        Value::Number(ref x) if x.is_i64() || x.is_u64() => py::int(&total)?,
        _ => {
            let f = py::float(&total)?;
            if f.is_infinite() {
                return Err(PyErr::other(
                    "OverflowError: cannot convert float infinity to integer",
                ));
            }
            f.round_ties_even() as i128
        }
    }))
}

/// `str.splitlines()`.
fn splitlines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if matches!(
            c,
            '\n' | '\r'
                | '\u{0b}'
                | '\u{0c}'
                | '\u{1c}'
                | '\u{1d}'
                | '\u{1e}'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        ) {
            out.push(&s[start..i]);
            let mut end = i + c.len_utf8();
            if c == '\r' && it.peek().map(|p| p.1) == Some('\n') {
                it.next();
                end += 1;
            }
            start = end;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

fn is_py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `len(s) - len(s.lstrip())`.
fn indent_of(s: &str) -> usize {
    s.chars().take_while(|c| is_py_space(*c)).count()
}

/// `job_interval(text, job)`: the `scrape_interval` set inside `job_name: <job>`, in seconds; `None` when the
/// job sets none (it inherits the global, which a claim must not quote as the job's own).
pub fn job_interval(text: &str, job: &str) -> PyResult<Option<i128>> {
    static JOB: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r##"^(\s*)-\s*job_name:\s*['"]?([^'"#\s]+)['"]?\s*(#.*)?$"##).unwrap()
    });
    static KEY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r##"^\s*scrape_interval:\s*['"]?([0-9a-z]+)['"]?\s*(#.*)?$"##).unwrap()
    });
    let lines = splitlines(text);
    for (i, line) in lines.iter().enumerate() {
        let Some(m) = JOB.captures(line) else {
            continue;
        };
        if &m[2] != job {
            continue;
        }
        let item_indent = m[1].chars().count();
        for nxt in &lines[i + 1..] {
            let ls = nxt.trim_start_matches(is_py_space);
            if strip(nxt).is_empty() || ls.starts_with('#') {
                continue;
            }
            let indent = indent_of(nxt);
            if indent <= item_indent {
                break;
            }
            if let Some(k) = KEY.captures(nxt)
                && indent == item_indent + 2
            {
                return duration_s(&k[1]);
            }
        }
        return Ok(None);
    }
    Ok(None)
}

/// A cited file: (repo, path, job).
pub type Cited = (String, String, Option<String>);

/// `cited(claim)`: (repo, path, job) from a claim's source, or `None`.
pub fn cited(claim: &Value) -> PyResult<Option<Cited>> {
    static WHERE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([^:\s]+):([^\s(]+)").unwrap());
    static JOB: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\bjob\s+([A-Za-z0-9_.-]+)").unwrap());
    let src = to_str(py::or(py::get(claim, "source")?, &Value::from("")));
    let Some(m) = WHERE.captures(&src) else {
        return Ok(None);
    };
    let job = JOB.captures(&src).map(|j| j[1].to_string());
    Ok(Some((m[1].to_string(), m[2].to_string(), job)))
}

/// `{**d, key: v}`.
fn with(d: &Map<String, Value>, key: &str, v: Value) -> Value {
    let mut o = d.clone();
    o.insert(key.to_string(), v);
    Value::Object(o)
}

/// `verify_scrape_interval(claims, read)`: re-read `claims.scrape_interval` from the file and job it cites, at
/// its sha. `read(repo, sha, path)` gives the file's text or `None` (`sha` is the claim's value as stored).
/// Returns the claims and the line the Python prints on stdout, when it sets measured false.
pub fn verify_scrape_interval<F>(claims: &Value, mut read: F) -> PyResult<(Value, Option<String>)>
where
    F: FnMut(&str, &Value, &str) -> Option<String>,
{
    let c = py::get(claims, "scrape_interval")?;
    if !truthy(c) || !truthy(py::get(c, "measured")?) {
        return Ok((claims.clone(), None));
    }
    let (Value::Object(all), Value::Object(cm)) = (claims, c) else {
        unreachable!("get succeeded on both, so both are dicts")
    };
    let unmeasured = || {
        with(
            all,
            "scrape_interval",
            with(cm, "measured", Value::Bool(false)),
        )
    };
    let (repo, path, job) = match cited(c)? {
        Some((r, p, Some(j))) => (r, p, j),
        _ => {
            return Ok((
                unmeasured(),
                Some("claims.scrape_interval: the source names no scrape job; not measured".into()),
            ));
        }
    };
    let sha = py::index(c, "sha")?;
    let Some(text) = read(&repo, sha, &path) else {
        return Ok((claims.clone(), None));
    };
    let found = job_interval(&text, &job)?;
    let value = py::get(c, "value")?;
    let agrees = match found {
        Some(f) if !value.is_null() => py::int(py::index(c, "value")?)? == f,
        _ => false,
    };
    if agrees {
        return Ok((claims.clone(), None));
    }
    let short = match sha {
        Value::String(s) => s.chars().take(7).collect::<String>(),
        Value::Array(a) => to_str(&Value::Array(a.iter().take(7).cloned().collect())),
        v => {
            return Err(PyErr::other(format!(
                "TypeError: '{}' object is not subscriptable",
                type_name(v)
            )));
        }
    };
    let found_s = found.map_or("None".to_string(), |f| f.to_string());
    let msg = format!(
        "claims.scrape_interval: {repo}:{path} job {job} at {short} reads {found_s}, toml says {}; not measured",
        to_str(value)
    );
    Ok((unmeasured(), Some(msg)))
}
