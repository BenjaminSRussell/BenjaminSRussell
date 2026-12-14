//! `bsr::stats::tree` against `scripts/data/tree.py` (`tests/golden/gen_stats_tree.py`): the same fixture
//! repositories are rebuilt with git from `tests/golden/stats/tree/inputs.json`, and every result (lines_config,
//! deps_from, tree_facts, scan_head, lines_by_language, main_language) must print exactly as Python's json.dumps
//! printed `expected.json`.

use bsr::pyjson;
use bsr::stats::main_language;
use bsr::stats::tree::{self, LinesCfg};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

const GIT_ENV: [(&str, &str); 6] = [
    ("GIT_AUTHOR_NAME", "Test"),
    ("GIT_AUTHOR_EMAIL", "test@example.invalid"),
    ("GIT_AUTHOR_DATE", "2026-01-02T03:04:05+00:00"),
    ("GIT_COMMITTER_NAME", "Test"),
    ("GIT_COMMITTER_EMAIL", "test@example.invalid"),
    ("GIT_COMMITTER_DATE", "2026-01-02T03:04:05+00:00"),
];
const GITLINK: &str = "1234567890abcdef1234567890abcdef12345678";

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join("stats")
        .join("tree")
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
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The generator's `write_repo`: returns the repository's `.git`.
fn write_repo(base: &Path, spec: &Value) -> PathBuf {
    let d = base.join(spec["dir"].as_str().unwrap());
    std::fs::create_dir_all(&d).unwrap();
    git(&d, &["init", "-q"]);
    for f in spec["files"].as_array().unwrap() {
        let path = f[0].as_str().unwrap();
        let content = match &f[1] {
            Value::String(s) => s.clone(),
            g => {
                let times = g["times"].as_u64().unwrap() as usize;
                g["repeat"].as_str().unwrap().repeat(times) + g["tail"].as_str().unwrap_or("")
            }
        };
        let full = path.split('/').fold(d.clone(), |p, seg| p.join(seg));
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(&full, content.as_bytes()).unwrap();
    }
    git(&d, &["add", "-A"]);
    for link in spec
        .get("gitlinks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let info = format!("160000,{GITLINK},{}", link.as_str().unwrap());
        git(&d, &["update-index", "--add", "--cacheinfo", &info]);
    }
    git(&d, &["commit", "-q", "--no-verify", "-m", "fixture"]);
    d.join(".git")
}

fn opt(s: Option<String>) -> Value {
    s.map_or(Value::Null, Value::String)
}

#[test]
fn tree_matches_python() {
    let golden = golden_dir();
    let inputs: Value =
        serde_json::from_str(&std::fs::read_to_string(golden.join("inputs.json")).unwrap())
            .unwrap();
    let want = std::fs::read_to_string(golden.join("expected.json"))
        .unwrap()
        .replace("\r\n", "\n");

    let configs = inputs["configs"].as_object().unwrap();
    let lines_config: Map<String, Value> = configs
        .iter()
        .map(|(k, cfg)| (k.clone(), tree::lines_config(cfg).to_value()))
        .collect();
    let deps_from: Vec<Value> = inputs["deps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            json!(tree::deps_from(
                c[0].as_str().unwrap(),
                c[1].as_str().unwrap()
            ))
        })
        .collect();

    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("stats-tree-golden");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let mut dirs = Map::new();
    for spec in inputs["repos"].as_array().unwrap() {
        let git_dir = write_repo(&base, spec);
        dirs.insert(
            spec["dir"].as_str().unwrap().into(),
            json!(git_dir.to_str().unwrap()),
        );
    }
    let mut runs = Map::new();
    for run in inputs["runs"].as_array().unwrap() {
        let (d, repo, cfg_name) = (
            run[0].as_str().unwrap(),
            run[1].as_str().unwrap(),
            run[2].as_str().unwrap(),
        );
        let cfg: Option<LinesCfg> = match &configs[cfg_name] {
            Value::Null => None,
            c => Some(tree::lines_config(c)),
        };
        let git_dir = Path::new(dirs[d].as_str().unwrap());
        let lines = tree::lines_by_language(git_dir, repo, cfg.as_ref());
        runs.insert(
            format!("{d}|{repo}|{cfg_name}"),
            json!({
                "tree_facts": tree::tree_facts(git_dir, repo, cfg.as_ref()),
                "scan_head": tree::scan_head(git_dir, repo, cfg.as_ref()),
                "lines_by_language": lines,
                "main_language": opt(main_language(&lines)),
            }),
        );
    }
    let missing = base.join("no-such-repo");
    let got = json!({
        "lines_config": lines_config,
        "deps_from": deps_from,
        "runs": runs,
        "missing": {
            "tree_facts": tree::tree_facts(&missing, "x", None),
            "scan_head": tree::scan_head(&missing, "x", None),
        },
    });
    let got = pyjson::dumps_ascii(&got, 2) + "\n";
    let _ = std::fs::remove_dir_all(&base);
    if got != want {
        for (i, (g, w)) in got.lines().zip(want.lines()).enumerate() {
            assert_eq!(g, w, "first difference at line {}", i + 1);
        }
        assert_eq!(
            got.lines().count(),
            want.lines().count(),
            "line counts differ"
        );
        panic!("outputs differ");
    }
}

#[test]
fn deps_from_unknown_manifest_is_empty() {
    assert!(tree::deps_from("requirements.txt", "flask\n").is_empty());
    assert_eq!(
        tree::deps_from("go.mod", "require a/b/v2 v2.0.0\n"),
        vec!["b".to_string()]
    );
}
