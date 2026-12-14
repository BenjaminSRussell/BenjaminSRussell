//! `bsr publish`: put the sheets on the orphan `chart` branch as one force-pushed commit, ported from
//! `scripts/publish_chart.py`.
//!
//! What ships: every SVG named in assets/build-report.json, the report itself, and social/*.png if present.
//! How: git plumbing against the repository's own object store with a throw-away index and a staging
//! directory as the work tree: `add -A` → `write-tree` → `commit-tree` (no parent) → `update-ref` →
//! `push --force`. Output, errors and exit codes match the Python's.

use crate::build_assets::display_path;
use crate::check::universal_newlines;
use crate::pyv::{get, truthy};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const BRANCH: &str = "chart";
const BOT_NAME: &str = "github-actions[bot]";
const BOT_EMAIL: &str = "41898282+github-actions[bot]@users.noreply.github.com";

/// `PublishError`: printed as `ERROR: <msg>`, exit 1. A `crash` is an exception Python does not catch: its
/// last traceback line, printed as is (exit 1 too).
#[derive(Debug)]
pub struct PublishError(pub String, pub bool);

impl PublishError {
    pub fn crash(msg: String) -> PublishError {
        PublishError(msg, true)
    }

    /// What goes to stderr.
    pub fn render(&self) -> String {
        if self.1 {
            format!("Traceback (most recent call last):\n{}", self.0)
        } else {
            format!("ERROR: {}", self.0)
        }
    }
}

type R<T> = Result<T, PublishError>;

fn err<T>(msg: impl Into<String>) -> R<T> {
    Err(PublishError(msg.into(), false))
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// `os.path.isabs`
fn isabs(s: &str) -> bool {
    Path::new(s).is_absolute() || (cfg!(windows) && (s.starts_with('\\') || s.starts_with('/')))
}

/// `collect(root, report_path, social_dir)`: (source, path on the branch) for everything that ships.
pub fn collect(root: &Path, report_path: &Path, social_dir: &Path) -> R<Vec<(PathBuf, String)>> {
    let report = crate::pyload::load(report_path).map_err(|e| {
        PublishError(
            format!("no usable build report at {}: {e}", path_str(report_path)),
            false,
        )
    })?;
    if !report.is_object() {
        // Python: report.get(...) on a list/str/number is an uncaught AttributeError (exit 1, traceback).
        return Err(PublishError::crash(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            crate::pyv::type_name(&report)
        )));
    }
    let problems = get(&report, "problems");
    if truthy(problems) {
        let n = match problems {
            Value::Array(a) => a.len(),
            Value::Object(m) => m.len(),
            Value::String(s) => s.chars().count(),
            _ => 0,
        };
        return err(format!("build report lists {n} problem(s); not publishing"));
    }
    let mut files: Vec<(PathBuf, String)> = Vec::new();
    let mut sheets: Vec<(&String, &Value)> = match get(&report, "sheets") {
        Value::Object(m) => m.iter().collect(),
        _ => Vec::new(),
    };
    sheets.sort_by(|a, b| a.0.cmp(b.0));
    for (name, e) in sheets {
        let rel = get(e, "svg");
        if !truthy(rel) {
            return err(format!("report entry {name} has no svg path"));
        }
        let rel = crate::pyv::to_str(rel);
        let src = if isabs(&rel) {
            PathBuf::from(&rel)
        } else {
            root.join(&rel)
        };
        if !src.is_file() {
            return err(format!("report names {rel}, which is not on disk"));
        }
        let dst = if isabs(&rel) {
            let base = src
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            format!("assets{0}v9{0}{base}", std::path::MAIN_SEPARATOR)
        } else {
            display_path(&src, root)
        };
        files.push((src, dst.replace(std::path::MAIN_SEPARATOR, "/")));
    }
    if files.is_empty() {
        return err("the build report names no sheets");
    }
    files.push((report_path.to_path_buf(), "build-report.json".into()));
    if social_dir.is_dir() {
        let mut names: Vec<String> = std::fs::read_dir(social_dir)
            .map_err(|e| PublishError(e.to_string(), false))?
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for f in names {
            if f.to_lowercase().ends_with(".png") {
                files.push((social_dir.join(&f), format!("social/{f}")));
            }
        }
    }
    Ok(files)
}

/// `message(report_path)`: "chart: soundings <built date>".
pub fn message(report_path: &Path) -> String {
    let built = std::fs::read_to_string(report_path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&universal_newlines(&t)).ok())
        .map(|v| match get(&v, "built") {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            other => crate::pyv::to_str(other),
        })
        .unwrap_or_default();
    let ten: String = built.chars().take(10).collect();
    format!("chart: soundings {ten}").trim().to_string()
}

/// `git(*args, cwd, env, capture)`: stdout stripped; a non-zero exit is a PublishError with stderr.
fn git(args: &[&str], cwd: &Path, env: &[(&str, String)], capture: bool) -> R<String> {
    let mut c = Command::new("git");
    c.args(args).current_dir(cwd);
    for (k, v) in env {
        c.env(k, v);
    }
    let fail = |code: Option<i32>, stderr: &str| {
        PublishError(
            format!(
                "git {} failed ({}): {}",
                args.join(" "),
                code.unwrap_or(-1),
                stderr.trim()
            ),
            false,
        )
    };
    if capture {
        let o = c
            .output()
            .map_err(|e| PublishError(format!("FileNotFoundError: {e}"), false))?;
        let stderr = universal_newlines(&String::from_utf8_lossy(&o.stderr));
        if !o.status.success() {
            return Err(fail(o.status.code(), &stderr));
        }
        Ok(universal_newlines(&String::from_utf8_lossy(&o.stdout))
            .trim()
            .to_string())
    } else {
        let st = c
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()
            .map_err(|e| PublishError(format!("FileNotFoundError: {e}"), false))?;
        if !st.success() {
            return Err(fail(st.code(), ""));
        }
        Ok(String::new())
    }
}

pub struct Opts {
    pub branch: String,
    pub remote: String,
    pub dry_run: bool,
    pub report: PathBuf,
    pub social: PathBuf,
    pub message: Option<String>,
}

/// `publish(...)`: prints its progress to stdout; returns the exit code (0) or a PublishError.
pub fn publish(root: &Path, o: &Opts) -> R<i32> {
    let files = collect(root, &o.report, &o.social)?;
    let total: u64 = files
        .iter()
        .map(|(s, _)| std::fs::metadata(s).map(|m| m.len()).unwrap_or(0))
        .sum();
    println!(
        "publishing {} files, {} KB, to {}/{}{}",
        files.len(),
        total / 1024,
        o.remote,
        o.branch,
        if o.dry_run { " (dry run)" } else { "" }
    );
    let tmp = std::env::temp_dir().join(format!(
        "chart-publish-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let res = (|| -> R<i32> {
        let staging = tmp.join("tree");
        std::fs::create_dir_all(&staging).map_err(|e| PublishError(e.to_string(), false))?;
        for (src, dst) in &files {
            let out = staging.join(dst);
            std::fs::create_dir_all(out.parent().unwrap())
                .map_err(|e| PublishError(e.to_string(), false))?;
            std::fs::copy(src, &out).map_err(|e| PublishError(e.to_string(), false))?;
        }
        let env = [
            ("GIT_INDEX_FILE", path_str(&tmp.join("index"))),
            ("GIT_AUTHOR_NAME", BOT_NAME.to_string()),
            ("GIT_AUTHOR_EMAIL", BOT_EMAIL.to_string()),
            ("GIT_COMMITTER_NAME", BOT_NAME.to_string()),
            ("GIT_COMMITTER_EMAIL", BOT_EMAIL.to_string()),
        ];
        let wt = format!("--work-tree={}", path_str(&staging));
        git(&[&wt, "add", "-A", "."], root, &env, true)?;
        let tree = git(&["write-tree"], root, &env, true)?;
        let msg = o.message.clone().unwrap_or_else(|| message(&o.report));
        let commit = git(&["commit-tree", &tree, "-m", &msg], root, &env, true)?;
        let listing = git(&["ls-tree", "-r", "--long", &tree], root, &[], true)?;
        for line in listing.lines() {
            let (meta, path) = line.split_once('\t').ok_or_else(|| {
                PublishError("ValueError: not enough values to unpack".into(), false)
            })?;
            let size: u64 = meta
                .split_whitespace()
                .last()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| {
                    PublishError(format!("ValueError: invalid size in {meta:?}"), false)
                })?;
            println!("  {:5} KB  {path}", size / 1024);
        }
        let short = |s: &str| s.chars().take(12).collect::<String>();
        println!("tree {} commit {} (orphan)", short(&tree), short(&commit));
        if o.dry_run {
            println!("dry run: no ref updated, nothing pushed");
            return Ok(0);
        }
        let refname = format!("refs/heads/{}", o.branch);
        git(&["update-ref", &refname, &commit], root, &[], true)?;
        let spec = format!("{refname}:{refname}");
        git(&["push", "--force", &o.remote, &spec], root, &[], false)?;
        println!("pushed {}/{} = {}", o.remote, o.branch, short(&commit));
        Ok(0)
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    res
}
