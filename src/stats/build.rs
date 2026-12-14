//! The parts of `scripts/build_stats.py` that need none of the measuring modules: the cache, its
//! carried GraphQL fields, the soundings count, the charted branches, and the writer.

use super::{is_bot, truthy};
use crate::build_assets::display_path;
use crate::pyjson;
use serde_json::{Map, Value, json};
use std::path::Path;
use std::process::Command;

pub const MODES: [&str; 3] = ["live", "cache", "cache-failed"];
pub const FLAGSHIP: &str = "Rust-sitemap";
pub const PYPI_PROJECT: &str = "rustmapper";
pub const SOUNDING_WINDOW_DAYS: i64 = 150;

/// `load_cache`: the last written model, `{}` when there is none. A corrupted cache is a hard
/// failure, carried as the `SystemExit` text.
pub fn load_cache(path: &Path) -> Result<Value, String> {
    match std::fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Object(Map::new())),
        _ => crate::pyload::load(path)
            .map_err(|exc| format!("cache {} is not valid JSON: {exc}", path.to_string_lossy())),
    }
}

/// `cache_fields`: GraphQL-sourced fields from the last v2 file, carried only when that file
/// records the fetch (`provenance.graphql_at`).
pub fn cache_fields(cache: &Value) -> Value {
    if !truthy(Some(cache)) {
        return json!({});
    }
    let fetched = if cache
        .get("schema")
        .is_some_and(|v| crate::pyops::eq(v, &json!(2)))
    {
        cache
            .get("provenance")
            .filter(|p| truthy(Some(p)))
            .and_then(|p| p.get("graphql_at"))
            .cloned()
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    if !truthy(Some(&fetched)) {
        return json!({"graphql_at": null, "languages": []});
    }
    let g = |k: &str| cache.get(k).cloned().unwrap_or(Value::Null);
    let languages = cache
        .get("languages")
        .filter(|v| truthy(Some(v)))
        .cloned()
        .unwrap_or(json!([]));
    json!({
        "account_since": g("account_since"),
        "followers": g("followers"),
        "stars": g("stars"),
        "repo_count": g("repo_count"),
        "calendar_total": g("calendar_total"),
        "calendar_weeks": g("calendar_weeks"),
        "calendar": g("calendar"),
        "languages": languages,
        "graphql_at": fetched,
    })
}

/// `soundings_taken`: `{taken, of}`, the days in the window on which stats.json was committed.
pub fn soundings_taken(root: &Path, path: &Path, days: i64) -> Value {
    if !root.join(".git").is_dir() {
        return Value::Null;
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .arg("log")
        .arg(format!("--since={days} days ago"))
        .arg("--format=%cs")
        .arg("--")
        .arg(display_path(path, root))
        .output();
    let Ok(out) = out else { return Value::Null };
    if !out.status.success() {
        return Value::Null;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let set: std::collections::HashSet<&str> = text.split_whitespace().collect();
    json!({"taken": set.len(), "of": days})
}

/// `charted_branches`: drop a stale branch whose tip a bot authored; one with no author stays.
pub fn charted_branches(branches: &Value, identity: &Value) -> Vec<Value> {
    // `identity or DEFAULT_IDENTITY`
    let fallback;
    let identity = if truthy(Some(identity)) {
        identity
    } else {
        fallback = super::default_identity();
        &fallback
    };
    branches
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|b| {
                    let author = match b.get("author") {
                        Some(Value::String(s)) => s.clone(),
                        Some(v) if truthy(Some(v)) => crate::pyops::s(v),
                        _ => String::new(),
                    };
                    !is_bot(&author, identity)
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// `_write`: `json.dump(stats, indent=1, ensure_ascii=False)` plus a newline, creating the folder.
pub fn write_stats(stats: &Value, out: &Path) -> std::io::Result<()> {
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(out, pyjson::dumps(stats, 1) + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carried_fields() {
        assert_eq!(cache_fields(&json!({})), json!({}));
        assert_eq!(
            cache_fields(&json!({"schema": 1, "followers": 3})),
            json!({"graphql_at": null, "languages": []})
        );
        let c = json!({"schema": 2, "provenance": {"graphql_at": "2026-12-01"}, "followers": 3, "languages": null});
        let f = cache_fields(&c);
        assert_eq!(f["followers"], json!(3));
        assert_eq!(f["languages"], json!([]));
        assert_eq!(f["stars"], Value::Null);
        assert_eq!(
            f.as_object()
                .unwrap()
                .keys()
                .next_back()
                .map(String::as_str),
            Some("graphql_at")
        );
    }

    #[test]
    fn branches() {
        let id = super::super::default_identity();
        let b = json!([{"author": "dependabot[bot]"}, {"author": "Ben"}, {}, {"author": null}]);
        assert_eq!(charted_branches(&b, &id).len(), 3);
        assert!(charted_branches(&Value::Null, &id).is_empty());
    }
}
