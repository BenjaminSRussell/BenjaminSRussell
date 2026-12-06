//! The Rust README generator against the original Python (`tests/golden/gen_readme_golden.py`): byte-identical
//! output, or an error where Python raised, over the real inputs and 700 deterministic mutations of them.

use bsr::readme::{self, Env};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

fn apply(base: &Value, delta: &Value) -> Value {
    if delta.is_null() {
        return base.clone();
    }
    if let Some(v) = delta.get("v") {
        return v.clone();
    }
    if let Some(items) = delta.get("i") {
        let mut arr = base.as_array().unwrap().clone();
        for (k, d) in items.as_object().unwrap() {
            let i: usize = k.parse().unwrap();
            arr[i] = apply(&arr[i], d);
        }
        return Value::Array(arr);
    }
    let mut obj: Map<String, Value> = base.as_object().unwrap().clone();
    if let Some(x) = delta.get("x") {
        for k in x.as_array().unwrap() {
            obj.shift_remove(k.as_str().unwrap());
        }
    }
    if let Some(d) = delta.get("d") {
        for (k, dd) in d.as_object().unwrap() {
            let nv = apply(&obj[k], dd);
            obj.insert(k.clone(), nv);
        }
    }
    if let Some(a) = delta.get("a") {
        for (k, v) in a.as_object().unwrap() {
            obj.insert(k.clone(), v.clone());
        }
    }
    Value::Object(obj)
}

fn golden(name: &str) -> Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

#[test]
fn readme_matches_python_on_all_cases() {
    let base = golden("readme_base.json");
    let cases = golden("readme_cases.json");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let env = Env {
        root,
        repo_root: root,
    };
    let (mut ok, mut bad) = (0, Vec::new());
    for c in cases.as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        let cfg = apply(&base["cfg"], &c["cfg"]);
        let stats = apply(&base["stats"], &c["stats"]);
        let readme = base["readmes"][c["readme"].as_str().unwrap()]
            .as_str()
            .unwrap();
        let mut warnings = Vec::new();
        let got = readme::render(
            readme,
            &cfg,
            &stats,
            &env,
            c["sheet_alts"].as_bool().unwrap(),
            &mut warnings,
        );
        match (c.get("error"), got) {
            (Some(_), Err(_)) => ok += 1,
            (Some(e), Ok(_)) => bad.push(format!("{name}: Python raised {e}, Rust rendered")),
            (None, Err(e)) => bad.push(format!("{name}: Rust failed: {e}")),
            (None, Ok(out)) => {
                let sha = format!("{:x}", Sha256::digest(out.as_bytes()));
                let want_warn: Vec<&str> = c["warnings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|w| w.as_str().unwrap())
                    .collect();
                if sha != c["sha256"].as_str().unwrap() {
                    if let Ok(dir) = std::env::var("BSR_DUMP_DIR") {
                        std::fs::write(Path::new(&dir).join(format!("{name}.txt")), &out).unwrap();
                    }
                    if let Some(want) = c.get("out").and_then(|o| o.as_str()) {
                        let at = out
                            .chars()
                            .zip(want.chars())
                            .position(|(a, b)| a != b)
                            .unwrap_or(0);
                        bad.push(format!(
                            "{name}: output differs near char {at}: {:?}",
                            out.chars()
                                .skip(at.saturating_sub(40))
                                .take(120)
                                .collect::<String>()
                        ));
                    } else {
                        if std::env::var("BSR_DUMP").is_ok_and(|n| n == name) {
                            println!("{out}");
                        }
                        bad.push(format!(
                            "{name}: output differs (len {} vs {})",
                            out.chars().count(),
                            c["len"]
                        ));
                    }
                } else if warnings.iter().map(String::as_str).collect::<Vec<_>>() != want_warn {
                    bad.push(format!(
                        "{name}: warnings differ: {warnings:?} vs {want_warn:?}"
                    ));
                } else {
                    ok += 1;
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {} cases differ:\n{}",
        bad.len(),
        ok + bad.len(),
        bad.iter().take(40).cloned().collect::<Vec<_>>().join("\n")
    );
}

#[test]
fn real_readme_is_a_fixed_point() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (cfg, stats) =
        readme::load(&root.join("chart.toml"), &root.join("assets/stats.json")).unwrap();
    let text = std::fs::read_to_string(root.join("README.md"))
        .unwrap()
        .replace("\r\n", "\n");
    let env = Env {
        root,
        repo_root: root,
    };
    let out = readme::render(&text, &cfg, &stats, &env, true, &mut Vec::new()).unwrap();
    assert_eq!(out, text);
    let again = readme::render(&out, &cfg, &stats, &env, true, &mut Vec::new()).unwrap();
    assert_eq!(again, out, "idempotent");
}
