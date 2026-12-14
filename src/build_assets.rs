//! Port of `scripts/build_assets.py`: the run, the per-sheet checks, the build report
//! (`assets/build-report.json`) and the console lines, for the sheets in [`REGISTRY`] (the hero, which the
//! weekly job builds, and `_blank`). The other supporting sheets build on request only and stay in Python.
//!
//! A sheet is a value implementing [`Sheet`] (Python's sheet-module contract). To port one, add
//! `src/<name>.rs` (with `pub mod <name>;` in lib.rs) holding a unit struct that implements [`Sheet`], and add
//! it to [`REGISTRY`]: that is the one line it changes here.

use crate::edition::{self as E, Edition};
use crate::pyfmt::float_value;
use crate::pyjson;
use crate::pyv::{get, has, repr, truthy};
use crate::timeline::Timeline;
use crate::tokens;
use crate::typeset::Typeset;
use regex::Regex;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

pub const SHEETS: [&str; 1] = ["hero"];
pub const ALL_SHEETS: [&str; 6] = [
    "hero",
    "soundings",
    "approaches",
    "log",
    "instruments",
    "footer",
];

/// Every sheet the Rust build can draw. A name not listed here is "not ported" (still built by Python).
pub static REGISTRY: &[&dyn Sheet] = &[
    &crate::hero::Hero,
    &crate::blank::Blank,
    &crate::instruments::Instruments,
    &crate::log_sheet::Log,
    &crate::footer::Footer,
    &crate::soundings::Soundings,
    &crate::approaches::Approaches,
];

/// The registered sheet called `name`.
pub fn sheet(name: &str) -> Option<&'static dyn Sheet> {
    REGISTRY.iter().copied().find(|s| s.name() == name)
}

/// What a sheet's `build(ctx)` gets (Python's `Ctx`).
pub struct Ctx<'a> {
    pub ed: &'a Edition,
    pub data: &'a Value,
    pub cfg: &'a Value,
    pub tl: &'a mut Timeline,
    pub k: &'a mut Typeset,
    pub sheet: &'static str,
    pub no_sounding: bool,
    /// `SIZES[ed.scale]`
    pub size: (i64, i64),
    /// `load_log(cfg)`: assets/log.json, or None when missing or unreadable
    pub log: Option<&'a Value>,
    /// `--heartbeat` (default) / `--no-heartbeat`
    pub heartbeat: bool,
    /// the repository root (`ROOT`)
    pub root: &'a Path,
}

/// A sheet's build: the document (whole, from `edition::svg`, or a bare body the runner wraps), and what
/// the sheet's report hook writes into its build-report entry, in order (a key already in the entry keeps
/// its place; a new one goes last).
pub struct SheetOut {
    pub doc: String,
    pub report: Vec<(&'static str, Value)>,
}

/// The sheet contract (`scripts/sheets/<name>.py`: NAME, KIND, SIZES, BREAKS, EDITIONS, build, alt, and its
/// `report_hooks` entry, folded into [`SheetOut::report`]).
pub trait Sheet: Sync {
    /// `NAME`
    fn name(&self) -> &'static str;
    /// `KIND`: "chart" | "strip" | "paper" | "edge"
    fn kind(&self) -> &'static str;
    /// `SIZES[scale]` for "desk" and "phone"
    fn size(&self, scale: &str) -> (i64, i64);
    /// `BREAKS`: (what, how, why)
    fn breaks(&self) -> &'static [(&'static str, &'static str, &'static str)];
    /// `editions_for(mod)`: the editions built, in order (default the six).
    fn editions(&self) -> Vec<&'static str> {
        E::EDITION_NAMES.to_vec()
    }
    /// `build(ctx)`. Err is the sheet's own failure, reported as `<sheet>-<edition>: <message>`.
    fn build(&self, ctx: &mut Ctx) -> Result<SheetOut, String>;
    /// `alt(data, cfg)`: ≤ 25 words, plain, from data.
    fn alt(&self, data: &Value, cfg: &Value) -> String;
}

pub struct Args {
    pub editions: Option<Vec<String>>,
    pub no_sounding: bool,
    pub sheets: Option<Vec<String>>,
    pub out: PathBuf,
    pub report: PathBuf,
    pub cfg: PathBuf,
    pub stats: PathBuf,
    pub quiet: bool,
    /// `--heartbeat` (default) / `--no-heartbeat`: the log types its heartbeat line
    pub heartbeat: bool,
}

/// `os.path.abspath`: absolute, `.` and `..` folded.
pub fn abspath(p: &Path) -> PathBuf {
    let a = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut out = PathBuf::new();
    for c in a.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c.as_os_str()),
        }
    }
    out
}

fn comp_eq(a: &Component, b: &Component) -> bool {
    if cfg!(windows) {
        a.as_os_str().to_string_lossy().to_lowercase()
            == b.as_os_str().to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

fn drive(p: &Path) -> String {
    match p.components().next() {
        Some(Component::Prefix(pr)) => pr.as_os_str().to_string_lossy().into_owned(),
        _ => String::new(),
    }
}

/// `os.path.relpath(path, start)`; Err is Python's ValueError for paths on different drives.
pub fn relpath(path: &Path, start: &Path) -> Result<String, String> {
    let (p, s) = (abspath(path), abspath(start));
    let (dp, ds) = (drive(&p), drive(&s));
    if dp.to_lowercase() != ds.to_lowercase() {
        return Err(format!(
            "ValueError: path is on mount {}, start on mount {}",
            repr(&Value::from(dp)),
            repr(&Value::from(ds))
        ));
    }
    let pc: Vec<Component> = p
        .components()
        .filter(|c| !matches!(c, Component::Prefix(_) | Component::RootDir))
        .collect();
    let sc: Vec<Component> = s
        .components()
        .filter(|c| !matches!(c, Component::Prefix(_) | Component::RootDir))
        .collect();
    let mut i = 0;
    while i < pc.len() && i < sc.len() && comp_eq(&pc[i], &sc[i]) {
        i += 1;
    }
    let mut parts: Vec<String> = vec!["..".to_string(); sc.len() - i];
    parts.extend(
        pc[i..]
            .iter()
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    if parts.is_empty() {
        return Ok(".".into());
    }
    Ok(parts.join(std::path::MAIN_SEPARATOR_STR))
}

/// `pathutil.display_path(path, start)`: `relpath`, or the absolute path when the two are on different drives.
pub fn display_path(path: &Path, start: &Path) -> String {
    relpath(path, start).unwrap_or_else(|_| abspath(path).to_string_lossy().into_owned())
}

/// `_rel(path)`: repo-relative when inside the repo, absolute otherwise.
fn rel(path: &Path, root: &Path) -> String {
    let r = display_path(path, root);
    if r.starts_with("..") {
        abspath(path).to_string_lossy().into_owned()
    } else {
        r
    }
}

fn budget_problems(
    sheet: &str,
    ed: &Edition,
    nbytes: usize,
    gz: usize,
    elements: usize,
) -> Vec<String> {
    let mut out = Vec::new();
    if nbytes > tokens::SVG_KB * 1024 {
        out.push(format!(
            "{sheet}-{}: {} KB raw exceeds {} KB",
            ed.name,
            nbytes / 1024,
            tokens::SVG_KB
        ));
    }
    if gz > tokens::GZ_KB * 1024 {
        out.push(format!(
            "{sheet}-{}: {} KB gz exceeds {} KB",
            ed.name,
            gz / 1024,
            tokens::GZ_KB
        ));
    }
    if ed.phone() && nbytes > tokens::PHONE_SVG_KB * 1024 {
        out.push(format!(
            "{sheet}-{}: phone file {} KB exceeds {} KB",
            ed.name,
            nbytes / 1024,
            tokens::PHONE_SVG_KB
        ));
    }
    if elements > tokens::ELEMENTS {
        out.push(format!(
            "{sheet}-{}: {elements} elements exceed {}",
            ed.name,
            tokens::ELEMENTS
        ));
    }
    out
}

static VIEWBOX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"viewBox="0 0 (\d+) (\d+)""#).unwrap());
static ANIM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<(animate|animateTransform|set)\b").unwrap());

/// `last_sentence(alt)`: the text after the last `.`/`!`/`?` followed by white space.
pub fn last_sentence(alt: &str) -> String {
    let s = crate::pyv::strip(alt);
    let chars: Vec<char> = s.chars().collect();
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() && i > 0 && matches!(chars[i - 1], '.' | '!' | '?') {
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            parts.push(std::mem::take(&mut cur));
            continue;
        }
        cur.push(c);
        i += 1;
    }
    parts.push(cur);
    parts
        .iter()
        .map(|p| crate::pyv::strip(p).to_string())
        .rfind(|p| !p.is_empty())
        .unwrap_or_default()
}

struct Built {
    doc: String,
    entry: Map<String, Value>,
    problems: Vec<String>,
}

#[allow(clippy::too_many_arguments)]
fn build_one(
    sh: &dyn Sheet,
    ed: &Edition,
    data: &Value,
    cfg: &Value,
    out_dir: &Path,
    root: &Path,
    stats_sha: &str,
    no_sounding: bool,
    k: &mut Typeset,
    log: Option<&Value>,
    heartbeat: bool,
) -> Result<Built, String> {
    let sheet = sh.name();
    let (w, h) = sh.size(ed.scale);
    k.begin_asset(sheet, "");
    let mut tl = Timeline::new(sheet, ed.motion, sheet == "footer");
    let out = sh.build(&mut Ctx {
        ed,
        data,
        cfg,
        tl: &mut tl,
        k,
        sheet,
        no_sounding,
        size: (w, h),
        log,
        heartbeat,
        root,
    })?;
    let mut doc = out.doc;
    if crate::pyv::strip(&doc).is_empty() {
        return Err("build() returned no document".into());
    }
    if !doc.contains("<svg") {
        doc = E::svg(ed, w, h, &doc, "", sheet); // a bare body: wrap it
    }
    let doc = E::stamp(&doc, &stats_sha[..12]);
    let mut problems: Vec<String> = Vec::new();
    match VIEWBOX.captures(&doc) {
        None => problems.push(format!("{sheet}-{}: no integer viewBox", ed.name)),
        Some(m) => {
            let (a, b): (i64, i64) = (m[1].parse().unwrap_or(-1), m[2].parse().unwrap_or(-1));
            if (a, b) != (w, h) {
                problems.push(format!(
                    "{sheet}-{}: viewBox {}×{} but SIZES says {w}×{h}",
                    ed.name, &m[1], &m[2]
                ));
            }
        }
    }
    if !doc.contains(&format!("id=\"{sheet}-")) && doc.contains("id=\"") {
        problems.push(format!(
            "{sheet}-{}: ids are not prefixed {sheet}- (use edition.svg)",
            ed.name
        ));
    }
    if !ed.motion && ANIM.is_match(&doc) {
        problems.push(format!(
            "{sheet}-{}: still edition contains animation elements",
            ed.name
        ));
    }
    let motion = tl.report();
    if let Some(v) = motion.get("violations").and_then(Value::as_array) {
        for p in v {
            problems.push(format!(
                "{sheet}-{}: motion: {}",
                ed.name,
                crate::pyv::to_str(p)
            ));
        }
    }
    let data_bytes = doc.as_bytes();
    let (nbytes, gz) = (data_bytes.len(), E::gz_size(data_bytes));
    let (elements, paths) = (E::count_elements(&doc), E::count_paths(&doc));
    problems.extend(budget_problems(sheet, ed, nbytes, gz, elements));
    let alt = crate::pyv::strip(&sh.alt(data, cfg)).to_string();
    let relp = rel(&out_dir.join(E::file_name(sheet, ed.name)), root);
    let mut entry = Map::new();
    entry.insert("svg".into(), Value::from(relp));
    entry.insert(
        "sha256".into(),
        Value::from(format!("{:x}", Sha256::digest(data_bytes))),
    );
    entry.insert("w".into(), Value::from(w));
    entry.insert("h".into(), Value::from(h));
    entry.insert("form".into(), Value::from(ed.form()));
    entry.insert("edition".into(), Value::from(ed.name));
    entry.insert("sheet".into(), Value::from(sheet));
    entry.insert("kind".into(), Value::from(sh.kind()));
    entry.insert("bytes".into(), Value::from(nbytes));
    entry.insert("gz".into(), Value::from(gz));
    entry.insert("elements".into(), Value::from(elements));
    entry.insert("paths".into(), Value::from(paths));
    entry.insert(
        "breaks".into(),
        Value::Array(
            sh.breaks()
                .iter()
                .map(|(a, b, c)| json!([a, b, c]))
                .collect(),
        ),
    );
    entry.insert("alt".into(), Value::from(alt.clone()));
    entry.insert(
        "alt_words".into(),
        Value::from(crate::pyv::split_ws(&alt).len()),
    );
    for key in ["text", "exclusions", "symbols_used", "legend", "lights"] {
        entry.insert(key.into(), json!([]));
    }
    entry.insert("motion".into(), Value::Null);
    entry.insert("features".into(), json!([]));
    entry.insert("bracket_failures".into(), Value::from(0));
    entry.insert("lock_drift".into(), json!([]));
    entry.insert("area_law".into(), Value::from("area∝commits"));
    entry.insert("motion".into(), motion);
    // typeset_report
    entry.insert("text".into(), Value::Array(k.run_records()));
    entry.insert("exclusions".into(), Value::Array(k.exclusions_named()));
    entry.insert("glyph_defs".into(), Value::from(k.glyph_count()));
    entry.insert("type_warnings".into(), json!(k.warnings()));
    for p in k.check_type(ed.theme.edition, ed.scale, sheet) {
        problems.push(format!("{sheet}-{}: type: {p}", ed.name));
    }
    for p in k.check_budget() {
        problems.push(format!("{sheet}-{}: type budget: {p}", ed.name));
    }
    // the sheet's report hook
    for (key, v) in out.report {
        entry.insert(key.into(), v);
    }
    Ok(Built {
        doc,
        entry,
        problems,
    })
}

/// `load_log(cfg)`: `[log] path` (default assets/log.json) under the root, or None when missing or unreadable.
fn load_log(cfg: &Value, root: &Path) -> Option<Value> {
    let lc = get(cfg, "log");
    let p = if has(lc, "path") {
        crate::pyv::to_str(get(lc, "path"))
    } else {
        "assets/log.json".to_string()
    };
    let text = std::fs::read_to_string(root.join(p)).ok()?;
    serde_json::from_str(&text).ok()
}

/// `built_stamp(data)`: SOURCE_DATE_EPOCH, else the stats' own timestamp, else now.
fn built_stamp(data: &Value) -> String {
    if let Ok(sde) = std::env::var("SOURCE_DATE_EPOCH")
        && !sde.is_empty()
        && let Ok(secs) = sde.trim().parse::<i64>()
    {
        return utc_stamp(secs);
    }
    for key in ["updated_at", "updated"] {
        let v = get(data, key);
        if truthy(v) {
            return crate::pyv::to_str(v);
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    utc_stamp(now)
}

fn utc_stamp(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    // 1970-01-01 is ordinal 719162 (days since 0001-01-01)
    let d = crate::date::Date::from_ordinal(719162 + days);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}Z",
        d.y,
        d.m,
        d.d,
        rem / 3600,
        (rem % 3600) / 60
    )
}

/// The run. Returns the number of problems (0 = clean), or Err(message) for a fatal error (exit 1).
pub fn run(root: &Path, a: &Args) -> Result<usize, String> {
    let root = abspath(root);
    let cfg_text =
        std::fs::read_to_string(&a.cfg).map_err(|e| format!("{}: {e}", a.cfg.display()))?;
    let cfg: toml::Value =
        toml::from_str(&cfg_text).map_err(|e| format!("{}: {e}", a.cfg.display()))?;
    let cfg: Value = serde_json::to_value(cfg).map_err(|e| e.to_string())?;
    let raw = std::fs::read(&a.stats).map_err(|e| format!("{}: {e}", a.stats.display()))?;
    let stats_sha = format!("{:x}", Sha256::digest(&raw));
    let mut data: Value =
        serde_json::from_slice(&raw).map_err(|e| format!("{}: {e}", a.stats.display()))?;
    if a.no_sounding
        && let Some(o) = data.as_object_mut()
    {
        o.insert("no_sounding".into(), Value::Bool(true));
        if !o.contains_key("provenance") {
            o.insert("provenance".into(), Value::Object(Map::new()));
        }
        if let Some(p) = o.get_mut("provenance").and_then(Value::as_object_mut) {
            p.insert("mode".into(), Value::from("cache-failed"));
        }
    }
    let names: Vec<String> = match &a.sheets {
        Some(s) if !s.is_empty() => s.clone(),
        _ => SHEETS.iter().map(|s| s.to_string()).collect(),
    };
    let motion = get(&cfg, "motion");
    let enabled = if has(motion, "enabled") {
        truthy(get(motion, "enabled"))
    } else {
        true
    };
    let force_still = !enabled
        || std::env::var("MOTION")
            .map(|m| m.to_lowercase() == "off")
            .unwrap_or(false);
    if let Some(eds) = &a.editions {
        let unknown: Vec<Value> = eds
            .iter()
            .filter(|n| E::edition(n).is_none())
            .map(|n| Value::from(n.clone()))
            .collect();
        if !unknown.is_empty() {
            eprintln!(
                "ERROR: unknown editions {}; known: {}",
                repr(&Value::Array(unknown)),
                E::EDITIONS
                    .iter()
                    .map(|e| e.name)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            return Ok(1);
        }
    }
    let stats_rel = display_path(&a.stats, &root);
    let mut problems: Vec<String> = Vec::new();
    let mut sheets_out = Map::new();
    let mut poem: Vec<(String, String)> = Vec::new();
    let mut k = Typeset::new(&root);
    let log = load_log(&cfg, &root);
    for name in &names {
        let Some(sh) = sheet(name) else {
            let msg = if root
                .join("scripts")
                .join("sheets")
                .join(format!("{name}.py"))
                .exists()
            {
                format!(
                    "sheet {name} is not ported to the Rust build; build it with python3 scripts/build_assets.py --sheets {name}"
                )
            } else {
                format!("no sheet module scripts/sheets/{name}.py")
            };
            eprintln!("ERROR: {msg}");
            problems.push(msg);
            continue;
        };
        for ed_name in sh.editions() {
            if let Some(f) = &a.editions
                && !f.iter().any(|x| x == ed_name)
            {
                continue;
            }
            let mut ed = E::edition(ed_name).unwrap();
            if force_still {
                ed = ed.as_still();
            }
            let built = match build_one(
                sh,
                &ed,
                &data,
                &cfg,
                &a.out,
                &root,
                &stats_sha,
                a.no_sounding,
                &mut k,
                log.as_ref(),
                a.heartbeat,
            ) {
                Ok(b) => b,
                Err(e) => {
                    let msg = format!("{name}-{ed_name}: {e}");
                    eprintln!("ERROR: {msg}");
                    problems.push(msg);
                    continue;
                }
            };
            let path = a.out.join(E::file_name(name, ed_name));
            let (nbytes, gz) =
                E::write(&path, &built.doc).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut entry = built.entry;
            let relp = rel(&path, &root);
            entry.insert("svg".into(), Value::from(relp.clone()));
            let elements = entry["elements"].clone();
            let alt = entry["alt"].as_str().unwrap_or("").to_string();
            sheets_out.insert(format!("{name}-{ed_name}"), Value::Object(entry));
            for p in &built.problems {
                eprintln!("PROBLEM: {p}");
            }
            problems.extend(built.problems);
            if !a.quiet {
                println!(
                    "wrote {relp}  {} KB / {} KB gz · {elements} elements",
                    nbytes / 1024,
                    gz / 1024
                );
            }
            if !poem.iter().any(|(n, _)| n == name) && !alt.is_empty() {
                poem.push((name.clone(), last_sentence(&alt)));
            }
        }
    }
    let mut poem_out: Vec<Value> = Vec::new();
    for n in ALL_SHEETS {
        if let Some((_, s)) = poem.iter().find(|(m, _)| m == n) {
            poem_out.push(Value::from(s.clone()));
        }
    }
    for (n, s) in &poem {
        if !ALL_SHEETS.contains(&n.as_str()) {
            poem_out.push(Value::from(s.clone()));
        }
    }
    let n_sheets = sheets_out.len();
    let n_problems = problems.len();
    let mut report = Map::new();
    report.insert("built".into(), Value::from(built_stamp(&data)));
    report.insert("release".into(), Value::from(E::RELEASE));
    report.insert("stats_sha".into(), Value::from(stats_sha));
    report.insert("stats".into(), Value::from(stats_rel));
    report.insert("no_sounding".into(), Value::from(a.no_sounding));
    report.insert("motion_enabled".into(), Value::from(!force_still));
    report.insert("poem".into(), Value::Array(poem_out));
    report.insert("sheets".into(), Value::Object(sheets_out));
    report.insert("problems".into(), json!(problems));
    let rp = abspath(&a.report);
    if let Some(parent) = rp.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let mut text = pyjson::dumps(&Value::Object(report), 1);
    text.push('\n');
    std::fs::write(&a.report, text).map_err(|e| format!("{}: {e}", a.report.display()))?;
    if !a.quiet {
        println!(
            "report {}: {n_sheets} files, {n_problems} problems",
            rel(&a.report, &root)
        );
    }
    let _ = float_value;
    Ok(n_problems)
}
