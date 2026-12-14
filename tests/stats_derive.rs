//! `bsr::stats::derive` against the original `scripts/data/derive.py` (`tests/golden/gen_stats_derive.py`):
//! every case's output, serialized as `json.dumps(indent=1, ensure_ascii=False)`, byte for byte.

use bsr::date::Date;
use bsr::pyjson;
use bsr::stats::Commit;
use bsr::stats::derive as d;
use serde_json::{Value, json};
use std::path::Path;

fn date(v: &Value) -> Date {
    Date::from_iso(v.as_str().unwrap()).unwrap()
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_string())
        .collect()
}

fn commit(v: &Value) -> Commit {
    let s = |k: &str| v[k].as_str().unwrap().to_string();
    Commit {
        sha: s("sha"),
        when: s("when"),
        name: s("name"),
        email: s("email"),
        subject: s("subject"),
        parents: v["parents"].as_u64().unwrap() as usize,
        co_authors: strings(&v["co_authors"]),
    }
}

fn run(kind: &str, inp: &Value) -> Value {
    match kind {
        "derive" => d::derive(
            inp["repos"].as_array().unwrap(),
            date(&inp["taken"]),
            inp.get("calendar"),
            inp["sweep_min"].as_i64().unwrap(),
        ),
        "tide" => d::tide(
            inp["weeks"].as_array().unwrap(),
            inp["repos"].as_array().unwrap(),
        ),
        "variation" => d::variation(
            inp["repos"].as_array().unwrap(),
            date(&inp["taken"]),
            inp["min_days"].as_i64().unwrap(),
        ),
        "corrections" => {
            let commits: Vec<Commit> = inp["commits"]
                .as_array()
                .unwrap()
                .iter()
                .map(commit)
                .collect();
            d::corrections(&commits, inp.get("identity").filter(|v| !v.is_null()))
        }
        "unsurveyed" => d::unsurveyed(
            &strings(&inp["known"]),
            &strings(&inp["surveyed"]),
            &strings(&inp["failed"]),
        ),
        "units" => units(),
        other => panic!("unknown case kind {other}"),
    }
}

/// The small functions over the same arguments the generator used.
fn units() -> Value {
    let golden = load("units.out.json");
    let st: Vec<Value> = golden["sweep_threshold"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            let (n, m) = (t[0].as_u64().unwrap() as usize, t[1].as_i64().unwrap());
            json!([n, m, d::sweep_threshold(n, m)])
        })
        .collect();
    let cd: Vec<Value> = golden["circ_diff"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            let (a, b) = (t[0].as_i64().unwrap(), t[1].as_i64().unwrap());
            json!([a, b, d::circ_diff(a, b)])
        })
        .collect();
    let cr: Vec<Value> = golden["consecutive_run"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            let ds: Vec<Date> = t[0].as_array().unwrap().iter().map(date).collect();
            json!([
                t[0],
                t[1],
                t[2],
                d::consecutive_run(&ds, date(&t[1]), date(&t[2]))
            ])
        })
        .collect();
    json!({"sweep_threshold": st, "circ_diff": cd, "consecutive_run": cr})
}

/// `s[lo..hi]`, widened to char boundaries.
fn window(s: &str, mut lo: usize, hi: usize) -> &str {
    let mut hi = hi.min(s.len());
    while !s.is_char_boundary(lo) {
        lo -= 1;
    }
    while !s.is_char_boundary(hi) {
        hi += 1;
    }
    &s[lo..hi]
}

fn dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/stats/derive")
}

fn load(name: &str) -> Value {
    let text = std::fs::read_to_string(dir().join(name)).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn derive_matches_python() {
    let mut names: Vec<String> = std::fs::read_dir(dir())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".json") && !n.ends_with(".out.json"))
        .collect();
    names.sort();
    assert!(names.len() >= 20, "only {} cases", names.len());
    let mut failed = Vec::new();
    for name in &names {
        let case = load(name);
        let out = run(case["kind"].as_str().unwrap(), &case["input"]);
        let got = pyjson::dumps(&out, 1) + "\n";
        let want = std::fs::read_to_string(dir().join(name.replace(".json", ".out.json")))
            .unwrap()
            .replace("\r\n", "\n");
        if got != want {
            let at = got
                .bytes()
                .zip(want.bytes())
                .position(|(a, b)| a != b)
                .unwrap_or(got.len().min(want.len()));
            let lo = at.saturating_sub(200);
            eprintln!(
                "{name}: differs at byte {at}\n--- rust\n{}\n--- python\n{}",
                window(&got, lo, at + 200),
                window(&want, lo, at + 200)
            );
            failed.push(name.clone());
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {} cases differ: {failed:?}",
        failed.len(),
        names.len()
    );
    println!("{} cases match", names.len());
}
