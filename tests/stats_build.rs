//! `bsr::stats::build` and `bsr::stats::run` (the orchestration layer of `scripts/build_stats.py`) against the
//! Python (`tests/golden/gen_stats_build.py`): cache_fields, charted_branches, assemble, ensure_log and
//! trial_from_clone over offline fixtures, and `bsr stats --mode cache-failed` against
//! `python scripts/build_stats.py --mode cache-failed`. Every result is printed as
//! `json.dumps(indent=1, ensure_ascii=False)` and compared byte for byte.

use bsr::date::Date;
use bsr::pyjson;
use bsr::stats::build::{cache_fields, charted_branches};
use bsr::stats::default_identity;
use bsr::stats::run::{assemble, ensure_log, trial_from_clone};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const RUN_ID: &str = "424242";
const GIT_ENV: [(&str, &str); 6] = [
    ("GIT_AUTHOR_NAME", "Test"),
    ("GIT_AUTHOR_EMAIL", "test@example.invalid"),
    ("GIT_AUTHOR_DATE", "2026-01-02T03:04:05+00:00"),
    ("GIT_COMMITTER_NAME", "Test"),
    ("GIT_COMMITTER_EMAIL", "test@example.invalid"),
    ("GIT_COMMITTER_DATE", "2026-01-02T03:04:05+00:00"),
];

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/stats/build")
}

fn read(name: &str) -> String {
    std::fs::read_to_string(dir().join(name))
        .unwrap()
        .replace("\r\n", "\n")
}

fn load(name: &str) -> Value {
    serde_json::from_str(&read(name)).unwrap()
}

fn date(v: &Value) -> Date {
    Date::from_iso(v.as_str().unwrap()).unwrap()
}

fn scratch() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // Tests run in parallel and Windows' clock is coarse: the counter keeps two scratch dirs apart.
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let p = std::env::temp_dir().join(format!(
        "bsr-stats-build-{}-{nanos}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn remove_tree(p: &Path) {
    // git marks its objects read-only, which Windows refuses to delete.
    fn writable(p: &Path) {
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                writable(&e.path());
            }
        }
        if let Ok(m) = std::fs::metadata(p) {
            let mut perm = m.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            let _ = std::fs::set_permissions(p, perm);
        }
    }
    writable(p);
    let _ = std::fs::remove_dir_all(p);
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args([
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.safecrlf=false",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .envs(GIT_ENV)
        .env_remove("GIT_DIR")
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The generator's `write_repo`: one commit per entry of `commits` ([[path, text | null], ...]); the `.git`.
fn write_repo(d: &Path, commits: &Value) -> PathBuf {
    std::fs::create_dir_all(d).unwrap();
    git(d, &["init", "-q"]);
    for (i, files) in commits.as_array().unwrap().iter().enumerate() {
        for f in files.as_array().unwrap() {
            let path = f[0].as_str().unwrap();
            let full = path.split('/').fold(d.to_path_buf(), |p, seg| p.join(seg));
            match f[1].as_str() {
                None => std::fs::remove_file(&full).unwrap(),
                Some(text) => {
                    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
                    std::fs::write(&full, text.as_bytes()).unwrap();
                }
            }
        }
        git(d, &["add", "-A"]);
        let msg = format!("c{i}");
        git(
            d,
            &[
                "commit",
                "-q",
                "--no-verify",
                "--allow-empty",
                "-m",
                msg.as_str(),
            ],
        );
    }
    d.join(".git")
}

/// The generator's `apply_patch`: `[[path, value], ...]`; `"@today"` is today's UTC date.
fn apply_patch(obj: &mut Value, patch: &Value, today: &str) {
    for p in patch.as_array().unwrap() {
        let value = if p[1] == "@today" {
            json!(today)
        } else {
            p[1].clone()
        };
        let mut cur = &mut *obj;
        for k in p[0].as_array().unwrap() {
            cur = match k {
                Value::String(s) => &mut cur[s.as_str()],
                Value::Number(n) => &mut cur[n.as_u64().unwrap() as usize],
                other => panic!("bad patch key {other}"),
            };
        }
        *cur = value;
    }
}

/// The generator's `mask`: the clock's fields, line by line in the indent=1 text.
fn mask(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            for prefix in [" \"updated_at\": ", " \"taken\": ", "  \"failed_at\": "] {
                if line.starts_with(prefix) && line[prefix.len()..].starts_with('"') {
                    let comma = if line.ends_with(',') { "," } else { "" };
                    return format!("{prefix}\"<masked>\"{comma}");
                }
            }
            line.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn run_cli(inp: &Value, tmp: &Path) -> Value {
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let cache = tmp.join("cache.json");
    let out = tmp.join("out").join("stats.json");
    let text: Option<String> = if inp.get("from_stats").is_some() {
        let mut s = load("fixture_stats.json");
        apply_patch(&mut s, &inp["patch"], &today);
        Some(pyjson::dumps(&s, 1) + "\n")
    } else if let Some(j) = inp.get("json") {
        Some(serde_json::to_string(j).unwrap() + "\n")
    } else {
        inp.get("text").and_then(Value::as_str).map(str::to_string)
    };
    if let Some(text) = &text {
        std::fs::write(&cache, text.as_bytes()).unwrap();
    }
    let o = Command::new(env!("CARGO_BIN_EXE_bsr"))
        .arg("--root")
        .arg(env!("CARGO_MANIFEST_DIR"))
        .args(["stats", "--mode", "cache-failed", "--out"])
        .arg(&out)
        .arg("--cache")
        .arg(&cache)
        .arg("--no-log")
        .env("GITHUB_RUN_ID", RUN_ID)
        .env_remove("GITHUB_TOKEN")
        .env_remove("GH_TOKEN")
        .output()
        .expect("bsr runs");
    let stdout = String::from_utf8(o.stdout)
        .unwrap()
        .replace(&out.display().to_string(), "<out>");
    let stderr = String::from_utf8(o.stderr)
        .unwrap()
        .replace(&cache.display().to_string(), "<cache>");
    let file = std::fs::read_to_string(&out).ok().map(|t| mask(&t));
    json!({"code": o.status.code(), "stdout": stdout, "stderr": stderr, "file": file})
}

fn run(kind: &str, inp: &Value, tmp: &Path) -> Value {
    match kind {
        "cache_fields" => {
            let cache = match inp.get("cache_fixture").and_then(Value::as_str) {
                Some(f) => load(f),
                None => inp["cache"].clone(),
            };
            cache_fields(&cache)
        }
        "charted" => {
            let identity = if inp["identity"].is_null() {
                default_identity()
            } else {
                inp["identity"].clone()
            };
            json!(charted_branches(&inp["branches"], &identity))
        }
        "assemble" => {
            let records: Vec<Value> = match inp.get("records_from_stats") {
                Some(r) => {
                    let (lo, hi) = (
                        r[0].as_u64().unwrap() as usize,
                        r[1].as_u64().unwrap() as usize,
                    );
                    load("fixture_stats.json")["repos"].as_array().unwrap()[lo..hi].to_vec()
                }
                None => inp["records"].as_array().unwrap().clone(),
            };
            let features: Map<String, Value> =
                inp["features"].as_object().cloned().unwrap_or_default();
            assemble(
                &records,
                date(&inp["taken"]),
                inp["updated_at"].as_str().unwrap(),
                inp["run_id"].as_str().unwrap(),
                inp["mode"].as_str().unwrap(),
                &inp["gh"],
                &inp["edition"],
                inp["notices"].as_array().unwrap(),
                inp["corrections"].clone(),
                inp["claims"].clone(),
                inp["trial"].clone(),
                inp["sources"].clone(),
                inp["unsurveyed"].clone(),
                inp["instruments"].clone(),
                &features,
                inp["failed_at"].clone(),
                inp["soundings"].clone(),
            )
        }
        "ensure_log" => {
            let path = tmp.join("log.json");
            let existing = match inp.get("existing_fixture").and_then(Value::as_str) {
                Some(f) => Some(read(f)),
                None => inp["existing"].as_str().map(str::to_string),
            };
            if let Some(text) = existing {
                std::fs::write(&path, text.as_bytes()).unwrap();
            }
            let (result, exit) = match ensure_log(&inp["stats"], &path) {
                Ok(log) => (log, Value::Null),
                Err(e) => (Value::Null, json!(e)),
            };
            let file = std::fs::read_to_string(&path).ok();
            json!({"result": result, "exit": exit, "file": file})
        }
        "trial" => {
            if inp["commits"].is_null() {
                trial_from_clone(None)
            } else {
                let git_dir = write_repo(&tmp.join("repo"), &inp["commits"]);
                trial_from_clone(Some(git_dir.as_path()))
            }
        }
        "cli" => run_cli(inp, tmp),
        other => panic!("unknown case kind {other}"),
    }
}

fn first_diff(got: &str, want: &str) -> String {
    let at = got
        .bytes()
        .zip(want.bytes())
        .position(|(a, b)| a != b)
        .unwrap_or(got.len().min(want.len()));
    let ctx = |s: &str| {
        let b = s.as_bytes();
        let lo = at.saturating_sub(80).min(b.len());
        let hi = (at + 120).min(b.len());
        String::from_utf8_lossy(&b[lo..hi]).into_owned()
    };
    format!(
        "first difference at byte {at} (got {} bytes, want {})\n  got:  {:?}\n  want: {:?}",
        got.len(),
        want.len(),
        ctx(got),
        ctx(want)
    )
}

fn check(kinds: &[&str], min_cases: usize) {
    let mut names: Vec<String> = std::fs::read_dir(dir())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".json") && !n.ends_with(".out.json") && !n.starts_with("fixture_"))
        .collect();
    names.sort();
    let base = scratch();
    let mut seen = 0;
    let mut failed = Vec::new();
    for name in &names {
        let case = load(name);
        let kind = case["kind"].as_str().unwrap();
        if !kinds.contains(&kind) {
            continue;
        }
        seen += 1;
        let tmp = base.join(name.trim_end_matches(".json"));
        std::fs::create_dir_all(&tmp).unwrap();
        let out = run(kind, &case["input"], &tmp);
        let got = pyjson::dumps(&out, 1) + "\n";
        let want = read(&name.replace(".json", ".out.json"));
        if got != want {
            failed.push(format!("{name}: {}", first_diff(&got, &want)));
        }
    }
    remove_tree(&base);
    assert!(seen >= min_cases, "only {seen} cases of {kinds:?}");
    assert!(
        failed.is_empty(),
        "{} of {seen} cases differ from Python:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

#[test]
fn cache_fields_and_charted_branches_match_python() {
    check(&["cache_fields", "charted"], 15);
}

#[test]
fn assemble_matches_python() {
    check(&["assemble"], 6);
}

#[test]
fn ensure_log_matches_python() {
    check(&["ensure_log"], 4);
}

#[test]
fn trial_from_clone_matches_python() {
    check(&["trial"], 6);
}

#[test]
fn cli_cache_failed_matches_python() {
    check(&["cli"], 6);
}
