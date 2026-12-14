//! Port of `scripts/data/tree.py`: what a repository holds at HEAD, read from its clones.
//!
//! * `tree_facts(git_dir, repo, lines_cfg)` -> `{tests, workflows, manifest}`: paths from `git ls-tree`, a few blobs.
//! * `scan_head(head_dir, repo, lines_cfg)` -> `{lines, test_functions}`: HEAD's blobs through `git cat-file --batch`.
//! * `lines_by_language(head_dir, repo, lines_cfg)` -> `{language: lines}` or null.
//! * `lines_config(cfg)` -> the `[lines]` section of chart.toml with its defaults.
//!
//! `main_language` and `NOT_PROGRAMS` live in `stats/mod.rs`. The definitions (tests, workflows, manifest, lines,
//! test functions) are the Python module's docstring; docs/data/AUDIT.md is the record.
//!
//! Python details kept: `git` runs with `text=True`, so its output is decoded and its line ends translated
//! (`\r\n` and `\r` become `\n`); `str.splitlines`, `str.strip` and `\s` use Python's whitespace (which adds
//! `\x1c`-`\x1f` to Unicode's); a manifest whose fields have the wrong type yields no names, as the Python's
//! `except Exception` does; a language whose only files are empty still appears, with 0 (a `Counter` `+=`).

use regex::Regex;
use regex::bytes::Regex as BytesRegex;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::LazyLock;

/// `tree.EXCLUDE_DIRS`.
pub const EXCLUDE_DIRS: [&str; 11] = [
    "node_modules",
    "vendor",
    "target",
    "build",
    "dist",
    ".venv",
    "venv",
    "__pycache__",
    "site-packages",
    "third_party",
    ".git",
];

/// `tree.LANGUAGES`: extension (lowercase, with the dot) to language.
pub const LANGUAGES: [(&str, &str); 33] = [
    (".py", "Python"),
    (".rs", "Rust"),
    (".swift", "Swift"),
    (".c", "C"),
    (".h", "C"),
    (".cc", "C++"),
    (".cpp", "C++"),
    (".hpp", "C++"),
    (".ts", "TypeScript"),
    (".tsx", "TypeScript"),
    (".js", "JavaScript"),
    (".jsx", "JavaScript"),
    (".mjs", "JavaScript"),
    (".go", "Go"),
    (".sh", "Shell"),
    (".bash", "Shell"),
    (".html", "HTML"),
    (".css", "CSS"),
    (".scss", "CSS"),
    (".sql", "SQL"),
    (".java", "Java"),
    (".kt", "Kotlin"),
    (".rb", "Ruby"),
    (".lua", "Lua"),
    (".m", "Objective-C"),
    (".metal", "Metal"),
    (".glsl", "GLSL"),
    (".vert", "GLSL"),
    (".frag", "GLSL"),
    (".zig", "Zig"),
    (".cs", "C#"),
    (".php", "PHP"),
    (".r", "R"),
];

/// `tree.MANIFESTS`.
pub const MANIFESTS: [&str; 5] = [
    "Cargo.toml",
    "pyproject.toml",
    "package.json",
    "go.mod",
    "Package.swift",
];
/// `tree.MANIFEST_CAP`.
pub const MANIFEST_CAP: usize = 40;
/// `tree.MAX_FILE_BYTES`: a source file over 512 KB is data or generated output, not typed; skipped.
pub const MAX_FILE_BYTES: u64 = 512 * 1024;

/// Python's `\s` for str patterns (`str.isspace`): Unicode White_Space plus `\x1c`-`\x1f`.
const PY_S: &str = r"[\s\x1c-\x1f]";
/// Python's `\S` for str patterns.
const PY_NS: &str = r"[^\s\x1c-\x1f]";

static TEST_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(^|/)test_[^/]*\.py$",
        r"(^|/)[^/]*_test\.py$",
        r"(^|/)[^/]*_test\.go$",
        r"(^|/)[^/]*\.test\.(ts|tsx|js)$",
        r"(^|/)[^/]*\.spec\.ts$",
        r"(^|/)[^/]*Tests\.swift$",
        r"(^|/)tests/.*\.rs$",
    ]
    .iter()
    .map(|p| Regex::new(p).unwrap())
    .collect()
});
static WORKFLOW: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\.github/workflows/[^/]+\.ya?ml$").unwrap());
static RUST_TEST: LazyLock<BytesRegex> = LazyLock::new(|| {
    BytesRegex::new(r"(?m-u)^[ \t]*#\[[ \t]*(?:(?:tokio::)?test|rstest)[ \t]*[\](]").unwrap()
});
static PY_TEST: LazyLock<BytesRegex> = LazyLock::new(|| {
    BytesRegex::new(r"(?m-u)^[ \t]*(?:async[ \t]+)?def[ \t]+test_\w*[ \t]*\(").unwrap()
});
static PY_COLLECTED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(^|/)(test_[^/]*|[^/]*_test)\.py$").unwrap());
static PEP508: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"^{PY_S}*([A-Za-z0-9][A-Za-z0-9._-]*)")).unwrap());
static GO_REQUIRE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"^(?:require{PY_S}+)?({PY_NS}+){PY_S}+v{PY_NS}+")).unwrap()
});
static GO_MAJOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^v\d+$").unwrap());
static SWIFT_PACKAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r#"\.package\((?:[^)]*?url:{PY_S}*"([^"]+)"|[^)]*?name:{PY_S}*"([^"]+)")"#
    ))
    .unwrap()
});

/// `tree.lines_config(cfg)`: chart.toml's `[lines]`. `exclude` keeps only the repositories whose value is a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinesCfg {
    pub exclude_dirs: Vec<String>,
    /// `[lines.exclude]`: repository -> path prefixes, in file order.
    pub exclude: Vec<(String, Vec<String>)>,
}

impl Default for LinesCfg {
    /// `lines_config(None)`.
    fn default() -> Self {
        LinesCfg {
            exclude_dirs: EXCLUDE_DIRS.iter().map(|s| s.to_string()).collect(),
            exclude: vec![],
        }
    }
}

impl LinesCfg {
    /// The dict `lines_config` returns: `{exclude_dirs, exclude}`.
    pub fn to_value(&self) -> Value {
        let exclude: Map<String, Value> = self
            .exclude
            .iter()
            .map(|(k, v)| (k.clone(), json!(v)))
            .collect();
        json!({"exclude_dirs": self.exclude_dirs, "exclude": exclude})
    }

    fn prefixes(&self, repo: &str) -> &[String] {
        self.exclude
            .iter()
            .find(|(k, _)| k == repo)
            .map(|(_, v)| v.as_slice())
            .unwrap_or(&[])
    }
}

/// Python's `list(x)` of a string list (or a string, char by char); non-strings are dropped.
fn str_list(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        Value::String(s) => s.chars().map(String::from).collect(),
        Value::Object(o) => o.keys().cloned().collect(),
        _ => vec![],
    }
}

/// `tree.lines_config(cfg)`; a null or empty `cfg` gives the defaults.
pub fn lines_config(cfg: &Value) -> LinesCfg {
    let sec = cfg.get("lines").filter(|v| super::truthy(Some(v)));
    let dirs = sec
        .and_then(|s| s.get("exclude_dirs"))
        .filter(|v| super::truthy(Some(v)));
    let exclude_dirs = match dirs {
        Some(d) => str_list(d),
        None => LinesCfg::default().exclude_dirs,
    };
    let exclude = sec
        .and_then(|s| s.get("exclude"))
        .and_then(Value::as_object)
        .map(|o| {
            o.iter()
                .filter(|(_, v)| v.is_array())
                .map(|(k, v)| (k.clone(), str_list(v)))
                .collect()
        })
        .unwrap_or_default();
    LinesCfg {
        exclude_dirs,
        exclude,
    }
}

/// `tree.excluded(path, repo, lines_cfg)`: under an excluded directory, or under one of the repository's prefixes.
pub fn excluded(path: &str, repo: &str, lines_cfg: &LinesCfg) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    if parts[..parts.len() - 1]
        .iter()
        .any(|p| lines_cfg.exclude_dirs.iter().any(|d| d == p))
    {
        return true;
    }
    lines_cfg.prefixes(repo).iter().any(|prefix| {
        let prefix = prefix.trim_matches('/');
        path == prefix || path.starts_with(&format!("{prefix}/"))
    })
}

// ---------------------------------------------------------------- Python string helpers

fn is_py_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// `str.strip()`.
fn py_strip(s: &str) -> &str {
    s.trim_matches(is_py_space)
}

/// `str.splitlines()`.
fn py_splitlines(s: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut start = 0;
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let brk = matches!(
            c,
            '\n' | '\r'
                | '\x0b'
                | '\x0c'
                | '\x1c'
                | '\x1d'
                | '\x1e'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        );
        if brk {
            out.push(&s[start..i]);
            let mut end = i + c.len_utf8();
            if c == '\r' && it.peek().map(|&(_, n)| n) == Some('\n') {
                it.next();
                end += 1;
            }
            start = end;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// `os.path.basename` (POSIX).
fn basename(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// `os.path.splitext(p)[1]` (POSIX): from the last dot of the base name, unless only dots precede it.
fn splitext_ext(p: &str) -> &str {
    let base = basename(p);
    match base.rfind('.') {
        Some(dot) if base[..dot].chars().any(|c| c != '.') => &base[dot..],
        _ => "",
    }
}

fn language(path: &str) -> Option<&'static str> {
    let ext = splitext_ext(path).to_lowercase();
    LANGUAGES.iter().find(|(e, _)| *e == ext).map(|(_, l)| *l)
}

// ---------------------------------------------------------------- git

fn git_cmd(git_dir: &Path) -> Command {
    let mut flag = OsString::from("--git-dir=");
    flag.push(git_dir.as_os_str());
    let mut cmd = Command::new("git");
    cmd.arg(flag);
    cmd
}

/// `tree._git`: stdout as text with universal newlines; `None` where the Python raises RuntimeError.
fn git(git_dir: &Path, args: &[&str]) -> Option<String> {
    let out = git_cmd(git_dir)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&out.stdout)
            .replace("\r\n", "\n")
            .replace('\r', "\n"),
    )
}

/// `tree.paths_at_head`: every path at HEAD (with the trailing empty string `split("\n")` leaves).
pub fn paths_at_head(git_dir: &Path) -> Vec<String> {
    match git(git_dir, &["ls-tree", "-r", "--name-only", "HEAD"]) {
        Some(s) => s.split('\n').map(str::to_string).collect(),
        None => vec![],
    }
}

/// `tree.blob_at_head`.
pub fn blob_at_head(git_dir: &Path, path: &str) -> Option<String> {
    git(git_dir, &["show", &format!("HEAD:{path}")])
}

// ---------------------------------------------------------------- tests, workflows, manifests

/// `tree.count_tests`.
pub fn count_tests(paths: &[String], repo: &str, lines_cfg: &LinesCfg) -> usize {
    paths
        .iter()
        .filter(|p| {
            !p.is_empty()
                && !excluded(p, repo, lines_cfg)
                && TEST_PATTERNS.iter().any(|rx| rx.is_match(p))
        })
        .count()
}

/// `tree.count_workflows`.
pub fn count_workflows(paths: &[String]) -> usize {
    paths.iter().filter(|p| WORKFLOW.is_match(p)).count()
}

/// `tree._pep508_name`.
fn pep508_name(spec: &str) -> Option<String> {
    PEP508.captures(spec).map(|c| c[1].to_lowercase())
}

/// Python truthiness of a TOML value.
fn toml_truthy(v: &toml::Value) -> bool {
    match v {
        toml::Value::String(s) => !s.is_empty(),
        toml::Value::Integer(i) => *i != 0,
        toml::Value::Float(f) => *f != 0.0,
        toml::Value::Boolean(b) => *b,
        toml::Value::Datetime(_) => true,
        toml::Value::Array(a) => !a.is_empty(),
        toml::Value::Table(t) => !t.is_empty(),
    }
}

/// `(d.get(key) or {})` used as a dict: `Some(None)` for a missing or falsy value, `None` for a truthy
/// non-table (the Python's AttributeError on `.get`/`.keys`/`.values`).
fn toml_table<'a>(d: &'a toml::Table, key: &str) -> Option<Option<&'a toml::Table>> {
    match d.get(key) {
        Some(v) if toml_truthy(v) => v.as_table().map(Some),
        _ => Some(None),
    }
}

/// `for x in v` over a TOML value: a table's keys, an array's items, a string's characters; `None` when the
/// value is not iterable (TypeError).
fn toml_iter(v: &toml::Value) -> Option<Vec<toml::Value>> {
    match v {
        toml::Value::Table(t) => Some(t.keys().map(|k| toml::Value::String(k.clone())).collect()),
        toml::Value::Array(a) => Some(a.clone()),
        toml::Value::String(s) => Some(
            s.chars()
                .map(|c| toml::Value::String(c.to_string()))
                .collect(),
        ),
        _ => None,
    }
}

fn cargo_deps(text: &str) -> Option<Vec<String>> {
    let d: toml::Table = text.parse().ok()?;
    let mut out: Vec<String> = vec![];
    if let Some(t) = toml_table(&d, "dependencies")? {
        out.extend(t.keys().cloned());
    }
    if let Some(targets) = toml_table(&d, "target")? {
        for t in targets.values() {
            let t = t.as_table()?;
            if let Some(deps) = toml_table(t, "dependencies")? {
                out.extend(deps.keys().cloned());
            }
        }
    }
    Some(out)
}

fn pyproject_deps(text: &str) -> Option<Vec<String>> {
    let d: toml::Table = text.parse().ok()?;
    let mut out: Vec<String> = vec![];
    if let Some(proj) = toml_table(&d, "project")? {
        if let Some(deps) = proj.get("dependencies").filter(|v| toml_truthy(v)) {
            for s in toml_iter(deps)? {
                if let Some(n) = pep508_name(s.as_str()?) {
                    out.push(n);
                }
            }
        }
    }
    let poetry = match toml_table(&d, "tool")? {
        Some(tool) => match toml_table(tool, "poetry")? {
            Some(p) => p.get("dependencies").filter(|v| toml_truthy(v)),
            None => None,
        },
        None => None,
    };
    if let Some(deps) = poetry {
        for k in toml_iter(deps)? {
            let k = k.as_str()?.to_lowercase();
            if k != "python" {
                out.push(k);
            }
        }
    }
    Some(out)
}

fn package_json_deps(text: &str) -> Option<Vec<String>> {
    let d: Value = serde_json::from_str(text).ok()?;
    let d = d.as_object()?;
    match d.get("dependencies") {
        Some(v) if super::truthy(Some(v)) => Some(v.as_object()?.keys().cloned().collect()),
        _ => Some(vec![]),
    }
}

fn go_mod_deps(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut block = false;
    for line in py_splitlines(text) {
        let s = py_strip(line);
        if s.starts_with("require (") {
            block = true;
            continue;
        }
        if block && s == ")" {
            block = false;
            continue;
        }
        if !(block || s.starts_with("require ")) || s.contains("// indirect") {
            continue;
        }
        if let Some(c) = GO_REQUIRE.captures(s) {
            let mut segs: Vec<&str> = c[1].trim_end_matches('/').split('/').collect();
            if segs.len() > 1 && GO_MAJOR.is_match(segs[segs.len() - 1]) {
                segs.pop();
            }
            out.push(segs[segs.len() - 1].to_string());
        }
    }
    out
}

fn package_swift_deps(text: &str) -> Vec<String> {
    SWIFT_PACKAGE
        .captures_iter(text)
        .map(|c| {
            let v = c.get(1).or_else(|| c.get(2)).map_or("", |m| m.as_str());
            let v = v.trim_end_matches('/');
            let v = v.strip_suffix(".git").unwrap_or(v);
            v.rsplit('/').next().unwrap_or(v).to_string()
        })
        .collect()
}

/// Order-keeping dedupe that drops empty names.
fn uniq(names: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    names
        .into_iter()
        .filter(|n| !n.is_empty() && seen.insert(n.clone()))
        .collect()
}

/// `tree.deps_from(name, text)`: declared dependency names from one manifest's text; empty when it cannot be read.
pub fn deps_from(name: &str, text: &str) -> Vec<String> {
    let out = match name {
        "Cargo.toml" => cargo_deps(text),
        "pyproject.toml" => pyproject_deps(text),
        "package.json" => package_json_deps(text),
        "go.mod" => Some(go_mod_deps(text)),
        "Package.swift" => Some(package_swift_deps(text)),
        _ => Some(vec![]),
    };
    uniq(out.unwrap_or_default())
}

/// `tree.manifest(git_dir, paths)`: `{files, deps}` from the manifests at depth ≤ 2, or null when there is none.
pub fn manifest(git_dir: &Path, paths: &[String]) -> Value {
    let mut files: Vec<&String> = paths
        .iter()
        .filter(|p| p.matches('/').count() <= 1 && MANIFESTS.contains(&basename(p)))
        .collect();
    if files.is_empty() {
        return Value::Null;
    }
    files.sort();
    let mut deps = vec![];
    for p in &files {
        if let Some(text) = blob_at_head(git_dir, p) {
            deps.extend(deps_from(basename(p), &text));
        }
    }
    let mut seen = HashSet::new();
    let deps: Vec<String> = deps
        .into_iter()
        .filter(|n| seen.insert(n.clone()))
        .take(MANIFEST_CAP)
        .collect();
    json!({"files": files, "deps": deps})
}

/// `tree.tree_facts(git_dir, repo, lines_cfg)`: `{tests, workflows, manifest}`.
pub fn tree_facts(git_dir: &Path, repo: &str, lines_cfg: Option<&LinesCfg>) -> Value {
    let default = LinesCfg::default();
    let lines_cfg = lines_cfg.unwrap_or(&default);
    let paths = paths_at_head(git_dir);
    json!({
        "tests": count_tests(&paths, repo, lines_cfg),
        "workflows": count_workflows(&paths),
        "manifest": manifest(git_dir, &paths),
    })
}

// ---------------------------------------------------------------- lines by language

/// `tree.lines_by_language`: newlines per language over HEAD's text files; null when git fails.
pub fn lines_by_language(head_dir: &Path, repo: &str, lines_cfg: Option<&LinesCfg>) -> Value {
    scan_head(head_dir, repo, lines_cfg)["lines"].clone()
}

/// `tree.scan_head`: `{lines: {language: lines} | null, test_functions: int | null}` in one pass over HEAD's blobs.
pub fn scan_head(head_dir: &Path, repo: &str, lines_cfg: Option<&LinesCfg>) -> Value {
    let default = LinesCfg::default();
    let lines_cfg = lines_cfg.unwrap_or(&default);
    let Some(listing) = git(head_dir, &["ls-tree", "-r", "-l", "HEAD"]) else {
        return json!({"lines": null, "test_functions": null});
    };
    let mut wanted: Vec<(String, &'static str, String)> = vec![];
    for line in py_splitlines(&listing) {
        let (meta, path) = line.split_once('\t').unwrap_or((line, ""));
        let parts: Vec<&str> = meta.split(is_py_space).filter(|s| !s.is_empty()).collect();
        if parts.len() < 4 || parts[1] != "blob" {
            continue;
        }
        let size: u64 = parts[3].parse().unwrap_or(0);
        if let Some(lang) = language(path) {
            if size <= MAX_FILE_BYTES && !excluded(path, repo, lines_cfg) {
                wanted.push((parts[2].to_string(), lang, path.to_string()));
            }
        }
    }
    if wanted.is_empty() {
        return json!({"lines": {}, "test_functions": null});
    }
    let mut counts: Vec<(&'static str, u64)> = vec![];
    let mut tests: HashMap<&'static str, u64> = HashMap::new();
    if let Ok(mut child) = git_cmd(head_dir)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
    {
        // fed on its own thread: writing every id before reading would fill both pipes and stall
        let mut stdin = child.stdin.take().expect("piped stdin");
        let ids: Vec<String> = wanted
            .iter()
            .map(|(sha, _, _)| format!("{sha}\n"))
            .collect();
        let feeder = std::thread::spawn(move || {
            for id in ids {
                if stdin.write_all(id.as_bytes()).is_err() {
                    break;
                }
            }
        });
        let mut rd = BufReader::new(child.stdout.take().expect("piped stdout"));
        for (_sha, lang, path) in &wanted {
            let mut header = vec![];
            if rd.read_until(b'\n', &mut header).unwrap_or(0) == 0 {
                break;
            }
            let parts: Vec<&[u8]> = header
                .split(|b| b.is_ascii_whitespace())
                .filter(|s| !s.is_empty())
                .collect();
            if parts.len() < 3 || parts[1] == b"missing" {
                continue;
            }
            let Some(size) = std::str::from_utf8(parts[2])
                .ok()
                .and_then(|s| s.parse::<usize>().ok())
            else {
                break;
            };
            let mut data = vec![0u8; size];
            if rd.read_exact(&mut data).is_err() {
                break;
            }
            let mut nl = [0u8; 1];
            let _ = rd.read_exact(&mut nl); // the trailing newline git adds after each object
            if data[..data.len().min(8192)].contains(&0) {
                continue;
            }
            let mut n = data.iter().filter(|&&b| b == b'\n').count() as u64;
            if !data.is_empty() && !data.ends_with(b"\n") {
                n += 1;
            }
            match counts.iter_mut().find(|(l, _)| l == lang) {
                Some(c) => c.1 += n,
                None => counts.push((lang, n)),
            }
            let rx = match *lang {
                "Rust" => Some(&*RUST_TEST),
                "Python" if PY_COLLECTED.is_match(path) => Some(&*PY_TEST),
                _ => None,
            };
            if let Some(rx) = rx {
                *tests.entry(lang).or_default() += rx.find_iter(&data).count() as u64;
            }
        }
        drop(rd);
        let _ = feeder.join();
        let _ = child.wait();
    }
    let has_rust_or_python = wanted
        .iter()
        .any(|(_, l, _)| *l == "Rust" || *l == "Python");
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let lines: Map<String, Value> = counts
        .into_iter()
        .map(|(l, n)| (l.to_string(), json!(n)))
        .collect();
    let test_functions = if has_rust_or_python {
        json!(tests.values().sum::<u64>())
    } else {
        Value::Null
    };
    json!({"lines": lines, "test_functions": test_functions})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_string_helpers() {
        assert_eq!(
            py_splitlines("a\r\nb\rc\n\nd"),
            vec!["a", "b", "c", "", "d"]
        );
        assert_eq!(py_splitlines(""), Vec::<&str>::new());
        assert_eq!(py_strip("\x1c a \u{3000}"), "a");
        assert_eq!(splitext_ext("a/.bashrc"), "");
        assert_eq!(splitext_ext("a/..py"), "");
        assert_eq!(splitext_ext(".hidden.py"), ".py");
        assert_eq!(splitext_ext("x.d/y"), "");
        assert_eq!(language("lib/Upper.R"), Some("R"));
        assert_eq!(language("a/.py"), None);
    }

    #[test]
    fn exclusion() {
        let cfg = lines_config(&json!({"lines": {"exclude": {"g": ["/src/engine/"], "h": "x"}}}));
        assert_eq!(cfg.exclude.len(), 1);
        assert!(excluded("src/engine/a.c", "g", &cfg));
        assert!(excluded("src/engine", "g", &cfg));
        assert!(!excluded("src/engineer.c", "g", &cfg));
        assert!(!excluded("src/engine/a.c", "h", &cfg));
        assert!(excluded("a/node_modules/b.js", "h", &cfg));
        assert!(!excluded("node_modules", "h", &cfg));
    }
}
