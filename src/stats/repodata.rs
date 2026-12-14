//! `scripts/fetch_repodata.py`: survey the repositories themselves, a thin CLI over [`survey`].
//!
//! Bare, blobless clones; `%aI` author dates; the identity from chart.toml `[identity]`. Prints a table
//! and optionally dumps the records (without history). It does not write assets/stats.json: `bsr stats`
//! does.

use super::run::load_chart_toml;
use super::survey::{self, Opts as SurveyOpts, Surveyed, Tree};
use super::{identity_from_toml, tree};
use crate::date::Date;
use crate::pyjson;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// What `main` takes (the `fetch_repodata.py` arguments).
pub struct Opts {
    pub repos: Vec<String>,
    pub json_out: Option<PathBuf>,
    pub workers: usize,
}

fn lines_cfg_of(v: &Value) -> tree::LinesCfg {
    tree::lines_config(&json!({ "lines": v }))
}

fn tree_facts(p: &Path, repo: &str, v: &Value) -> Value {
    tree::tree_facts(p, repo, Some(&lines_cfg_of(v)))
}

fn scan_head(p: &Path, repo: &str, v: &Value) -> Value {
    tree::scan_head(p, repo, Some(&lines_cfg_of(v)))
}

/// Python's `str(x)` for the JSON scalars a record holds.
fn s(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "None".into(),
        Some(Value::String(x)) => x.clone(),
        Some(Value::Bool(b)) => (if *b { "True" } else { "False" }).into(),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => other.to_string(),
    }
}

fn num(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).unwrap_or(0.0)
}

/// `max(range(24), key=lambda h: (hours[h], -h))`: the busiest hour, the earliest on a tie.
fn modal_hour(hours: &[f64]) -> usize {
    let mut best = 0;
    for h in 1..24 {
        if hours.get(h).copied().unwrap_or(0.0) > hours.get(best).copied().unwrap_or(0.0) {
            best = h;
        }
    }
    best
}

fn hours_of(r: &Value) -> Vec<f64> {
    (0..24)
        .map(|h| num(r.get("hours").and_then(|a| a.get(h))))
        .collect()
}

/// The table `main` prints and the rows it dumps, from `survey_all`'s results in `names` order.
pub fn report(names: &[String], results: &[(String, Option<Value>)]) -> (String, Vec<Value>) {
    let mut out = String::new();
    let mut rows: Vec<Value> = Vec::new();
    out.push_str(&format!(
        "{:28} {:>5} {:>5} {:>5} {:>7}  first        last        others\n",
        "repo", "ben", "all", "days", "modal h"
    ));
    for name in names {
        let rec = results
            .iter()
            .find(|(k, _)| k == name)
            .and_then(|(_, r)| r.as_ref())
            .filter(|r| r.as_object().is_some_and(|o| !o.is_empty()));
        let Some(rec) = rec else {
            out.push_str(&format!(
                "{:28} {:>5} {:>5} {:>5} {:>7}  clone failed or no history\n",
                name, "—", "—", "—", "—"
            ));
            continue;
        };
        let mut r = rec.clone();
        if let Some(o) = r.as_object_mut() {
            o.shift_remove("_commits");
            o.shift_remove("_git_dir");
        }
        let modal = if super::truthy(r.get("commit_days")) {
            modal_hour(&hours_of(&r)).to_string()
        } else {
            "None".into()
        };
        let others: Vec<String> = r
            .get("others")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|o| {
                format!(
                    "{} {}{}",
                    s(o.get("name")),
                    s(o.get("commits")),
                    if super::truthy(o.get("bot")) {
                        "·bot"
                    } else {
                        ""
                    }
                )
            })
            .collect();
        out.push_str(&format!(
            "{:28} {:>5} {:>5} {:>5} {:>7}  {}  {}  {}\n",
            name,
            s(r.get("commits")),
            s(r.get("all_hands")),
            s(r.get("commit_days")),
            modal,
            s(r.get("first")),
            s(r.get("last")),
            others.join(", ")
        ));
        rows.push(r);
    }
    let total = |k: &str| -> String {
        let t = rows.iter().map(|r| num(r.get(k))).fold(0.0, |a, b| a + b);
        format!("{t}")
    };
    let mut hours = [0.0f64; 24];
    for r in &rows {
        for (h, x) in hours_of(r).into_iter().enumerate() {
            hours[h] += x;
        }
    }
    out.push_str(&format!(
        "{} repos · {} commits (author-filtered) · {} all hands · {} commit-days · modal author-local hour {}h\n",
        rows.len(),
        total("commits"),
        total("all_hands"),
        total("commit_days"),
        modal_hour(&hours)
    ));
    (out, rows)
}

/// `json.dump(rows, fh, indent=1)` plus the trailing newline (ASCII escapes, as Python's default).
pub fn dump_rows(rows: &[Value]) -> String {
    let mut text = pyjson::dumps_ascii(&Value::Array(rows.to_vec()), 1);
    text.push('\n');
    text
}

/// `fetch_repodata.main`.
pub fn main(root: &Path, o: &Opts) -> Result<i32, String> {
    let mut names = o.repos.clone();
    if names.is_empty() {
        let path = root.join("assets").join("stats.json");
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let stats: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        names = stats
            .get("repos")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|r| s(r.get("name")))
            .collect();
    }
    let cfg = load_chart_toml(root);
    let identity = identity_from_toml(&cfg);
    let owner = s(identity.get("login"));
    let lines_cfg = tree::lines_config(&cfg).to_value();
    let taken =
        Date::from_iso(&chrono::Utc::now().format("%Y-%m-%d").to_string()).ok_or("today")?;
    let tmp = std::env::temp_dir().join(format!("bsr-survey-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let sopts = SurveyOpts {
        taken: Some(taken),
        owner: &owner,
        ..SurveyOpts::new(
            &identity,
            &lines_cfg,
            Some(Tree {
                facts: tree_facts,
                scan_head,
            }),
        )
    };
    let res = survey::survey_all(&names, &tmp, &sopts, &[], o.workers);
    let _ = std::fs::remove_dir_all(&tmp);
    let results: Vec<(String, Option<Value>)> = res
        .into_iter()
        .map(|(k, r)| (k, r.map(|Surveyed { rec, .. }| rec)))
        .collect();
    let (table, rows) = report(&names, &results);
    print!("{table}");
    if let Some(p) = &o.json_out {
        std::fs::write(p, dump_rows(&rows)).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(0)
}
