//! `build_stats.main` and `cli`: take the day's soundings and write assets/stats.json v2: one
//! model, validated, written once. Nothing is written when validation fails.

use super::build::{
    FLAGSHIP, MODES, PYPI_PROJECT, SOUNDING_WINDOW_DAYS, cache_fields, charted_branches,
    load_cache, soundings_taken, write_stats,
};
use super::survey::{self, Opts as SurveyOpts, Tree};
use super::{
    Commit, LOGIN, WEEKS, derive, github, identity_from_toml, pypi, releases, tree, truthy,
    week_starts,
};
use crate::date::Date;
use crate::pyops;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What `main` takes (the `cli` arguments).
pub struct Opts {
    pub mode: Option<String>,
    pub out: PathBuf,
    pub cache: Option<PathBuf>,
    pub write_log: bool,
    pub workers: usize,
    pub repos: Vec<String>,
    pub workdir: Option<PathBuf>,
}

/// A `SystemExit("…")`: printed to stderr, exit status 1.
pub type Exit = String;

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or(pyops::none())
}

fn t(v: &Value) -> bool {
    truthy(Some(v))
}

/// `chart.toml` as JSON, `{}` when missing or malformed (`data.load_chart_toml`).
pub fn load_chart_toml(root: &Path) -> Value {
    std::fs::read_to_string(root.join("chart.toml"))
        .ok()
        .and_then(|s| toml::from_str::<toml::Value>(&s).ok())
        .and_then(|v| serde_json::to_value(v).ok())
        .unwrap_or_else(|| json!({}))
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

/// `trial_from_clone`: Scrapy's newest `exports/run-YYYY-MM-DD.json` at HEAD, or None.
pub fn trial_from_clone(git_dir: Option<&Path>) -> Value {
    let Some(git_dir) = git_dir else {
        return Value::Null;
    };
    let rx = Regex::new(r"^exports/run-\d{4}-\d{2}-\d{2}\.json$").unwrap();
    let mut runs: Vec<String> = survey::ls_tree(git_dir, "exports")
        .unwrap_or_default()
        .into_iter()
        .filter(|p| rx.is_match(p))
        .collect();
    runs.sort();
    let Some(last) = runs.last() else {
        return Value::Null;
    };
    let raw = survey::file_at_head(git_dir, last)
        .ok()
        .flatten()
        .unwrap_or_default();
    let Ok(d) = serde_json::from_str::<Value>(&raw) else {
        return Value::Null;
    };
    if !d.is_object() || d.get("rows").is_none() {
        return Value::Null;
    }
    let or_empty = |k: &str| {
        let v = get(&d, k);
        if t(v) { v.clone() } else { json!({}) }
    };
    let fl = |k: &str| {
        let v = get(&d, k);
        let x = if t(v) {
            pyops::float(v).unwrap_or(0.0)
        } else {
            0.0
        };
        json!(x)
    };
    let date = if t(get(&d, "date")) {
        d["date"].clone()
    } else {
        Value::from(last.chars().skip(12).take(10).collect::<String>())
    };
    json!({
        "date": date,
        "host": get(&d, "host"),
        "rows": or_empty("rows"),
        "delta_versions": or_empty("delta_versions"),
        "wall_s": fl("wall_s"),
        "fivexx_rate": fl("fivexx_rate"),
    })
}

/// `assemble`: records and fetched blocks → the v2 model.
#[allow(clippy::too_many_arguments)]
pub fn assemble(
    records: &[Value],
    taken: Date,
    updated_at: &str,
    run_id: &str,
    mode: &str,
    gh: &Value,
    edition: &Value,
    notices: &[Value],
    corrections: Value,
    claims: Value,
    trial: Value,
    sources: Value,
    unsurveyed: Value,
    instruments: Value,
    features: &Map<String, Value>,
    failed_at: Value,
    soundings: Value,
) -> Value {
    let cal = get(gh, "calendar");
    let mut d = derive::derive(
        records,
        taken,
        if cal.is_null() { None } else { Some(cal) },
        derive::SWEEP_MIN_REPOS,
    );
    let mut repos: Vec<Value> = match d.as_object_mut().and_then(|o| o.shift_remove("repos")) {
        Some(Value::Array(a)) => a,
        _ => vec![],
    };
    for r in repos.iter_mut() {
        let name = pyops::s(get(r, "name"));
        let f = features
            .get(&name)
            .filter(|f| t(f))
            .cloned()
            .unwrap_or(json!({}));
        let aliases = if t(get(&f, "aliases")) {
            f["aliases"].clone()
        } else if t(get(r, "aliases")) {
            r["aliases"].clone()
        } else {
            json!([])
        };
        let slot = if t(get(&f, "slot")) {
            f["slot"].clone()
        } else {
            get(r, "slot").clone()
        };
        r["aliases"] = aliases;
        r["slot"] = slot;
    }
    repos.sort_by(|a, b| {
        let ca = pyops::float(get(a, "commits")).unwrap_or(0.0);
        let cb = pyops::float(get(b, "commits")).unwrap_or(0.0);
        cb.total_cmp(&ca)
            .then_with(|| pyops::s(get(a, "name")).cmp(&pyops::s(get(b, "name"))))
    });
    let graphql_at = if t(get(gh, "fetched_at")) {
        gh["fetched_at"].clone()
    } else {
        get(gh, "graphql_at").clone()
    };
    let repo_count = if get(gh, "repo_count").is_null() {
        json!(repos.len() + unsurveyed.as_array().map_or(0, Vec::len))
    } else {
        gh["repo_count"].clone()
    };
    let languages = if t(get(gh, "languages")) {
        gh["languages"].clone()
    } else {
        json!([])
    };
    let numbered: Vec<Value> = notices
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let mut n = n.clone();
            n["n"] = json!(i + 1);
            n
        })
        .collect();
    let mut stats = json!({
        "schema": 2,
        "updated_at": updated_at,
        "taken": taken.iso(),
        "run_id": run_id,
        "provenance": {"mode": mode, "failed_at": failed_at, "soundings_taken": soundings,
                       "instruments": instruments, "graphql_at": graphql_at},
        "login": LOGIN,
        "account_since": get(gh, "account_since"),
        "repo_count": repo_count,
        "followers": get(gh, "followers"),
        "stars": get(gh, "stars"),
        "calendar_total": get(gh, "calendar_total"),
        "calendar_weeks": get(gh, "calendar_weeks"),
        "calendar": cal,
        "languages": languages,
        "repos": repos,
        "unsurveyed": unsurveyed,
        "edition": edition,
        "notices": numbered,
        "corrections": corrections,
        "claims": claims,
        "trial": trial,
        "sources": sources,
    });
    if let (Some(s), Value::Object(d)) = (stats.as_object_mut(), d) {
        for (k, v) in d {
            s.insert(k, v);
        }
    }
    stats
}

/// `ensure_log`: write the computed default log once; never touch a measured session.
pub fn ensure_log(stats: &Value, path: &Path) -> Result<Value, Exit> {
    let ed = get(stats, "edition");
    let version = if t(get(ed, "version")) {
        ed["version"].clone()
    } else {
        json!("0.0.0")
    };
    let existing = crate::pyload::load(path).ok();
    if let Some(e) = existing.as_ref().filter(|e| t(e)) {
        if pyops::eq(get(e, "schema"), &json!(2)) && t(get(e, "measured")) {
            return Ok(e.clone());
        }
    }
    let ex = existing.clone().unwrap_or(Value::Null);
    let machine = get(&ex, "machine");
    let cores = match machine.get("cores") {
        Some(c) => c.clone(),
        None => json!(8),
    };
    let date = if t(get(&ex, "date")) {
        ex["date"].clone()
    } else {
        stats["taken"].clone()
    };
    let log = crate::logsim::default_log(
        &version,
        &date,
        &cores,
        get(machine, "host"),
        crate::logsim::DEFAULT_TARGET,
    );
    let mut errs = crate::logsim::check_log(&log).map_err(|e| pyops::crash(&e))?;
    let schema = &*crate::model::LOG_SCHEMA;
    errs.extend(crate::model::schema_errors(&log, schema, schema, "$"));
    if !errs.is_empty() {
        return Err(format!(
            "log.json would be inconsistent:\n  {}",
            errs.join("\n  ")
        ));
    }
    if !existing.as_ref().is_some_and(|e| pyops::eq(e, &log)) {
        write_stats(&log, path).map_err(|e| e.to_string())?;
    }
    Ok(log)
}

fn today_utc() -> (String, Date) {
    let now = chrono::Utc::now();
    let updated_at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let taken = Date::from_iso(&now.format("%Y-%m-%d").to_string()).expect("today");
    (updated_at, taken)
}

/// `{x:.0%}`.
fn pct0(x: f64) -> String {
    format!("{:.0}%", x * 100.0)
}

/// `build_stats.main`.
pub fn main(root: &Path, o: &Opts) -> Result<Value, Exit> {
    let cfg = load_chart_toml(root);
    let token = github::token_from_env();
    let mut mode = o
        .mode
        .clone()
        .unwrap_or_else(|| if token.is_some() { "live" } else { "cache" }.to_string());
    if !MODES.contains(&mode.as_str()) {
        return Err(format!("ValueError: mode must be one of {MODES:?}"));
    }
    let stats_path = root.join("assets").join("stats.json");
    let cache = load_cache(o.cache.as_deref().unwrap_or(&stats_path))?;
    let (updated_at, taken) = today_utc();
    let run_id = std::env::var("GITHUB_RUN_ID")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "local".into());
    let identity = identity_from_toml(&cfg);
    let owner = identity
        .get("login")
        .and_then(Value::as_str)
        .unwrap_or(LOGIN)
        .to_string();
    let mut features: Map<String, Value> = Map::new();
    for f in get(&cfg, "features").as_array().into_iter().flatten() {
        if f.is_object() && t(get(f, "repo")) {
            features.insert(pyops::s(&f["repo"]), f.clone());
        }
    }
    let flagship = features
        .values()
        .find(|f| get(f, "kind") == "vessel")
        .map(|f| pyops::s(&f["repo"]))
        .unwrap_or_else(|| FLAGSHIP.to_string());
    let mut flagships: Vec<String> = vec![flagship.clone(), "Scrapy".into()];
    for f in features.values() {
        let k = get(f, "kind");
        if k == "vessel" || k == "harbour" {
            flagships.push(pyops::s(&f["repo"]));
        }
    }
    let lines_cfg = tree::lines_config(&cfg).to_value();
    let sources: Vec<Value> = get(&cfg, "sources")
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| {
            json!({"letter": s.get("letter").cloned().unwrap_or(json!("")),
                   "name": s.get("name").cloned().unwrap_or(json!("")),
                   "first": get(s, "first")})
        })
        .collect();

    if mode == "cache-failed" {
        if !pyops::eq(get(&cache, "schema"), &json!(2)) {
            return Err("cache-failed needs a v2 cache; nothing to re-stamp".into());
        }
        let mut stats = cache.clone();
        stats["updated_at"] = json!(updated_at);
        stats["run_id"] = json!(run_id);
        let mut prov = get(&stats, "provenance").clone();
        prov["mode"] = json!("cache-failed");
        prov["failed_at"] = json!(updated_at);
        stats["provenance"] = prov;
        let errs =
            crate::model::validate_opts(&stats, taken, true).map_err(|e| pyops::crash(&e))?;
        if !errs.is_empty() {
            return Err(format!(
                "cache is not a valid v2 model:\n  {}",
                errs.join("\n  ")
            ));
        }
        write_stats(&stats, &o.out).map_err(|e| e.to_string())?;
        println!("mode=cache-failed · re-stamped {}", o.out.display());
        return Ok(stats);
    }

    let mut gh = cache_fields(&cache);
    let mut instruments = json!({
        "clones": "none",
        "graphql": if t(get(&gh, "graphql_at")) { "cache" } else { "none" },
        "rest": "none", "pypi": "none", "releases": "none",
    });
    if t(&cache) && !t(get(&gh, "graphql_at")) {
        println!(
            "cache has no dated GraphQL fetch: followers, stars, account_since and calendar figures are not carried"
        );
    }
    if mode == "live" {
        if let Some(tok) = token.as_deref() {
            let window = (week_starts(taken, WEEKS)[0], taken);
            match github::fetch(tok, &owner, Some(window), &mut github::gql) {
                Ok(v) => {
                    gh = v;
                    instruments["graphql"] = json!("live");
                }
                Err(exc) => {
                    println!("graphql failed, keeping cached fields: {exc}");
                    mode = "cache".into();
                }
            }
        }
    }
    let repo_meta = get(&gh, "repo_meta").clone();
    let names: Vec<String> = if !o.repos.is_empty() {
        o.repos.clone()
    } else if t(&repo_meta) {
        repo_meta
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    } else {
        get(&cache, "repos")
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| pyops::s(get(r, "name")))
            .collect()
    };
    if names.is_empty() {
        return Err("no repository list: no GraphQL and no cache".into());
    }
    let meta = if t(&repo_meta) {
        repo_meta.clone()
    } else {
        github::rest_meta(&owner, &names, token.as_deref())
    };
    if t(&meta) && !t(&repo_meta) {
        let mo = meta.as_object().cloned().unwrap_or_default();
        let complete = names.iter().all(|n| mo.contains_key(n));
        instruments["rest"] = json!(if complete { "live" } else { "partial" });
        if complete && mo.values().any(|m| t(get(m, "languages"))) {
            gh["languages"] = github::languages_from_meta(&meta, 5);
        }
        if complete {
            let stars: i64 = mo
                .values()
                .map(|m| {
                    let s = get(m, "stars");
                    if t(s) {
                        pyops::int(s).unwrap_or(0) as i64
                    } else {
                        0
                    }
                })
                .sum();
            gh["stars"] = json!(stars);
        }
    }
    let mut ed = pypi::edition(PYPI_PROJECT).unwrap_or(Value::Null);
    if t(&ed) {
        instruments["pypi"] = json!("live");
    } else if t(get(&cache, "edition")) {
        let mut e = cache["edition"].clone();
        e["stale"] = json!(true);
        if e.get("status").is_none() {
            e["status"] = Value::Null;
        }
        if e.get("wheels").is_none() {
            e["wheels"] = json!([]);
        }
        ed = e;
        instruments["pypi"] = json!("cache");
    }

    let tmp = match &o.workdir {
        Some(_) => None,
        None => {
            let d = std::env::temp_dir().join(format!("bsr-stats-{}", std::process::id()));
            std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
            Some(d)
        }
    };
    let wd = o.workdir.clone().or(tmp.clone()).expect("workdir");
    let body = (|| -> Result<_, Exit> {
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
        let mut keep = vec![owner.clone()];
        keep.extend(flagships.iter().cloned());
        let results: HashMap<String, Option<survey::Surveyed>> =
            survey::survey_all(&names, &wd, &sopts, &keep, o.workers)
                .into_iter()
                .collect();
        let cached_v2: HashMap<String, Value> = if pyops::eq(get(&cache, "schema"), &json!(2)) {
            get(&cache, "repos")
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| (pyops::s(get(r, "name")), r.clone()))
                .collect()
        } else {
            HashMap::new()
        };
        let mut records: Vec<Value> = vec![];
        let mut failed: Vec<String> = vec![];
        let mut profile_commits: Vec<Commit> = vec![];
        let mut scrapy_dir: Option<PathBuf> = None;
        let mut git_dirs: HashMap<String, PathBuf> = HashMap::new();
        for name in &names {
            let mut rec = match results.get(name).cloned().flatten() {
                Some(s) => {
                    instruments["clones"] = json!("live");
                    let mut rec = s.rec;
                    let gd = rec
                        .as_object_mut()
                        .and_then(|o| o.shift_remove("_git_dir"))
                        .filter(|v| t(v))
                        .map(|v| PathBuf::from(pyops::s(&v)));
                    if let Some(gd) = &gd {
                        git_dirs.insert(name.clone(), gd.clone());
                    }
                    if *name == owner {
                        profile_commits = s.commits.unwrap_or_default();
                    }
                    if name == "Scrapy" {
                        scrapy_dir = gd;
                    }
                    rec
                }
                None => match cached_v2.get(name) {
                    Some(c) => {
                        let mut rec = c.clone();
                        let since = if t(get(c, "stale_since")) {
                            c["stale_since"].clone()
                        } else {
                            get(&cache, "taken").clone()
                        };
                        rec["stale"] = json!(true);
                        rec["stale_since"] = since;
                        rec
                    }
                    None => {
                        failed.push(name.clone());
                        continue;
                    }
                },
            };
            let m = meta
                .get(name)
                .filter(|m| t(m))
                .cloned()
                .unwrap_or(json!({}));
            let charted = charted_branches(get(&rec, "stale_branches"), &identity);
            let count = charted.len();
            rec["stale_branches"] = json!(charted);
            rec["stale_branch_count"] = json!(count);
            let kind = features
                .get(name)
                .map(|f| get(f, "kind").clone())
                .unwrap_or(Value::Null);
            if kind != "harbour" && name != "Scrapy" {
                rec["stale_branches"] = json!([]);
            }
            let archived = match m.get("archived") {
                Some(v) => t(v),
                None => rec.get("archived").map(t).unwrap_or(false),
            };
            rec["archived"] = json!(archived);
            for k in ["stars", "language"] {
                rec[k] = match m.get(k) {
                    Some(v) => v.clone(),
                    None => get(&rec, k).clone(),
                };
            }
            if flagships.contains(name) {
                let br = get(&m, "default_branch");
                let branch = if t(br) { pyops::s(br) } else { "main".into() };
                match github::rest_runs(&owner, name, token.as_deref(), &branch, 5) {
                    Some(ci) => rec["ci"] = ci,
                    None => {
                        if let Some(c) = cached_v2.get(name).filter(|c| t(get(c, "ci"))) {
                            let mut ci = c["ci"].clone();
                            ci["stale"] = json!(true);
                            rec["ci"] = ci;
                        }
                    }
                }
            }
            records.push(rec);
        }
        if records.is_empty() {
            return Err("no history and no cache: nothing ships".into());
        }
        let trial = trial_from_clone(scrapy_dir.as_deref());
        let base = crate::claims::claims(&cfg).map_err(|e| pyops::crash(&e))?;
        let (claims, line) = crate::claims::verify_scrape_interval(&base, |repo, sha, path| {
            git_dirs
                .get(repo)
                .and_then(|d| survey::file_at(d, &pyops::s(sha), path))
        })
        .map_err(|e| pyops::crash(&e))?;
        if let Some(line) = line {
            println!("{line}");
        }
        let hand: Vec<Value> = get(&cfg, "notices")
            .as_array()
            .into_iter()
            .flatten()
            .filter(|n| n.is_object())
            .cloned()
            .collect();
        let cached_notices = get(&cache, "notices").as_array().map(Vec::as_slice);
        let notices = releases::notices(
            &flagship,
            if ed.is_null() { None } else { Some(&ed) },
            &profile_commits,
            &hand,
            token.as_deref(),
            &owner,
            &owner,
            Some(&identity),
            cached_notices,
        );
        instruments["releases"] =
            json!(
                if github::rest_releases(&owner, &flagship, token.as_deref()).is_some() {
                    "live"
                } else if t(get(&cache, "notices")) {
                    "cache"
                } else {
                    "none"
                }
            );
        Ok((records, failed, profile_commits, trial, claims, notices))
    })();
    if let Some(d) = &tmp {
        let _ = std::fs::remove_dir_all(d);
    }
    let (records, failed, profile_commits, trial, claims, notices) = body?;

    let known: Vec<String> = if t(get(&gh, "repo_meta")) {
        gh["repo_meta"]
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    } else {
        vec![]
    };
    let surveyed: Vec<String> = records.iter().map(|r| pyops::s(get(r, "name"))).collect();
    let unsurveyed = derive::unsurveyed(&known, &surveyed, &failed);
    let stats = assemble(
        &records,
        taken,
        &updated_at,
        &run_id,
        &mode,
        &gh,
        &ed,
        &notices,
        derive::corrections(&profile_commits, Some(&identity)),
        claims,
        trial,
        json!(sources),
        unsurveyed,
        instruments,
        &features,
        Value::Null,
        soundings_taken(root, &o.out, SOUNDING_WINDOW_DAYS),
    );
    let errs = crate::model::validate(&stats, taken).map_err(|e| pyops::crash(&e))?;
    if !errs.is_empty() {
        return Err(format!(
            "model invalid; nothing written:\n  {}",
            errs.join("\n  ")
        ));
    }
    write_stats(&stats, &o.out).map_err(|e| e.to_string())?;
    if o.write_log {
        ensure_log(&stats, &root.join("assets").join("log.json"))?;
    }
    report(&stats, &mode, &owner);
    Ok(stats)
}

fn report(stats: &Value, mode: &str, owner: &str) {
    let s = pyops::s;
    let v = get(stats, "variation");
    let cc = get(stats, "calendar_check");
    let cal = get(stats, "calendar");
    let in_window: i64 = get(stats, "weeks")
        .as_array()
        .into_iter()
        .flatten()
        .map(|w| get(w, "n").as_i64().unwrap_or(0))
        .sum();
    let co = get(stats, "coauthored_total");
    let ag = get(stats, "agent_authored");
    let si = get(get(stats, "claims"), "scrape_interval");
    let names: Vec<String> = get(ag, "names")
        .as_object()
        .map(|m| m.iter().map(|(k, v)| format!("{k} {}", s(v))).collect())
        .unwrap_or_default();
    let names = if names.is_empty() {
        "none".to_string()
    } else {
        names.join(", ")
    };
    let automation = if t(get(ag, "automation")) {
        s(get(ag, "automation"))
    } else {
        "none".into()
    };
    println!(
        "agents authored {} more ({names}); automation {automation} · scrape_interval {} {} ({})",
        s(get(ag, "total")),
        s(get(si, "value")),
        s(get(si, "unit")),
        if t(get(si, "measured")) {
            "measured"
        } else {
            "not measured"
        }
    );
    let sweeps: Vec<String> = get(stats, "sweep_dates")
        .as_array()
        .into_iter()
        .flatten()
        .map(s)
        .collect();
    let sweeps = if sweeps.is_empty() {
        "none".to_string()
    } else {
        sweeps.join(", ")
    };
    let mut line = format!(
        "mode={mode} · {} repos · {} commits authored by {owner} on HEAD ({} merges, {} with co-author trailers, {} naming an agent) of {} by anyone · sweeps {sweeps} · {in_window} in the 52 clone weeks",
        get(stats, "repos").as_array().map_or(0, Vec::len),
        s(get(stats, "commits")),
        s(get(stats, "merges")),
        s(get(co, "count")),
        s(get(co, "agent")),
        s(get(stats, "all_hands")),
    );
    if t(cc) {
        let dis = get(cc, "disagreement");
        let x = if t(dis) {
            pyops::float(dis).unwrap_or(0.0)
        } else {
            0.0
        };
        line += &format!(
            " vs {} GitHub credits on the same repos ({} apart)",
            s(get(cc, "calendar")),
            pct0(x)
        );
    }
    if t(cal) {
        line += &format!(
            " · GitHub's green squares {} = commits {} + issues {} + PRs {} + reviews {} + private {}",
            s(get(cal, "all")),
            s(get(cal, "commits")),
            s(get(cal, "issues")),
            s(get(cal, "pull_requests")),
            s(get(cal, "reviews")),
            s(get(cal, "restricted")),
        );
    }
    let hw = get(get(stats, "tide"), "hw");
    line += &format!(
        " · GitHub's all-time commit credit {} · Var. {}h ({}) · HW {} wk of {} ({}, {} days) · N={}",
        s(get(stats, "calendar_total")),
        s(get(v, "hour")),
        s(get(v, "year")),
        s(get(hw, "n")),
        s(get(hw, "start")),
        s(get(hw, "cause")),
        s(get(hw, "cause_days")),
        get(stats, "notices").as_array().map_or(0, Vec::len),
    );
    println!("{line}");
}
