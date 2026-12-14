//! Port of `scripts/data/model.py`: the stats.json v2 invariants (`validate`) and the small JSON Schema
//! validator (`schema_errors`) shared with the log check. The two schema files are compiled in.
//!
//! Every message, its order and Python's exceptions (a crash where the Python would raise) match the original.

use crate::date::Date;
use crate::pyops::{self as py, eq};
use crate::pyv::{PyErr, PyResult, repr, to_str, truthy, type_name};
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

pub const SCHEMA_VERSION: i64 = 2;
pub const MAX_TAKEN_AGE_DAYS: i64 = 8;

/// `scripts/data/stats_schema.json`.
pub static STATS_SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../scripts/data/stats_schema.json")).expect("stats schema")
});
/// `scripts/data/log_schema.json`.
pub static LOG_SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../scripts/data/log_schema.json")).expect("log schema")
});

fn is_type(v: &Value, t: &str) -> bool {
    match t {
        "integer" => matches!(v, Value::Number(n) if n.is_i64() || n.is_u64()),
        "number" => v.is_number(),
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        _ => false,
    }
}

/// Python `re.search(pattern, s)` for the schemas' patterns: `$` also matches before a final newline.
fn search(pattern: &str, s: &str) -> bool {
    static CACHE: LazyLock<Mutex<HashMap<String, Regex>>> = LazyLock::new(Default::default);
    let mut cache = CACHE.lock().unwrap();
    let re = cache.entry(pattern.to_string()).or_insert_with(|| {
        let mut out = String::new();
        let mut chars = pattern.chars().peekable();
        let mut in_class = false;
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    out.push(c);
                    if let Some(n) = chars.next() {
                        out.push(n);
                    }
                }
                '[' if !in_class => {
                    in_class = true;
                    out.push(c);
                }
                ']' if in_class => {
                    in_class = false;
                    out.push(c);
                }
                '$' if !in_class => out.push_str(r"(?:\n?\z)"),
                _ => out.push(c),
            }
        }
        Regex::new(&out).expect("schema pattern")
    });
    re.is_match(s)
}

/// `schema_errors(obj, schema, root, path)`.
pub fn schema_errors(obj: &Value, schema: &Value, root: &Value, path: &str) -> Vec<String> {
    let mut errs = Vec::new();
    if let Some(r) = schema.get("$ref").and_then(Value::as_str) {
        let mut target = root;
        for part in r.trim_start_matches(['#', '/']).split('/') {
            target = &target[part];
        }
        return schema_errors(obj, target, root, path);
    }
    if let Some(any) = schema.get("anyOf").and_then(Value::as_array) {
        let branches: Vec<Vec<String>> = any
            .iter()
            .map(|s| schema_errors(obj, s, root, path))
            .collect();
        if !branches.iter().any(|b| b.is_empty()) {
            let firsts: Vec<&str> = branches
                .iter()
                .filter(|b| !b.is_empty())
                .map(|b| b[0].as_str())
                .collect();
            errs.push(format!(
                "{path}: matches none of anyOf ({})",
                firsts.join("; ")
            ));
        }
        return errs;
    }
    if let Some(t) = schema.get("type").filter(|t| !t.is_null()) {
        let types: Vec<&str> = match t {
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
            _ => t.as_str().into_iter().collect(),
        };
        if !types.iter().any(|x| is_type(obj, x)) {
            return vec![format!(
                "{path}: expected {}, got {}",
                types.join("|"),
                type_name(obj)
            )];
        }
    }
    if let Some(en) = schema.get("enum")
        && !py::contains(en.as_array().map(Vec::as_slice).unwrap_or(&[]), obj)
    {
        errs.push(format!("{path}: {} not in {}", repr(obj), repr(en)));
    }
    if let Some(c) = schema.get("const")
        && !eq(obj, c)
    {
        errs.push(format!("{path}: {} != {}", repr(obj), repr(c)));
    }
    if obj.is_number() {
        if let Some(m) = schema.get("minimum")
            && py::lt(obj, m).unwrap_or(false)
        {
            errs.push(format!("{path}: {} < minimum {}", to_str(obj), to_str(m)));
        }
        if let Some(m) = schema.get("maximum")
            && py::gt(obj, m).unwrap_or(false)
        {
            errs.push(format!("{path}: {} > maximum {}", to_str(obj), to_str(m)));
        }
    }
    if let Value::String(s) = obj {
        if let Some(p) = schema.get("pattern").and_then(Value::as_str)
            && !search(p, s)
        {
            errs.push(format!("{path}: {} does not match /{p}/", repr(obj)));
        }
        let n = s.chars().count() as f64;
        if let Some(m) = schema.get("minLength")
            && m.as_f64().is_some_and(|m| n < m)
        {
            errs.push(format!("{path}: shorter than minLength {}", to_str(m)));
        }
        if let Some(m) = schema.get("maxLength")
            && m.as_f64().is_some_and(|m| n > m)
        {
            errs.push(format!("{path}: longer than maxLength {}", to_str(m)));
        }
    }
    if let Value::Object(o) = obj {
        let empty = serde_json::Map::new();
        let props = schema
            .get("properties")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        for key in schema
            .get("required")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            if let Some(k) = key.as_str()
                && !o.contains_key(k)
            {
                errs.push(format!(
                    "{path}: missing required key {}",
                    repr(&Value::from(k))
                ));
            }
        }
        for (key, v) in o {
            if let Some(ps) = props.get(key) {
                errs.extend(schema_errors(v, ps, root, &format!("{path}.{key}")));
            } else {
                match schema.get("additionalProperties") {
                    Some(Value::Bool(false)) => errs.push(format!(
                        "{path}: unexpected key {}",
                        repr(&Value::from(key.as_str()))
                    )),
                    Some(extra @ Value::Object(_)) => {
                        errs.extend(schema_errors(v, extra, root, &format!("{path}.{key}")))
                    }
                    _ => {}
                }
            }
        }
    }
    if let Value::Array(a) = obj {
        let n = a.len() as f64;
        if let Some(m) = schema.get("minItems")
            && m.as_f64().is_some_and(|m| n < m)
        {
            errs.push(format!(
                "{path}: {} items < minItems {}",
                a.len(),
                to_str(m)
            ));
        }
        if let Some(m) = schema.get("maxItems")
            && m.as_f64().is_some_and(|m| n > m)
        {
            errs.push(format!(
                "{path}: {} items > maxItems {}",
                a.len(),
                to_str(m)
            ));
        }
        if let Some(items) = schema.get("items") {
            for (i, item) in a.iter().enumerate() {
                errs.extend(schema_errors(item, items, root, &format!("{path}[{i}]")));
            }
        }
    }
    errs
}

/// `find_key(obj, key)`: every path at which `key` is a dict key, depth first.
pub fn find_key(obj: &Value, key: &str, path: &str) -> Vec<String> {
    let mut hits = Vec::new();
    match obj {
        Value::Object(o) => {
            for (k, v) in o {
                if k == key {
                    hits.push(format!("{path}.{k}"));
                }
                hits.extend(find_key(v, key, &format!("{path}.{k}")));
            }
        }
        Value::Array(a) => {
            for (i, v) in a.iter().enumerate() {
                hits.extend(find_key(v, key, &format!("{path}[{i}]")));
            }
        }
        _ => {}
    }
    hits
}

/// `datetime.date.fromisoformat(s)` (Python 3.11+): `YYYY-MM-DD`, `YYYYMMDD` and the ISO week forms
/// `YYYY-Www[-D]`, `YYYYWww[D]`.
pub fn date_fromisoformat(s: &str) -> Option<Date> {
    let b = s.as_bytes();
    if !s.is_ascii() || b.len() < 7 {
        return None;
    }
    let digits = |a: usize, z: usize| -> Option<u32> {
        let t = &s[a..z];
        if t.bytes().all(|c| c.is_ascii_digit()) {
            t.parse().ok()
        } else {
            None
        }
    };
    let y = digits(0, 4)? as i32;
    let sep = b[4] == b'-';
    let rest = if sep { &s[5..] } else { &s[4..] };
    if let Some(w) = rest.strip_prefix('W') {
        // week date
        let (ws, ds) = match (sep, w.len()) {
            (_, 2) => (w, None),
            (true, 4) if w.as_bytes()[2] == b'-' => (&w[..2], Some(&w[3..])),
            (false, 3) => (&w[..2], Some(&w[2..])),
            _ => return None,
        };
        let wk: u32 = ws
            .parse()
            .ok()
            .filter(|_| ws.bytes().all(|c| c.is_ascii_digit()))?;
        let dd: u32 = match ds {
            None => 1,
            Some(d) => d
                .parse()
                .ok()
                .filter(|_| d.bytes().all(|c| c.is_ascii_digit()))?,
        };
        if !(1..=9999).contains(&y) || !(1..=7).contains(&dd) || wk < 1 {
            return None;
        }
        let jan1 = Date::new(y, 1, 1)?;
        let jan1_wd = jan1.weekday(); // Monday 0
        let leap = Date::new(y, 2, 29).is_some();
        let weeks = if jan1_wd == 3 || (jan1_wd == 2 && leap) {
            53
        } else {
            52
        };
        if wk > weeks {
            return None;
        }
        let jan4 = Date::new(y, 1, 4)?;
        let week1_monday = jan4.ordinal() - jan4.weekday();
        let ord = week1_monday + (wk as i64 - 1) * 7 + (dd as i64 - 1);
        let d = Date::from_ordinal(ord);
        return Date::new(d.y, d.m, d.d).filter(|_| ord >= 0);
    }
    let (m, d) = if sep {
        if b.len() != 10 || b[7] != b'-' {
            return None;
        }
        (digits(5, 7)?, digits(8, 10)?)
    } else {
        if b.len() != 8 {
            return None;
        }
        (digits(4, 6)?, digits(6, 8)?)
    };
    Date::new(y, m, d)
}

/// `validate(stats, today)` (check.py never passes `allow_failed` or a schema).
pub fn validate(stats: &Value, today: Date) -> PyResult<Vec<String>> {
    validate_opts(stats, today, false)
}

/// `validate(stats, today, allow_failed=...)`: build_stats re-stamps the cache as mode
/// cache-failed and lets that mode through.
pub fn validate_opts(stats: &Value, today: Date, allow_failed: bool) -> PyResult<Vec<String>> {
    let mut errs: Vec<String> = Vec::new();
    if !stats.is_object() {
        return Ok(vec!["stats is not an object".into()]);
    }
    let g = |k: &str| crate::pyv::get(stats, k);
    if !eq(g("schema"), &Value::from(SCHEMA_VERSION)) {
        errs.push(format!(
            "schema must be {SCHEMA_VERSION}, got {}",
            repr(g("schema"))
        ));
    }
    for hit in find_key(stats, "seeded", "$") {
        errs.push(format!("forbidden key `seeded` at {hit}"));
    }
    let empty: Vec<Value> = Vec::new();
    let repos: &[Value] = match g("repos") {
        Value::Array(a) => a,
        _ => {
            errs.push("repos must be a list".into());
            &empty
        }
    };
    let empty_obj = Value::Object(Default::default());
    let prov = py::or(g("provenance"), &empty_obj);
    let mode = py::get(prov, "mode")?;
    let failed_ok = allow_failed && eq(mode, &"cache-failed".into());
    if !(eq(mode, &"live".into()) || eq(mode, &"cache".into()) || failed_ok) {
        errs.push(format!(
            "provenance.mode must be live|cache, got {}",
            repr(mode)
        ));
    }
    let taken = g("taken");
    match taken.as_str().and_then(date_fromisoformat) {
        Some(t) => {
            let age = today.sub(&t);
            let ts = to_str(taken);
            if age > MAX_TAKEN_AGE_DAYS {
                errs.push(format!(
                    "taken {ts} is {age} days old (> {MAX_TAKEN_AGE_DAYS})"
                ));
            }
            if age < -1 {
                errs.push(format!("taken {ts} is in the future"));
            }
        }
        None => errs.push(format!("taken must be YYYY-MM-DD, got {}", repr(taken))),
    }

    let mut names: Vec<&Value> = Vec::new();
    for r in repos {
        names.push(py::get(r, "name")?);
    }
    for n in &names {
        if n.is_array() || n.is_object() {
            return Err(PyErr::other(format!(
                "TypeError: unhashable type: '{}'",
                type_name(n)
            )));
        }
    }
    let unique = names
        .iter()
        .enumerate()
        .all(|(i, a)| names[..i].iter().all(|b| !eq(a, b)));
    if !unique {
        errs.push("repos[].name not unique".into());
    }
    let zero = Value::from(0);
    let qmark = Value::from("?");
    let empty_list = Value::Array(Vec::new());
    for r in repos {
        let n = to_str(py::get_or(r, "name", &qmark)?);
        let hours = py::or(py::get(r, "hours")?, &empty_list);
        let wdays = py::or(py::get(r, "weekdays")?, &empty_list);
        let (lh, lw) = (py::len(hours)?, py::len(wdays)?);
        if lh != 24 || lw != 7 {
            errs.push(format!("{n}: hours[{lh}]/weekdays[{lw}] wrong length"));
        }
        let cd = py::get(r, "commit_days")?;
        let sh = py::sum(&py::iter(hours)?)?;
        let sw = py::sum(&py::iter(wdays)?)?;
        if !(eq(&sh, &sw) && eq(&sw, cd)) {
            errs.push(format!(
                "{n}: sum(hours)={} sum(weekdays)={} commit_days={}",
                to_str(&sh),
                to_str(&sw),
                to_str(cd)
            ));
        }
        let days = py::get(r, "days")?;
        if let Value::Array(d) = days
            && !eq(&Value::from(d.len()), cd)
        {
            errs.push(format!(
                "{n}: len(days)={} != commit_days={}",
                d.len(),
                to_str(cd)
            ));
        }
        let mut oc = Vec::new();
        for o in py::iter(py::or(py::get(r, "others")?, &empty_list))? {
            oc.push(py::get_or(&o, "commits", &zero)?.clone());
        }
        let others = py::sum(&oc)?;
        let commits0 = py::get_or(r, "commits", &zero)?;
        if !eq(&py::add(commits0, &others)?, py::get(r, "all_hands")?) {
            errs.push(format!(
                "{n}: commits {} + others {} != all_hands {}",
                to_str(py::get(r, "commits")?),
                to_str(&others),
                to_str(py::get(r, "all_hands")?)
            ));
        }
        if py::gt(py::get_or(r, "merges", &zero)?, commits0)? {
            errs.push(format!(
                "{n}: merges {} > commits {}",
                to_str(py::index(r, "merges")?),
                to_str(py::get(r, "commits")?)
            ));
        }
        let co = py::or(py::get(r, "coauthored")?, &empty_obj);
        let co_count = py::get_or(co, "count", &zero)?;
        if py::gt(co_count, commits0)? || py::gt(py::get_or(co, "agent", &zero)?, co_count)? {
            errs.push(format!(
                "{n}: coauthored {} inconsistent with commits {}",
                to_str(co),
                to_str(py::get(r, "commits")?)
            ));
        }
        if let (Value::Object(months), Value::Array(d)) = (py::get(r, "months")?, days) {
            let sm = py::sum(months.values())?;
            if py::gt(&sm, &Value::from(d.len()))? {
                errs.push(format!(
                    "{n}: Σ months {} > commit_days {}",
                    to_str(&sm),
                    d.len()
                ));
            }
        }
        let weeks = py::get(r, "weeks")?;
        if py::len(py::or(weeks, &empty_list))? != 52 {
            errs.push(format!("{n}: weeks must have 52 entries"));
        }
        if let Value::Array(d) = days
            && truthy(weeks)
        {
            let sw = py::sum(&py::iter(py::index(r, "weeks")?)?)?;
            let mut dn = Vec::new();
            for day in d {
                dn.push(py::get_or(day, "n", &zero)?.clone());
            }
            if py::gt(&sw, &py::sum(&dn)?)? {
                errs.push(format!("{n}: weekly commits exceed commit-day commits"));
            }
        }
    }
    if !repos.is_empty() {
        let field_sum = |k: &str| -> PyResult<Value> {
            let mut v = Vec::new();
            for r in repos {
                v.push(py::get_or(r, k, &zero)?.clone());
            }
            py::sum(&v)
        };
        if !eq(g("commits"), &field_sum("commits")?) {
            errs.push("commits != Σ repos[].commits".into());
        }
        if !eq(g("all_hands"), &field_sum("all_hands")?) {
            errs.push("all_hands != Σ repos[].all_hands".into());
        }
        if crate::pyv::has(stats, "merges") && !eq(g("merges"), &field_sum("merges")?) {
            errs.push("merges != Σ repos[].merges".into());
        }
        let ag = g("agent_authored");
        if truthy(ag) {
            let names = py::or(py::get(ag, "names")?, &empty_obj);
            let s = py::sum(&dict_values(names)?)?;
            if !eq(py::get(ag, "total")?, &s) {
                errs.push("agent_authored.total != Σ agent_authored.names".into());
            }
        }
        let mut bots = Vec::new();
        for r in repos {
            for o in py::iter(py::or(py::get(r, "others")?, &empty_list))? {
                if truthy(py::get(&o, "bot")?) {
                    bots.push(py::get_or(&o, "commits", &zero)?.clone());
                }
            }
        }
        let bots = py::sum(&bots)?;
        if truthy(ag) {
            let auto = py::or(py::get(ag, "automation")?, &empty_obj);
            let lhs = py::add(
                py::get_or(ag, "total", &zero)?,
                &py::sum(&dict_values(auto)?)?,
            )?;
            if !eq(&lhs, &bots) {
                errs.push("agent_authored total + automation != Σ others[] with bot: true".into());
            }
        }
        let ct = g("coauthored_total");
        if truthy(ct) {
            let mut v = Vec::new();
            for r in repos {
                let co = py::or(py::get(r, "coauthored")?, &empty_obj);
                v.push(py::get_or(co, "count", &zero)?.clone());
            }
            if !eq(py::get(ct, "count")?, &py::sum(&v)?) {
                errs.push("coauthored_total.count != Σ repos[].coauthored.count".into());
            }
        }
        for (key, n) in [("hours", 24usize), ("weekdays", 7)] {
            let tot = py::or(g(key), &empty_list);
            let mut bad = py::len(tot)? != n;
            if !bad {
                let zeros = Value::Array(vec![Value::from(0); n]);
                for i in 0..n {
                    let ti = py::at(tot, i)?;
                    let mut col = Vec::new();
                    for r in repos {
                        col.push(py::at(py::or(py::get(r, key)?, &zeros), i)?);
                    }
                    if !eq(&ti, &py::sum(&col)?) {
                        bad = true;
                        break;
                    }
                }
            }
            if bad {
                errs.push(format!("{key} != Σ repos[].{key}"));
            }
        }
    }
    let weeks_v = py::or(g("weeks"), &empty_list);
    let weeks = py::iter(weeks_v)?;
    if py::len(weeks_v)? != 52 {
        errs.push(format!(
            "weeks must have 52 entries, got {}",
            py::len(weeks_v)?
        ));
    }
    for (i, w) in weeks.iter().enumerate() {
        if w.is_object() {
            let reps = py::or(py::get(w, "repos")?, &empty_obj);
            if !eq(py::get(w, "n")?, &py::sum(&dict_values(reps)?)?) {
                errs.push(format!("weeks[{i}].n != Σ repos"));
            }
            if py::gt(py::get_or(w, "sweep", &zero)?, py::get_or(w, "n", &zero)?)? {
                errs.push(format!("weeks[{i}].sweep > n"));
            }
        }
    }
    let tide = py::or(g("tide"), &empty_obj);
    if truthy(weeks_v) {
        let hw = py::get(tide, "hw")?;
        if truthy(hw) {
            let hwn = py::get(py::index(tide, "hw")?, "n")?;
            let mut ns = Vec::new();
            for w in &weeks {
                ns.push(py::get_or(w, "n", &zero)?.clone());
            }
            if !eq(hwn, &py::extreme(&ns, true)?) {
                errs.push("tide.hw.n != max weeks[].n".into());
            }
        }
    }
    if !g("repo_count").is_null() {
        let uns = py::len(py::or(g("unsurveyed"), &empty_list))?;
        if py::gt(
            &Value::from(repos.len() + uns),
            py::index(stats, "repo_count")?,
        )? {
            errs.push("len(repos) + len(unsurveyed) > repo_count".into());
        }
    }
    for (cid, c) in dict_items(py::or(g("claims"), &empty_obj))? {
        if truthy(py::get(&c, "measured")?)
            && !(truthy(py::get(&c, "source")?) && truthy(py::get(&c, "sha")?))
        {
            errs.push(format!("claims.{cid}: measured without source+sha"));
        }
    }
    if !eq(g("hours_basis"), &"author-local commit-days".into()) {
        errs.push("hours_basis must be 'author-local commit-days'".into());
    }
    errs.extend(schema_errors(stats, &STATS_SCHEMA, &STATS_SCHEMA, "$"));
    Ok(errs)
}

/// `d.values()` (AttributeError unless a dict).
pub fn dict_values(d: &Value) -> PyResult<Vec<Value>> {
    match d {
        Value::Object(o) => Ok(o.values().cloned().collect()),
        _ => Err(PyErr::other(format!(
            "AttributeError: '{}' object has no attribute 'values'",
            type_name(d)
        ))),
    }
}

/// `d.items()` (AttributeError unless a dict).
pub fn dict_items(d: &Value) -> PyResult<Vec<(String, Value)>> {
    match d {
        Value::Object(o) => Ok(o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
        _ => Err(PyErr::other(format!(
            "AttributeError: '{}' object has no attribute 'items'",
            type_name(d)
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn isoformat_dates() {
        assert_eq!(date_fromisoformat("2026-12-13"), Date::new(2026, 12, 13));
        assert_eq!(date_fromisoformat("20261213"), Date::new(2026, 12, 13));
        assert_eq!(date_fromisoformat("2026-W50-1"), Date::new(2026, 12, 7));
        assert_eq!(date_fromisoformat("2026W50"), Date::new(2026, 12, 7));
        assert_eq!(date_fromisoformat("2026-W53"), Date::new(2026, 12, 28));
        assert_eq!(date_fromisoformat("2025-W53"), None);
        assert_eq!(date_fromisoformat("2026-12-1"), None);
        assert_eq!(date_fromisoformat("2026-02-30"), None);
        assert_eq!(date_fromisoformat("0000-01-01"), None);
        assert_eq!(date_fromisoformat("0001-W01-1"), Date::new(1, 1, 1));
    }

    #[test]
    fn schema_messages() {
        let s = json!({"type": "object", "additionalProperties": false, "required": ["a", "b"],
            "properties": {"a": {"type": "integer", "minimum": 1}, "d": {"type": "string", "pattern": "^\\d{2}$"},
                           "e": {"anyOf": [{"type": "null"}, {"enum": ["x", "y"]}]}}});
        let o = json!({"a": 0, "c": 1, "d": "12\n", "e": "z"});
        assert_eq!(
            schema_errors(&o, &s, &s, "$"),
            vec![
                "$: missing required key 'b'",
                "$.a: 0 < minimum 1",
                "$: unexpected key 'c'",
                "$.e: matches none of anyOf ($.e: expected null, got str; $.e: 'z' not in ['x', 'y'])",
            ]
        );
        assert_eq!(
            schema_errors(&json!(2.0), &json!({"type": "integer"}), &json!({}), "$"),
            vec!["$: expected integer, got float"]
        );
    }

    #[test]
    fn seeded_paths() {
        let v = json!({"a": [{"seeded": 1}], "seeded": {"seeded": 0}});
        assert_eq!(
            find_key(&v, "seeded", "$"),
            vec!["$.a[0].seeded", "$.seeded", "$.seeded.seeded"]
        );
    }
}
