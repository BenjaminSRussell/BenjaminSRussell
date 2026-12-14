//! `stats::github`, `stats::pypi` and `stats::releases` against the original Python modules, offline.
//! `tests/golden/gen_stats_net.py` ran the Python on every case in `tests/golden/stats/net/cases.json`
//! with `gql`, `_rest`, `urlopen` and the clock monkeypatched; here the Rust runs on the same inputs
//! through its injected fetchers, and each result must match the Python's `json.dumps(indent=2)` byte
//! for byte. No case touches the network.

use bsr::date::Date;
use bsr::pyjson::dumps;
use bsr::stats::github::{self, Headers};
use bsr::stats::{Commit, pypi, releases};
use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use std::path::Path;

fn dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/stats/net")
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn opt_s(v: &Value) -> Option<&str> {
    v.as_str()
}

fn outcome(r: Result<Value, String>) -> Map<String, Value> {
    let mut m = Map::new();
    match r {
        Ok(v) => m.insert("result".into(), v),
        Err(_) => m.insert("raised".into(), json!(true)),
    };
    m
}

fn opt(v: Option<Value>) -> Value {
    v.unwrap_or(Value::Null)
}

fn commits(c: &Value) -> Vec<Commit> {
    c.get("commits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|x| Commit {
            sha: s(&x["sha"]).into(),
            when: s(&x["when"]).into(),
            name: s(&x["name"]).into(),
            email: s(&x["email"]).into(),
            subject: s(&x["subject"]).into(),
            parents: 1,
            co_authors: vec![],
        })
        .collect()
}

fn hdrs(h: &Headers) -> Value {
    Value::Array(
        h.iter()
            .map(|(k, v)| json!([k.to_lowercase(), v]))
            .collect(),
    )
}

/// The canned answer a case gives to a request: the body, or the error urllib would raise.
fn answer(c: &Value) -> Result<Vec<u8>, String> {
    if let Some(code) = c.get("http_error") {
        return Err(format!("HTTP Error {code}: Error"));
    }
    if c.get("url_error").is_some() {
        return Err("<urlopen error unreachable>".into());
    }
    Ok(s(&c["body"]).as_bytes().to_vec())
}

/// `_rest` answering from the case's recorded responses, recording each `[path, token]`.
fn with_rest<T>(c: &Value, f: impl FnOnce(&mut github::Rest) -> T) -> (T, Value) {
    let mut calls = Vec::new();
    let responses = c["responses"].clone();
    let mut rest = |path: &str, token: Option<&str>| -> Option<Value> {
        calls.push(json!([path, token]));
        responses.get(path).cloned().filter(|v| !v.is_null())
    };
    let out = f(&mut rest);
    (out, Value::Array(calls))
}

fn run_fetch(c: &Value) -> Map<String, Value> {
    let now: DateTime<Utc> = DateTime::parse_from_rfc3339(s(&c["now"]))
        .unwrap()
        .with_timezone(&Utc);
    let window = c["window"].as_array().map(|w| {
        (
            Date::from_iso(s(&w[0])).unwrap(),
            Date::from_iso(s(&w[1])).unwrap(),
        )
    });
    let mut calls = Vec::new();
    let mut gql = |_token: &str, query: &str, vars: &Value| -> Result<Value, String> {
        let kind = match query {
            q if q == github::QUERY_USER => "user",
            q if q == github::QUERY_YEAR => "year",
            q if q == github::QUERY_WINDOW => "window",
            _ => panic!("unknown query"),
        };
        calls.push(json!([kind, vars]));
        match kind {
            "user" => Ok(c["user"].clone()),
            "year" => {
                let y = &s(&vars["from"])[..4];
                match c["years"].get(y).filter(|v| !v.is_null()) {
                    Some(n) => Ok(
                        json!({"user": {"contributionsCollection": {"totalCommitContributions": n}}}),
                    ),
                    None => Err("RuntimeError: year failed".into()),
                }
            }
            _ => Ok(c["window_resp"].clone()),
        }
    };
    let r = github::fetch_at(s(&c["token"]), s(&c["login"]), window, &mut gql, now);
    let mut m = outcome(r);
    m.insert("calls".into(), Value::Array(calls));
    m
}

/// A GET or POST answering from the case, recording the request as the Python test's urlopen saw it.
fn run_http(
    c: &Value,
    timeout: u64,
    f: impl FnOnce(&mut github::Post) -> Result<Value, String>,
) -> Map<String, Value> {
    let mut seen = Map::new();
    let mut post = |url: &str, h: &Headers, body: &[u8]| -> Result<Vec<u8>, String> {
        seen.insert("url".into(), json!(url));
        seen.insert("headers".into(), hdrs(h));
        if !body.is_empty() {
            seen.insert("body".into(), json!(String::from_utf8_lossy(body)));
        }
        seen.insert("timeout".into(), json!(timeout));
        answer(c)
    };
    let r = f(&mut post);
    let mut m = outcome(r);
    m.insert("request".into(), Value::Object(seen));
    m
}

fn run(c: &Value) -> Value {
    let kind = s(&c["kind"]);
    let mut m = match kind {
        "fetch" => run_fetch(c),
        "gql_http" => {
            let q = match s(&c["query"]) {
                "QUERY_USER" => github::QUERY_USER,
                "QUERY_YEAR" => github::QUERY_YEAR,
                _ => github::QUERY_WINDOW,
            };
            run_http(c, github::GQL_TIMEOUT, |post| {
                github::gql_via(s(&c["token"]), q, &c["variables"], post)
            })
        }
        "rest_http" => run_http(c, github::REST_TIMEOUT, |post| {
            let mut get = |u: &str, h: &Headers| post(u, h, b"");
            Ok(opt(github::rest_via(
                s(&c["path"]),
                opt_s(&c["token"]),
                &mut get,
            )))
        }),
        "edition_http" => run_http(c, pypi::TIMEOUT, |post| {
            let mut get = |u: &str, h: &Headers| post(u, h, b"");
            Ok(opt(pypi::edition_via(s(&c["project"]), &mut get)))
        }),
        "languages_from_meta" => outcome(Ok(github::languages_from_meta(
            &c["meta"],
            c["top"].as_u64().unwrap() as usize,
        ))),
        "rest" => {
            let a = &c["args"];
            let (owner, repo, token) = (s(&a["owner"]), s(&a["repo"]), opt_s(&a["token"]));
            let (r, calls) = with_rest(c, |rest| match s(&c["fn"]) {
                "repo" => opt(github::rest_repo_with(rest, owner, repo, token)),
                "languages" => opt(github::rest_languages_with(rest, owner, repo, token)),
                "releases" => opt(github::rest_releases_with(rest, owner, repo, token)),
                "runs" => opt(github::rest_runs_with(
                    rest,
                    owner,
                    repo,
                    token,
                    s(&a["branch"]),
                    a["n"].as_u64().unwrap() as usize,
                )),
                "meta" => {
                    let repos: Vec<String> = a["repos"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|r| s(r).to_string())
                        .collect();
                    github::rest_meta_with(rest, owner, &repos, token)
                }
                other => panic!("unknown rest fn {other}"),
            });
            let mut m = outcome(Ok(r));
            m.insert("calls".into(), calls);
            m
        }
        "pypi_parse" => outcome(pypi::parse(&c["doc"], s(&c["project"]))),
        "wheel_tag" => outcome(Ok(json!(
            c["filenames"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| pypi::wheel_tag(s(f)))
                .collect::<Vec<_>>()
        ))),
        "from_releases" => {
            let (r, calls) = with_rest(c, |rest| {
                releases::from_releases_with(
                    rest,
                    s(&c["owner"]),
                    s(&c["repo"]),
                    opt_s(&c["token"]),
                )
            });
            let mut m = outcome(Ok(opt(r.map(Value::Array))));
            m.insert("calls".into(), calls);
            m
        }
        "from_pypi" => outcome(Ok(json!(releases::from_pypi(
            s(&c["repo"]),
            Some(&c["ed"]).filter(|v| !v.is_null())
        )))),
        "from_commits" => outcome(Ok(json!(releases::from_commits(
            s(&c["repo"]),
            &commits(c),
            Some(&c["identity"]).filter(|v| !v.is_null()),
            s(&c["owner"]),
        )))),
        "hand_notice" => outcome(Ok(json!(
            c["hand"]
                .as_array()
                .unwrap()
                .iter()
                .map(releases::hand_notice)
                .collect::<Vec<_>>()
        ))),
        "notices" => {
            let hand = c["hand"].as_array().cloned().unwrap_or_default();
            let cached = c["cached"].as_array().cloned();
            let cms = commits(c);
            let (r, calls) = with_rest(c, |rest| {
                releases::notices_with(
                    rest,
                    s(&c["flagship"]),
                    Some(&c["ed"]).filter(|v| !v.is_null()),
                    &cms,
                    &hand,
                    opt_s(&c["token"]),
                    s(&c["owner"]),
                    s(&c["profile_repo"]),
                    Some(&c["identity"]).filter(|v| !v.is_null()),
                    cached.as_deref(),
                )
            });
            let mut m = outcome(Ok(json!(r)));
            m.insert("calls".into(), calls);
            m
        }
        other => panic!("unknown case kind {other}"),
    };
    // The Python writes `calls`/`request` after the result; keep that order.
    let mut out = Map::new();
    for k in ["result", "raised", "calls", "request"] {
        if let Some(v) = m.remove(k) {
            out.insert(k.into(), v);
        }
    }
    Value::Object(out)
}

#[test]
fn net_modules_match_python() {
    let text = std::fs::read_to_string(dir().join("cases.json")).unwrap();
    let cases: Value = serde_json::from_str(&text).unwrap();
    let cases = cases.as_array().unwrap();
    assert!(
        cases.len() >= 50,
        "expected the full case list, got {}",
        cases.len()
    );
    let mut failed = Vec::new();
    for c in cases {
        let name = s(&c["name"]);
        let want = std::fs::read_to_string(dir().join(format!("{name}.json")))
            .unwrap()
            .replace("\r\n", "\n");
        let got = dumps(&run(c), 2) + "\n";
        if got != want {
            let diff = similar::TextDiff::from_lines(&want, &got)
                .unified_diff()
                .header("python", "rust")
                .to_string();
            failed.push(format!("{name}:\n{diff}"));
        }
    }
    assert!(
        failed.is_empty(),
        "{} case(s) differ:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

#[test]
fn compact_dumps_matches_json_dumps() {
    let v = json!({"a": [1, 2.5, null, true], "b": "caf\u{e9} \u{1F600} \"q\"\n\u{1f}", "c": {}});
    assert_eq!(
        github::dumps_compact(&v),
        r#"{"a": [1, 2.5, null, true], "b": "caf\u00e9 \ud83d\ude00 \"q\"\n\u001f", "c": {}}"#
    );
}

#[test]
fn headers_without_token() {
    let h = github::headers(None);
    assert_eq!(h.len(), 2);
    assert!(
        github::headers(Some(""))
            .iter()
            .all(|(k, _)| k != "Authorization")
    );
}

/// The one live check (a public, unauthenticated GET): `cargo test --test stats_net -- --ignored live_`
/// prints the Rust edition for rustmapper, to compare with `python3 -c 'from data import pypi; ...'`.
#[test]
#[ignore = "touches the network"]
fn live_pypi_edition() {
    let ed = pypi::edition("rustmapper").expect("pypi answered");
    println!("RUST-EDITION {}", dumps(&ed, 2));
}
