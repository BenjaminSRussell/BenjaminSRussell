//! The inline figures derived from assets/stats.json, ported from `figures()` in scripts/render_readme.py.
//! Only the keys that come from stats.json are here. The Python version also derives `login`, `release`,
//! `name`, `notices_n` and `all_hands`-style keys from chart.toml; those are not ported yet.

use crate::format::{fmt_date, fmt_n, fmt_time};
use serde_json::Value;
use std::collections::BTreeMap;

/// Python truthiness for the JSON values stats.json holds.
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// Python's `a or b or c`: the first truthy value, else the last one.
fn or_chain<'a>(values: &[Option<&'a Value>]) -> Option<&'a Value> {
    for v in values {
        if truthy(*v) {
            return *v;
        }
    }
    values.last().copied().flatten()
}

/// Python's `str(x)` for the value types stats.json holds.
fn py_str(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.to_string(),
        Some(other) => other.to_string(),
    }
}

/// Python's `int(x)` where it is applied: numbers truncate, numeric strings parse, anything else is 0.
fn py_int(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .unwrap_or(0),
        Some(Value::Bool(b)) => i64::from(*b),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

/// `fmt_n(x or 0)`: the number with thousands separators.
fn count(v: Option<&Value>) -> String {
    fmt_n(py_int(if truthy(v) { v } else { None }))
}

/// Every figure the README may print from stats.json, keyed as the `<!-- n:key -->` markers name them.
pub fn figures(stats: &Value) -> BTreeMap<String, String> {
    let get = |k: &str| stats.get(k);
    let mut f = BTreeMap::new();

    // repo_count: stats["repo_count"] or len(stats["repos"]) when it is a list, else the repos value itself, or 0.
    let repos = get("repos");
    let repos_len = repos
        .and_then(Value::as_array)
        .map(|a| Value::from(a.len() as u64));
    let repo_count_v = or_chain(&[get("repo_count"), repos_len.as_ref().or(repos), None]);
    let repo_count_v = if truthy(repo_count_v) {
        repo_count_v
    } else {
        None
    };
    let repo_count = if repo_count_v.is_some() {
        py_str(repo_count_v)
    } else {
        "0".to_string()
    };
    f.insert("repo_count".into(), repo_count.clone());
    f.insert("chart_no".into(), repo_count);

    // commits: a plain number, or a dict holding "authored" / "contributions".
    let commits = match get("commits") {
        Some(Value::Object(o)) => {
            let inner = o.get("authored").or_else(|| o.get("contributions"));
            if truthy(inner) {
                inner
            } else {
                None
            }
        }
        other => other,
    };
    f.insert("commits".into(), count(commits));

    f.insert(
        "all_hands".into(),
        count(or_chain(&[get("all_hands"), get("commits_surveyed"), None])),
    );
    f.insert("calendar_total".into(), count(get("calendar_total")));
    f.insert("followers".into(), count(get("followers")));
    f.insert("stars".into(), count(get("stars")));

    // account_since: a YYYY-… date prints as "Oct 2024"; anything else passes through as text.
    let since_v = or_chain(&[get("account_since"), get("since"), None]);
    let since = py_str(if truthy(since_v) { since_v } else { None });
    let since_is_date = since.len() >= 5
        && since.as_bytes()[..4].iter().all(u8::is_ascii_digit)
        && since.as_bytes()[4] == b'-';
    let account_since = if since_is_date {
        fmt_date(&since, true)
    } else {
        since.clone()
    };
    f.insert("account_since".into(), account_since);

    let updated_at_v = get("updated_at");
    let updated_at_s = match updated_at_v {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    let taken_v = or_chain(&[get("taken"), get("updated"), None]);
    let taken = if truthy(taken_v) {
        py_str(taken_v)
    } else {
        updated_at_s.chars().take(10).collect()
    };
    f.insert("taken".into(), fmt_date(&taken, false));
    f.insert("taken_time".into(), fmt_time(&updated_at_s));
    f.insert(
        "updated_at".into(),
        if truthy(updated_at_v) {
            py_str(updated_at_v)
        } else {
            taken.clone()
        },
    );

    let edition = get("edition").filter(|v| v.is_object());
    let ed_field = |k: &str| -> Option<&Value> { edition.and_then(|e| e.get(k)) };
    let ed_version = ed_field("version");
    let ed_version_s = if truthy(ed_version) {
        py_str(ed_version)
    } else {
        String::new()
    };
    let ed_date = ed_field("date");
    let ed_date_s = if truthy(ed_date) {
        py_str(ed_date)
    } else {
        String::new()
    };
    let ed_project = ed_field("project");
    f.insert("edition_version".into(), ed_version_s.clone());
    f.insert("edition_date".into(), fmt_date(&ed_date_s, false));
    f.insert(
        "edition_project".into(),
        if truthy(ed_project) {
            py_str(ed_project)
        } else {
            String::new()
        },
    );
    f.insert("edition".into(), ed_version_s);
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn figures_from_a_v2_stats_file() {
        let stats = json!({
            "repo_count": 22,
            "followers": 48,
            "stars": 4,
            "calendar_total": 1619,
            "account_since": "2024-10-08",
            "taken": "2026-10-09",
            "updated_at": "2026-10-09T19:39:04Z",
            "edition": {"version": "0.1.3", "date": "2025-11-08", "project": "rustmapper"}
        });
        let f = figures(&stats);
        assert_eq!(f["repo_count"], "22");
        assert_eq!(f["chart_no"], "22");
        assert_eq!(f["followers"], "48");
        assert_eq!(f["calendar_total"], "1,619");
        assert_eq!(f["account_since"], "Oct 2024");
        assert_eq!(f["taken"], "9 Oct 2026");
        assert_eq!(f["taken_time"], "19:39 UTC");
        assert_eq!(f["edition_version"], "0.1.3");
        assert_eq!(f["edition"], "0.1.3");
        assert_eq!(f["edition_date"], "8 Nov 2025");
        assert_eq!(f["edition_project"], "rustmapper");
        assert_eq!(f["commits"], "0");
    }

    #[test]
    fn repo_count_falls_back_to_repos_list() {
        let stats = json!({"repos": [{"name": "a"}, {"name": "b"}, {"name": "c"}]});
        assert_eq!(figures(&stats)["repo_count"], "3");
    }

    #[test]
    fn commits_dict_uses_authored() {
        let stats = json!({"commits": {"authored": 1234}});
        assert_eq!(figures(&stats)["commits"], "1,234");
    }

    #[test]
    fn missing_keys_are_empty_or_zero() {
        let f = figures(&json!({}));
        assert_eq!(f["repo_count"], "0");
        assert_eq!(f["followers"], "0");
        assert_eq!(f["edition_version"], "");
        assert_eq!(f["edition_date"], "");
        assert_eq!(f["taken"], "");
    }

    #[test]
    fn non_date_account_since_passes_through() {
        let f = figures(&json!({"account_since": "long ago"}));
        assert_eq!(f["account_since"], "long ago");
    }
}
