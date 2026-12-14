//! `bsr::stats::survey` against `scripts/data/survey.py` (`tests/golden/gen_stats_survey.py`).
//!
//! The fixture repo is rebuilt from `tests/golden/stats/survey/recipe.json` (the same git steps the
//! generator ran, pinned authors, dates and offsets), served from a local `file://` path, and surveyed
//! the way the generator surveyed it. Every output is compared byte for byte with Python's JSON. The
//! tree scan is injected: `fake_tree_facts` / `fake_scan_head` mirror the generator's monkeypatches.

use bsr::date::Date;
use bsr::pyjson::dumps;
use bsr::stats::Commit;
use bsr::stats::survey::{self as sv, Opts, Surveyed, Tree};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const OWNER: &str = "testowner";

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/stats/survey")
}

fn golden(name: &str) -> String {
    std::fs::read_to_string(golden_dir().join(name))
        .unwrap()
        .replace("\r\n", "\n")
}

fn render(v: &Value) -> String {
    dumps(v, 2) + "\n"
}

fn ident() -> Value {
    json!({
        "login": OWNER,
        "names": ["Test Owner"],
        "emails": ["owner@example.invalid"],
        "bots": ["github-actions[bot]", "test-agent[bot]", "Claude"],
    })
}

fn lines_cfg() -> Value {
    json!({"exclude_dirs": ["vendor"], "exclude": {"fixture": ["docs"]}})
}

fn taken_a() -> Date {
    Date::new(2026, 12, 13).unwrap()
}

fn taken_b() -> Date {
    Date::new(2026, 4, 1).unwrap()
}

fn commit_json(c: &Commit) -> Value {
    json!({
        "sha": c.sha, "when": c.when, "name": c.name, "email": c.email, "subject": c.subject,
        "parents": c.parents, "co_authors": c.co_authors,
    })
}

fn commits_json(cs: &[Commit]) -> Value {
    Value::Array(cs.iter().map(commit_json).collect())
}

fn fake_tree_facts(dest: &Path, repo: &str, cfg: &Value) -> Value {
    json!({
        "tests": sv::ls_tree(dest, "").unwrap().len(),
        "workflows": sv::ls_tree(dest, "src").unwrap().len(),
        "manifest": {"repo": repo, "cfg": cfg, "readme": sv::file_at_head(dest, "README.md").unwrap()},
    })
}

fn fake_scan_head(head: &Path, _repo: &str, _cfg: &Value) -> Value {
    json!({
        "lines": {"Text": sv::history(head, "HEAD").unwrap().len()},
        "test_functions": null,
        "head_lib": sv::file_at(head, "HEAD", "src/lib.py"),
    })
}

const TREE: Tree = Tree {
    facts: fake_tree_facts,
    scan_head: fake_scan_head,
};

/// The generator's `clean`: `_git_dir` dropped (checked), `_commits` appended as dicts.
fn clean(r: Option<Surveyed>) -> Value {
    let Some(Surveyed { mut rec, commits }) = r else {
        return Value::Null;
    };
    let obj = rec.as_object_mut().unwrap();
    let git_dir = obj.shift_remove("_git_dir").unwrap();
    assert!(
        git_dir.as_str().unwrap().ends_with("fixture.git"),
        "{git_dir}"
    );
    if let Some(cs) = commits {
        obj.insert("_commits".into(), commits_json(&cs));
    }
    rec
}

fn scratch() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let p = std::env::temp_dir().join(format!("bsr-survey-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    p
}

/// `Path.as_uri()`.
fn file_uri(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    if s.starts_with('/') {
        format!("file://{s}")
    } else {
        format!("file:///{s}")
    }
}

fn git_ok(cmd: &mut Command) {
    let st = cmd.status().unwrap();
    assert!(st.success(), "{cmd:?}");
}

/// Replay recipe.json into a fresh work repo at `work`.
fn build(work: &Path, empty_cfg: &Path) {
    let steps: Value = serde_json::from_str(&golden("recipe.json")).unwrap();
    std::fs::create_dir_all(work).unwrap();
    let base = |c: &mut Command| {
        c.env("GIT_CONFIG_GLOBAL", empty_cfg)
            .env("GIT_CONFIG_NOSYSTEM", "1");
    };
    let mut init = Command::new("git");
    init.args(["init", "-q", "-b", "main"]).arg(work);
    base(&mut init);
    git_ok(&mut init);
    for step in steps.as_array().unwrap() {
        if let Some(path) = step.get("write").and_then(Value::as_str) {
            let p = work.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, step["text"].as_str().unwrap().as_bytes()).unwrap();
            continue;
        }
        let mut c = Command::new("git");
        c.arg("-C").arg(work);
        for a in step["git"].as_array().unwrap() {
            c.arg(a.as_str().unwrap());
        }
        base(&mut c);
        if let Some(env) = step.get("env").and_then(Value::as_object) {
            for (k, v) in env {
                c.env(k, v.as_str().unwrap());
            }
        }
        git_ok(&mut c);
    }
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

fn check(fails: &mut Vec<String>, name: &str, got: &Value) {
    let want = golden(name);
    let got = render(got);
    if got != want {
        let at = got
            .lines()
            .zip(want.lines())
            .position(|(a, b)| a != b)
            .unwrap_or(0);
        fails.push(format!(
            "{name}: first difference at line {}: got {:?}, want {:?}",
            at + 1,
            got.lines().nth(at),
            want.lines().nth(at)
        ));
    }
}

#[test]
fn parse_log_matches_python() {
    let g: Value = serde_json::from_str(&golden("parse_log.json")).unwrap();
    let got = commits_json(&sv::parse_log(g["input"].as_str().unwrap()));
    assert_eq!(render(&got), render(&g["commits"]));
}

#[test]
fn labels_match_python() {
    let months: Vec<String> = ["2026-01-31", "2025-09-01", "2026-12-13"]
        .iter()
        .map(|d| sv::month_label(d))
        .collect();
    let mut spans = Vec::new();
    for (f, l) in [
        ("2026-01-02", "2026-01-30"),
        ("2025-09-01", "2026-10-01"),
        ("2025-09-01", "2026-09-14"),
        ("2025-09-01", "2026-09-13"),
        ("2025-09-01", "2026-03-01"),
    ] {
        spans.push(json!([
            f,
            l,
            "2026-12-13",
            sv::span_label(f, l, taken_a(), 90)
        ]));
    }
    assert_eq!(
        render(&json!({"months": months, "spans": spans})),
        golden("labels.json")
    );
}

#[test]
fn survey_matches_python() {
    let root = scratch();
    let empty = root.join("empty.gitconfig");
    std::fs::write(&empty, "").unwrap();
    let remotes = root.join("remotes");
    build(&remotes.join(OWNER).join("fixture.git"), &empty);
    let base = file_uri(&remotes);
    let id = ident();
    let cfg = lines_cfg();
    let mut fails = Vec::new();

    let dest = sv::clone_from(
        &base,
        "fixture",
        &root.join("wd0"),
        OWNER,
        std::time::Duration::from_secs(180),
    )
    .expect("clone");
    let commits = sv::history(&dest, "HEAD").unwrap();
    check(&mut fails, "history.json", &commits_json(&commits));
    check(
        &mut fails,
        "commit_days.json",
        &Value::Array(sv::commit_days(&commits)),
    );
    check(
        &mut fails,
        "stale_branches.json",
        &json!({
            "a": sv::stale_branches(&dest, taken_a(), 90).unwrap(),
            "b": sv::stale_branches(&dest, taken_b(), 90).unwrap(),
            "a_30": sv::stale_branches(&dest, taken_a(), 30).unwrap(),
        }),
    );
    let root_sha = &commits.last().unwrap().sha;
    check(
        &mut fails,
        "files.json",
        &json!({
            "ls_tree": sv::ls_tree(&dest, "").unwrap(),
            "ls_tree_src": sv::ls_tree(&dest, "src").unwrap(),
            "readme": sv::file_at_head(&dest, "README.md").unwrap(),
            "absent": sv::file_at_head(&dest, "nope.txt").unwrap(),
            "readme_root": sv::file_at(&dest, root_sha, "README.md"),
            "bad_rev": sv::file_at(&dest, "no-such-rev", "README.md"),
        }),
    );
    let stale_a = sv::stale_branches(&dest, taken_a(), 90).unwrap();
    check(
        &mut fails,
        "summarize.json",
        &json!({
            "custom_a": sv::summarize("fixture", &commits, &id, taken_a(), Some(stale_a)),
            "custom_b": sv::summarize("fixture", &commits, &id, taken_b(), None),
            "default_a": sv::summarize("fixture", &commits, &json!({}), taken_a(), None),
            "empty": sv::summarize("none", &[], &id, taken_a(), None),
            "coauthored_none": sv::coauthored(&[], &id),
        }),
    );

    let opts = |taken: Date, tree: Option<Tree>| Opts {
        taken: Some(taken),
        owner: OWNER,
        base: &base,
        ..Opts::new(&id, &cfg, tree)
    };
    let a_tree = opts(taken_a(), Some(TREE));
    let b_plain = opts(taken_b(), None);
    let b_tree = opts(taken_b(), Some(TREE));
    check(
        &mut fails,
        "survey.json",
        &json!({
            "tree_keep": clean(sv::survey("fixture", &root.join("wd1"), &a_tree, true)),
            "no_tree": clean(sv::survey("fixture", &root.join("wd2"), &b_plain, false)),
            "missing": clean(sv::survey("missing", &root.join("wd3"), &a_tree, false)),
        }),
    );
    let repos = ["missing".to_string(), "fixture".to_string()];
    let all = sv::survey_all(
        &repos,
        &root.join("wd4"),
        &b_tree,
        &["fixture".to_string()],
        2,
    );
    let all: Vec<Value> = all.into_iter().map(|(k, v)| json!([k, clean(v)])).collect();
    check(&mut fails, "survey_all.json", &Value::Array(all));

    remove_tree(&root);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn survey_all_keeps_dict_order_for_repeats() {
    // No clone can succeed from a missing base: every repo maps to None, in first-seen order, deduplicated.
    let id = ident();
    let cfg = lines_cfg();
    let root = scratch();
    let base = file_uri(&root.join("none"));
    let opts = Opts {
        taken: Some(taken_a()),
        owner: OWNER,
        base: &base,
        ..Opts::new(&id, &cfg, None)
    };
    let repos: Vec<String> = ["b", "a", "b", "c"].iter().map(|s| s.to_string()).collect();
    let got = sv::survey_all(&repos, &root, &opts, &[], 3);
    let names: Vec<&str> = got.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(names, ["b", "a", "c"]);
    assert!(got.iter().all(|(_, v)| v.is_none()));
    remove_tree(&root);
}
