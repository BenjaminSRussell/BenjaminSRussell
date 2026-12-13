//! `bsr check`: the chart's gate, ported from `scripts/check.py` and its plug-ins under `scripts/checks/`.
//!
//! Three tiers (fast, render, perf), one function per plug-in, four exit codes:
//! 0 pass · 1 fail · 2 pass with warnings · 3 could not check. The printed findings, the verdict line,
//! the Markdown summary and the exit code match the Python's; only the per-plug-in timings differ.

use crate::build_assets::display_path;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub mod alt;
pub mod bounds;
pub mod contrast;
pub mod data;
pub mod expiry;
pub mod flash;
pub mod frames;
pub mod legend;
pub mod log;
pub mod motion;
pub mod perf;
pub mod position;
pub mod readme;
pub mod size;
pub mod strings;
pub mod type_;
pub mod xml;

pub const TIERS: [&str; 3] = ["fast", "render", "perf"];
pub const EDITION_SUFFIXES: [&str; 8] = [
    "phone-still-day",
    "phone-still-night",
    "still-day",
    "still-night",
    "phone-day",
    "phone-night",
    "day",
    "night",
];

/// One result. level: fail (exit 1) · warn (exit 2) · error = could not check (exit 3) · info.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub level: &'static str,
    pub code: String,
    pub msg: String,
    pub where_: String,
}

impl fmt::Display for Finding {
    /// `f"{self.level.upper():5} {self.code}{w}: {self.msg}"`
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let w = if self.where_.is_empty() {
            String::new()
        } else {
            format!(" [{}]", self.where_)
        };
        write!(
            f,
            "{:5} {}{w}: {}",
            self.level.to_uppercase(),
            self.code,
            self.msg
        )
    }
}

fn mk(level: &'static str, code: &str, msg: impl Into<String>, where_: &str) -> Finding {
    Finding {
        level,
        code: code.to_string(),
        msg: msg.into(),
        where_: where_.to_string(),
    }
}

pub fn fail(code: &str, msg: impl Into<String>) -> Finding {
    mk("fail", code, msg, "")
}
pub fn warn(code: &str, msg: impl Into<String>) -> Finding {
    mk("warn", code, msg, "")
}
pub fn error(code: &str, msg: impl Into<String>) -> Finding {
    mk("error", code, msg, "")
}
pub fn info(code: &str, msg: impl Into<String>) -> Finding {
    mk("info", code, msg, "")
}

impl Finding {
    /// The `where` argument: `fail(code, msg, where)`.
    pub fn at(mut self, where_: impl Into<String>) -> Finding {
        self.where_ = where_.into();
        self
    }
}

/// A plug-in's result: `Err` is Python's uncaught exception (reported as PLUGIN-CRASH).
pub type CheckResult = Result<Vec<Finding>, String>;

/// Every plug-in sees the same view of the artefacts (`CheckCtx`).
pub struct Ctx {
    /// Absolute repository root.
    pub root: PathBuf,
    pub out_dir: PathBuf,
    /// File stem -> path, in `sorted(os.listdir(out_dir))` order, filtered by --only sheet names.
    pub svgs: Vec<(String, PathBuf)>,
    pub report: Option<Value>,
    pub report_path: PathBuf,
    /// chart.toml as JSON (`{}` when missing).
    pub cfg: Value,
    pub cfg_path: PathBuf,
    pub stats: Option<Value>,
    pub stats_path: PathBuf,
    pub log: Option<Value>,
    pub readme: String,
    pub readme_path: PathBuf,
    pub ci: bool,
    pub release: bool,
    pub dev: bool,
    pub tier: &'static str,
    /// `dt.date.today()`: (year, month, day), local time.
    pub today: (i32, u32, u32),
    texts: RefCell<HashMap<String, String>>,
}

/// Python's text-mode read: UTF-8, universal newlines (`\r\n` and `\r` read as `\n`).
pub fn read_text_universal(path: &Path) -> std::io::Result<String> {
    let s = std::fs::read_to_string(path)?;
    Ok(universal_newlines(&s))
}

pub fn universal_newlines(s: &str) -> String {
    if s.contains('\r') {
        s.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        s.to_string()
    }
}

impl Ctx {
    pub fn svg_path(&self, name: &str) -> Option<&Path> {
        self.svgs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, p)| p.as_path())
    }

    /// `svg_text(name)`, cached.
    pub fn svg_text(&self, name: &str) -> Result<String, String> {
        if let Some(t) = self.texts.borrow().get(name) {
            return Ok(t.clone());
        }
        let p = self
            .svg_path(name)
            .ok_or_else(|| format!("KeyError: {}", crate::pyv::repr(&Value::from(name))))?;
        let t = read_text_universal(p).map_err(|e| e.to_string())?;
        self.texts.borrow_mut().insert(name.to_string(), t.clone());
        Ok(t)
    }

    pub fn split(name: &str) -> (&str, &str) {
        for suf in EDITION_SUFFIXES {
            if let Some(head) = name.strip_suffix(suf).and_then(|h| h.strip_suffix('-')) {
                return (head, suf);
            }
        }
        (name, "")
    }

    pub fn sheet_of(name: &str) -> &str {
        Self::split(name).0
    }

    pub fn edition_of(name: &str) -> &str {
        Self::split(name).1
    }

    /// `sorted({sheet_of(n) for n in svgs})`
    pub fn sheets(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .svgs
            .iter()
            .map(|(n, _)| Self::sheet_of(n).to_string())
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// The stems, in order.
    pub fn svg_names(&self) -> Vec<String> {
        self.svgs.iter().map(|(n, _)| n.clone()).collect()
    }

    /// `ctx.cfg.get(key, {})`
    pub fn cfg_table(&self, key: &str) -> &Value {
        static EMPTY: std::sync::LazyLock<Value> =
            std::sync::LazyLock::new(|| Value::Object(Default::default()));
        self.cfg.get(key).unwrap_or(&EMPTY)
    }
}

fn read_json(path: &Path) -> Option<Value> {
    let t = read_text_universal(path).ok()?;
    serde_json::from_str(&t).ok()
}

pub fn today_local() -> (i32, u32, u32) {
    use chrono::Datelike;
    let d = chrono::Local::now().date_naive();
    (d.year(), d.month(), d.day())
}

/// `make_ctx(root, only_sheets, ...)`
pub fn make_ctx(
    root: &Path,
    only_sheets: Option<&[String]>,
    flags: (bool, bool, bool),
    out_dir: Option<&Path>,
    report_path: Option<&Path>,
) -> Result<Ctx, String> {
    let cfg_path = root.join("chart.toml");
    let cfg: Value = match std::fs::read_to_string(&cfg_path) {
        Ok(text) => {
            let t: toml::Value = toml::from_str(&text)
                .map_err(|e| format!("tomllib.TOMLDecodeError: {}: {e}", cfg_path.display()))?;
            serde_json::to_value(t).map_err(|e| e.to_string())?
        }
        Err(_) => Value::Object(Default::default()),
    };
    let out_dir = match out_dir {
        Some(p) => p.to_path_buf(),
        None => {
            let rel = cfg
                .get("chart")
                .and_then(|c| c.get("out_dir"))
                .and_then(Value::as_str)
                .unwrap_or("assets/v9");
            root.join(rel)
        }
    };
    let mut svgs = Vec::new();
    if out_dir.is_dir() {
        let mut names: Vec<String> = std::fs::read_dir(&out_dir)
            .map_err(|e| e.to_string())?
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for fname in names {
            if let Some(stem) = fname.strip_suffix(".svg") {
                if let Some(only) = only_sheets {
                    if !only.iter().any(|s| s == Ctx::sheet_of(stem)) {
                        continue;
                    }
                }
                svgs.push((stem.to_string(), out_dir.join(&fname)));
            }
        }
    }
    let log_rel = cfg
        .get("log")
        .and_then(|c| c.get("path"))
        .and_then(Value::as_str)
        .unwrap_or("assets/log.json")
        .to_string();
    let report_path = report_path
        .map(Path::to_path_buf)
        .unwrap_or_else(|| root.join("assets").join("build-report.json"));
    let stats_path = root.join("assets").join("stats.json");
    let readme_path = root.join("README.md");
    let (ci, release, dev) = flags;
    Ok(Ctx {
        root: root.to_path_buf(),
        out_dir,
        svgs,
        report: read_json(&report_path),
        report_path,
        cfg,
        cfg_path,
        stats: read_json(&stats_path),
        stats_path,
        log: read_json(&root.join(log_rel)),
        readme: read_text_universal(&readme_path).unwrap_or_default(),
        readme_path,
        ci,
        release,
        dev,
        tier: "fast",
        today: today_local(),
        texts: RefCell::new(HashMap::new()),
    })
}

pub struct Plugin {
    pub name: &'static str,
    pub tier: &'static str,
    pub release_only: bool,
    pub run: fn(&Ctx) -> CheckResult,
}

/// `discover()`: every plug-in, sorted by (tier, name).
pub fn plugins() -> Vec<Plugin> {
    let p = |name, tier, run| Plugin {
        name,
        tier,
        release_only: false,
        run,
    };
    let mut v = vec![
        p("alt", "fast", alt::check as fn(&Ctx) -> CheckResult),
        p("bounds", "fast", bounds::check),
        p("contrast", "fast", contrast::check),
        p("data", "fast", data::check),
        p("expiry", "fast", expiry::check),
        p("flash", "fast", flash::check),
        p("frames", "render", frames::check),
        p("legend", "fast", legend::check),
        p("log", "fast", log::check),
        p("motion", "fast", motion::check),
        p("perf", "perf", perf::check),
        p("position", "fast", position::check),
        p("readme", "fast", readme::check),
        p("size", "fast", size::check),
        p("strings", "fast", strings::check),
        p("type", "fast", type_::check),
        p("xml", "fast", xml::check),
    ];
    v.sort_by_key(|p| (TIERS.iter().position(|t| *t == p.tier).unwrap(), p.name));
    v
}

pub fn run_plugin(p: &Plugin, ctx: &Ctx) -> Vec<Finding> {
    match (p.run)(ctx) {
        Ok(v) => v,
        Err(e) => vec![error("PLUGIN-CRASH", format!("{} raised {e}", p.name))],
    }
}

pub fn exit_code(findings: &[Finding]) -> u8 {
    let has = |l: &str| findings.iter().any(|f| f.level == l);
    if has("fail") {
        1
    } else if has("error") {
        3
    } else if has("warn") {
        2
    } else {
        0
    }
}

pub struct Opts {
    pub ci: bool,
    pub release: bool,
    pub dev: bool,
    pub only: Option<Vec<String>>,
    pub tiers: Option<Vec<String>>,
    pub out_dir: Option<PathBuf>,
    pub report: Option<PathBuf>,
    pub quiet: bool,
    pub summary: Option<PathBuf>,
}

/// `_split(s)`: `re.split(r"[,\s]+", s)` without the empty parts.
pub fn split_list(s: &str) -> Vec<String> {
    s.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|p| !p.is_empty())
        .map(String::from)
        .collect()
}

/// `main(...)`: prints the run, the findings and the verdict; returns the exit code.
pub fn run(root: &Path, o: &Opts, out: &mut dyn Write) -> Result<u8, String> {
    let ci = o.ci || o.release;
    let tiers: Vec<String> = match &o.tiers {
        Some(t) => t.clone(),
        None if ci => TIERS.iter().map(|s| s.to_string()).collect(),
        None => vec!["fast".into(), "render".into()],
    };
    let plugins = plugins();
    let only = o.only.clone().unwrap_or_default();
    let only_checks: Vec<&String> = only
        .iter()
        .filter(|n| plugins.iter().any(|p| p.name == n.as_str()))
        .collect();
    let only_sheets: Vec<String> = only
        .iter()
        .filter(|n| !plugins.iter().any(|p| p.name == n.as_str()))
        .cloned()
        .collect();
    let mut ctx = make_ctx(
        root,
        if only_sheets.is_empty() {
            None
        } else {
            Some(&only_sheets)
        },
        (ci, o.release, o.dev),
        o.out_dir.as_deref(),
        o.report.as_deref(),
    )?;
    let mut findings: Vec<Finding> = Vec::new();
    if ctx.svgs.is_empty() {
        findings.push(error(
            "NO-SHEETS",
            format!(
                "no SVGs under {}; run build_assets.py first",
                display_path(&ctx.out_dir, root)
            ),
        ));
    }
    if ctx.report.is_none() {
        findings.push(error(
            "NO-REPORT",
            "assets/build-report.json missing or unreadable",
        ));
    }
    let mut ran: Vec<(&str, &str, usize, f64)> = Vec::new();
    let w = |out: &mut dyn Write, s: String| writeln!(out, "{s}").map_err(|e| e.to_string());
    for tier in TIERS {
        if !tiers.iter().any(|t| t == tier) {
            continue;
        }
        if tier != "fast" && exit_code(&findings) == 1 {
            if !o.quiet {
                w(out, format!("-- {tier} tier skipped: fast tier failed"))?;
            }
            break;
        }
        for p in &plugins {
            if p.tier != tier
                || (!only_checks.is_empty() && !only_checks.iter().any(|n| *n == p.name))
                || (p.release_only && !o.release)
            {
                continue;
            }
            ctx.tier = tier;
            let t0 = Instant::now();
            let res = run_plugin(p, &ctx);
            ran.push((tier, p.name, res.len(), t0.elapsed().as_secs_f64()));
            findings.extend(res);
        }
    }
    let code = exit_code(&findings);
    if !o.quiet {
        for (tier, name, n, secs) in &ran {
            w(
                out,
                format!(
                    "-- {tier:6} {name:12} {n:3} finding(s)  {:6.0} ms",
                    secs * 1000.0
                ),
            )?;
        }
        for f in &findings {
            if f.level != "info" || o.dev {
                w(out, f.to_string())?;
            }
        }
        let verdict = match code {
            0 => "pass",
            1 => "FAIL",
            2 => "pass with warnings",
            _ => "could not check",
        };
        let count = |l: &str| findings.iter().filter(|f| f.level == l).count();
        w(
            out,
            format!(
                "check.py: {verdict} (exit {code}) · {} fail · {} warn · {} error",
                count("fail"),
                count("warn"),
                count("error")
            ),
        )?;
    }
    if let Some(sp) = &o.summary {
        let mut s = format!("### check.py — exit {code}\n\n");
        for f in &findings {
            if f.level != "info" {
                s.push_str(&format!(
                    "- `{}` **{}** {} {}\n",
                    f.level, f.code, f.where_, f.msg
                ));
            }
        }
        s.push('\n');
        let mut fh = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(sp)
            .map_err(|e| format!("{}: {e}", sp.display()))?;
        fh.write_all(s.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(code)
}

/// argparse's usage block for `check.py`, printed with its errors.
pub const USAGE: &str = "usage: check.py [-h] [--ci] [--release] [--dev] [--only ONLY] [--tier TIER]\n                [--out-dir OUT_DIR] [--report REPORT] [--summary SUMMARY] [-q]\n";
