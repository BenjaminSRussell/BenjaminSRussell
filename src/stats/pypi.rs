//! Port of `scripts/data/pypi.py`: the edition line (latest version, its upload date, release
//! count, wheels, status). [`edition`] is None on any failure; the caller keeps the cached edition.
//! The GET sits behind [`edition_via`], so the parsing is tested offline.

use super::USER_AGENT;
use super::github::{Get, Headers, http_get, key, parse_json, truthy};
use crate::pyv::{repr, strip};
use serde_json::{Value, json};

/// `edition`'s default timeout, seconds.
pub const TIMEOUT: u64 = 20;

/// `STATUS`: the Development Status classifier's words.
pub const STATUS: [(&str, &str); 7] = [
    ("1 - Planning", "planning"),
    ("2 - Pre-Alpha", "pre-alpha"),
    ("3 - Alpha", "alpha"),
    ("4 - Beta", "beta"),
    ("5 - Production/Stable", "stable"),
    ("6 - Mature", "mature"),
    ("7 - Inactive", "inactive"),
];

fn as_str<'a>(v: &'a Value, what: &str) -> Result<&'a str, String> {
    v.as_str()
        .ok_or_else(|| format!("TypeError: {what} is not a string: {}", repr(v)))
}

/// The truthy `upload_time` strings of a release's files, sorted.
fn upload_times(files: &Value) -> Result<Vec<String>, String> {
    let files = files
        .as_array()
        .ok_or_else(|| format!("TypeError: files {}", repr(files)))?;
    let mut ts = Vec::new();
    for f in files {
        let t = f.get("upload_time");
        if truthy(t) {
            ts.push(as_str(t.unwrap(), "upload_time")?.to_string());
        }
    }
    ts.sort();
    Ok(ts)
}

fn first10(s: &str) -> String {
    s.chars().take(10).collect()
}

/// `parse(d, project)`: the edition from PyPI's JSON document.
pub fn parse(d: &Value, project: &str) -> Result<Value, String> {
    let info = key(d, "info")?;
    let version = key(info, "version")?;
    let releases = key(d, "releases")?
        .as_object()
        .ok_or("AttributeError: releases is not a dict")?;
    let empty = json!([]);
    let files = version
        .as_str()
        .and_then(|v| releases.get(v))
        .filter(|f| truthy(Some(f)))
        .unwrap_or(&empty);
    let dates: Vec<String> = upload_times(files)?.iter().map(|t| first10(t)).collect();
    let mut status = Value::Null;
    if let Some(cs) = info.get("classifiers").filter(|v| truthy(Some(v))) {
        for c in cs.as_array().ok_or("TypeError: classifiers")? {
            let c = as_str(c, "classifier")?;
            if c.starts_with("Development Status ::") {
                let word = strip(c.split_once("::").map(|x| x.1).unwrap_or(""));
                let mapped = STATUS
                    .iter()
                    .find(|(k, _)| *k == word)
                    .map(|(_, v)| v.to_string())
                    .unwrap_or_else(|| word.to_lowercase());
                status = Value::String(mapped);
            }
        }
    }
    let mut wheels = Vec::new();
    for f in files.as_array().into_iter().flatten() {
        let name = as_str(key(f, "filename")?, "filename")?;
        if name.ends_with(".whl") {
            wheels.push(wheel_tag(name));
        }
    }
    Ok(json!({
        "project": project,
        "version": version,
        "date": dates.first(),
        "releases": releases.len(),
        "status": status,
        "wheels": wheels,
        "uploads": uploads(d)?,
        "stale": false,
    }))
}

/// `wheel_tag(filename)`: 'rustmapper-0.1.3-cp313-cp313-macosx_11_0_arm64.whl' → 'cp313-cp313-macosx_11_0_arm64'.
pub fn wheel_tag(filename: &str) -> String {
    let stem = filename.strip_suffix(".whl").unwrap_or(filename);
    let parts: Vec<&str> = stem.split('-').collect();
    if parts.len() >= 5 {
        parts[parts.len() - 3..].join("-")
    } else {
        stem.to_string()
    }
}

/// `uploads(d)`: `[{version, date, time}]`, one per release version (its first upload), oldest first.
pub fn uploads(d: &Value) -> Result<Value, String> {
    let releases = key(d, "releases")?
        .as_object()
        .ok_or("AttributeError: releases is not a dict")?;
    let mut out: Vec<(String, Value)> = Vec::new();
    for (v, files) in releases {
        let ts = upload_times(files)?;
        if let Some(t) = ts.first() {
            out.push((
                t.clone(),
                json!({"version": v, "date": first10(t), "time": t}),
            ));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(Value::Array(out.into_iter().map(|(_, u)| u).collect()))
}

/// The request `edition` sends: `(url, headers)`.
pub fn edition_request(project: &str) -> (String, Headers) {
    (
        format!("https://pypi.org/pypi/{project}/json"),
        vec![("User-Agent".into(), USER_AGENT.into())],
    )
}

/// `edition` over an injected GET. Prints the failure, as the Python does, and returns None.
pub fn edition_via(project: &str, get: &mut Get) -> Option<Value> {
    let (url, h) = edition_request(project);
    let r = get(&url, &h)
        .and_then(|b| parse_json(&b))
        .and_then(|d| parse(&d, project));
    match r {
        Ok(v) => Some(v),
        Err(e) => {
            println!("pypi lookup failed: {e}");
            None
        }
    }
}

/// `edition(project)`: `{project, version, date, releases, status, wheels, uploads, stale:false}`,
/// or None on any failure (network, JSON, schema). 20 s timeout.
pub fn edition(project: &str) -> Option<Value> {
    edition_via(project, &mut |u, h| http_get(u, h, TIMEOUT))
}
