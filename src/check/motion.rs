//! Port of scripts/checks/motion.py: static motion lint for the built SVGs (T4).
//!
//! Per file: no `animateMotion`; geometry animates only as a frozen one-shot ≤ 4 s; no `filter` under anything
//! animated; only opacity/transform loop, on a `tokens.LOOP_PERIODS` period; discrete instants on the 0.5 s grid
//! (typing bursts excepted); no syncbase timing; opacity freeze-ins start from opacity="0"; stills carry no
//! animation; per-sheet loop and repaint budgets. Then the build report's Timeline violations.

use super::xml::{ParseFail, Tree, crash, et_parse};
use super::{CheckResult, Ctx, Finding, error, fail, warn};
use crate::build_assets::relpath;
use crate::pyfmt::{fixed, g, round_n};
use crate::pyv::{self, PyErr};
use crate::tokens;
use regex::Regex;
use serde_json::Value;
use std::path::Path;
use std::sync::LazyLock;

const GEOMETRY_ATTRS: [&str; 23] = [
    "x",
    "y",
    "cx",
    "cy",
    "width",
    "height",
    "r",
    "rx",
    "ry",
    "x1",
    "y1",
    "x2",
    "y2",
    "d",
    "points",
    "stroke-dashoffset",
    "stroke-dasharray",
    "stroke-width",
    "font-size",
    "offset",
    "startOffset",
    "pathLength",
    "viewBox",
];
const GEOMETRY_MAX_DUR: f64 = 4.0;
const LOOP_ATTRS: [&str; 2] = ["opacity", "transform"];
const ANIM_TAGS: [&str; 4] = ["animate", "animateTransform", "animateMotion", "set"];
const TYPED_WINDOW: (f64, f64) = (40.0, 52.0);
const GRID_TOL: f64 = 0.0025;
static SYNCBASE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:[A-Za-z_][\w-]*\.(?:end|begin|repeat)|repeatEvent|accessKey)").unwrap()
});
static SECS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(-?[0-9]+(?:\.[0-9]+)?)\s*(ms|s|min)?$").unwrap());
static SPLIT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[-.]").unwrap());

/// (indefinite animations, repaints/s after the opening) per sheet; `None` repaints: the perf gate measures it.
fn budget(sheet: &str) -> Option<(usize, Option<f64>)> {
    match sheet {
        "hero" => Some((2, Some(1.0))),
        "soundings" => Some((0, Some(0.0))),
        "approaches" => Some((10, Some(2.0))),
        "log" => Some((1, Some(2.0))),
        "instruments" => Some((0, Some(0.0))),
        "footer" => Some((12, None)),
        _ => None,
    }
}

fn local(tag: &str) -> &str {
    tag.rsplit_once('}').map_or(tag, |(_, l)| l)
}

/// `_secs(v)`.
fn secs(v: Option<&str>) -> Option<f64> {
    let v = pyv::strip(v?);
    if v == "indefinite" || v.is_empty() {
        return None;
    }
    let m = SECS_RE.captures(v)?;
    let x: f64 = m[1].parse().ok()?;
    Some(match m.get(2).map(|g| g.as_str()) {
        Some("ms") => x / 1000.0,
        Some("min") => x * 60.0,
        _ => x,
    })
}

fn on_grid(t: f64) -> bool {
    let q = tokens::QUANTUM;
    (t - (t / q).round_ties_even() * q).abs() < GRID_TOL
}

/// `os.path.basename`.
fn basename(path: &str) -> &str {
    let cut = if cfg!(windows) {
        path.rfind(['/', '\\'])
    } else {
        path.rfind('/')
    };
    cut.map_or(path, |i| &path[i + 1..])
}

fn sheet_of(path: &str) -> &str {
    SPLIT_RE.split(basename(path)).next().unwrap_or("")
}

fn is_frozen_file(path: &str) -> bool {
    let base = basename(path);
    if base.contains("-still") {
        return true;
    }
    if base.contains("-phone") && !base.starts_with("hero") {
        return true;
    }
    matches!(sheet_of(path), "soundings" | "instruments" | "legend")
}

/// Python float `x % 96.0`.
fn pymod96(x: f64) -> f64 {
    let m = x % 96.0;
    if m != 0.0 && m < 0.0 { m + 96.0 } else { m }
}

fn loop_periods_repr() -> String {
    let parts: Vec<String> = tokens::LOOP_PERIODS
        .iter()
        .map(|p| format!("{}", *p as i64))
        .collect();
    format!("({})", parts.join(", "))
}

/// `scan(svg_text, name)`.
fn scan(text: &str, name: &str) -> CheckResult {
    let mut out: Vec<Finding> = Vec::new();
    let t = match et_parse(text) {
        Ok(t) => t,
        Err(ParseFail::Expat(m)) => {
            return Ok(vec![
                error("MOTION-XML", format!("not well-formed XML: {m}")).at(name),
            ]);
        }
        Err(ParseFail::Other(m)) => return Err(format!("{m} ({m})")),
    };
    let err = |out: &mut Vec<Finding>, code: &str, msg: String| out.push(fail(code, msg).at(name));
    let frozen = is_frozen_file(name);
    // (anim element, its parent, under class="typed")
    let mut anims: Vec<(usize, usize, bool)> = Vec::new();

    fn walk(
        t: &Tree,
        el: usize,
        animated_ancestor: bool,
        typed: bool,
        out: &mut Vec<Finding>,
        anims: &mut Vec<(usize, usize, bool)>,
        name: &str,
    ) {
        let e = &t.els[el];
        let has_anim_child = e
            .children
            .iter()
            .any(|&c| ANIM_TAGS.contains(&local(&t.els[c].tag)));
        let typed = typed || pyv::split_ws(t.get(el, "class").unwrap_or("")).contains(&"typed");
        if t.get(el, "filter").is_some() && (animated_ancestor || has_anim_child) {
            out.push(
                fail(
                    "MOTION-FILTER",
                    format!(
                        "<{} filter=…> under an animated ancestor (12: never filter what moves)",
                        local(&e.tag)
                    ),
                )
                .at(name),
            );
        }
        for &c in &e.children {
            if ANIM_TAGS.contains(&local(&t.els[c].tag)) {
                anims.push((c, el, typed));
            }
            walk(
                t,
                c,
                animated_ancestor || has_anim_child,
                typed,
                out,
                anims,
                name,
            );
        }
    }
    walk(&t, 0, false, false, &mut out, &mut anims, name);

    if frozen && !anims.is_empty() {
        err(
            &mut out,
            "MOTION-STILL",
            format!(
                "frozen edition contains {} animation element(s); stills carry zero <animate*>/<set>",
                anims.len()
            ),
        );
    }

    let mut instants: Vec<f64> = Vec::new();
    let add = |instants: &mut Vec<f64>, v: f64| {
        if !instants.contains(&v) {
            instants.push(v);
        }
    };
    let mut loops = 0usize;
    let q = g(tokens::QUANTUM);
    for &(a, parent, typed) in &anims {
        let get = |k: &str| t.get(a, k);
        let tag = local(&t.els[a].tag);
        let attr = get("attributeName").unwrap_or("");
        let begin_raw = get("begin").unwrap_or("0s");
        let end_raw = get("end");
        for raw in [Some(begin_raw), end_raw].into_iter().flatten() {
            if !raw.is_empty() && SYNCBASE.is_match(raw) {
                err(
                    &mut out,
                    "MOTION-SYNCBASE",
                    format!("syncbase in {tag} {attr}: {}", pyv::repr(&Value::from(raw))),
                );
            }
        }
        if tag == "animateMotion" {
            err(
                &mut out,
                "MOTION-ANIMATEMOTION",
                "animateMotion (re-rasters every frame while active, holds included)".into(),
            );
            continue;
        }
        let Some(begin) = secs(Some(begin_raw)) else {
            err(
                &mut out,
                "MOTION",
                format!(
                    "{tag} {attr}: unreadable begin {}",
                    pyv::repr(&Value::from(begin_raw))
                ),
            );
            continue;
        };
        let repeat = get("repeatCount");
        let is_loop = repeat.is_some_and(|r| r != "1");
        let dur = secs(get("dur"));
        let calc = get("calcMode").unwrap_or("linear");
        let typed = typed
            && TYPED_WINDOW.0 <= begin
            && begin <= TYPED_WINDOW.1
            && matches!(repeat, None | Some("1"));
        if tag == "set" {
            let where_ = local(&t.els[parent].tag);
            if !on_grid(begin) && !typed {
                err(
                    &mut out,
                    "MOTION",
                    format!("<set {attr}> begins off the {q} s grid at {} s", g(begin)),
                );
            }
            if attr == "opacity" && get("to") == Some("1") && t.get(parent, "opacity") != Some("0")
            {
                err(
                    &mut out,
                    "MOTION",
                    format!(
                        "<set opacity to=1 at {}s> on a <{where_}> without base opacity=\"0\"",
                        g(begin)
                    ),
                );
            }
            continue;
        }
        let attr_name = if attr == "transform" || tag == "animateTransform" {
            "transform"
        } else {
            attr
        };
        let quoted = pyv::repr(&Value::from(attr_name));
        let dur_raw = get("dur");
        if is_loop {
            loops += 1;
            if !LOOP_ATTRS.contains(&attr_name) {
                err(
                    &mut out,
                    "MOTION-LOOP-ATTR",
                    format!("repeatCount on {quoted}: only opacity/transform may loop"),
                );
            }
            if !dur.is_some_and(|d| tokens::LOOP_PERIODS.iter().any(|p| (d - p).abs() < 1e-9)) {
                let dr = dur_raw.map_or("None".to_string(), |d| pyv::repr(&Value::from(d)));
                err(
                    &mut out,
                    "MOTION",
                    format!(
                        "loop period {dr} on {attr_name} not in LOOP_PERIODS {}",
                        loop_periods_repr()
                    ),
                );
            }
            if calc != "discrete" && sheet_of(name) != "footer" {
                err(
                    &mut out,
                    "MOTION",
                    format!("continuous loop on {attr_name} ({calc}) outside the ambient sheet"),
                );
            }
        }
        if GEOMETRY_ATTRS.contains(&attr_name) {
            if is_loop {
                err(
                    &mut out,
                    "MOTION-GEOMETRY",
                    format!("geometry attribute {quoted} loops"),
                );
            } else if dur.is_none_or(|d| d > GEOMETRY_MAX_DUR) || get("fill") != Some("freeze") {
                err(
                    &mut out,
                    "MOTION-GEOMETRY",
                    format!(
                        "geometry attribute {quoted} animated for {} (limit a frozen {} s one-shot)",
                        dur_raw.unwrap_or("None"),
                        g(GEOMETRY_MAX_DUR)
                    ),
                );
            } else if begin + dur.unwrap() > 60.0 {
                out.push(
                    warn(
                        "MOTION-GEOMETRY",
                        format!(
                            "geometry one-shot {quoted} ends at {} s (openings are ≤ 4 s after their group starts)",
                            g(begin + dur.unwrap())
                        ),
                    )
                    .at(name),
                );
            }
        }
        // opacity freeze-in: base must be 0
        if attr_name == "opacity" && !is_loop && get("fill") == Some("freeze") {
            let first = get("values").unwrap_or("").split(';').next().unwrap_or("");
            if pyv::strip(first) == "0" && t.get(parent, "opacity") != Some("0") {
                err(
                    &mut out,
                    "MOTION",
                    format!(
                        "opacity freeze-in at {}s without base opacity=\"0\" on <{}>",
                        g(begin),
                        local(&t.els[parent].tag)
                    ),
                );
            }
        }
        // discrete instants on the grid (typing bursts excepted: cadence is the point)
        if (calc == "discrete" || is_loop) && !typed {
            if !on_grid(begin) {
                err(
                    &mut out,
                    "MOTION",
                    format!("{tag} {attr_name} begins off the grid at {} s", g(begin)),
                );
            }
            match dur {
                Some(d) if calc == "discrete" && d != 0.0 => {
                    let mut kts: Vec<f64> = Vec::new();
                    for k in get("keyTimes").unwrap_or("").split(';') {
                        if !pyv::strip(k).is_empty() {
                            kts.push(pyv::float_of(&Value::from(k)).map_err(crash)?);
                        }
                    }
                    let vals: Vec<&str> = get("values").unwrap_or("").split(';').collect();
                    if kts.is_empty() {
                        let n = (vals.len() as i64 - 1).max(1) as f64;
                        kts = (0..vals.len()).map(|i| i as f64 / n).collect();
                    }
                    for (k, (v0, v1)) in kts[1..].iter().zip(vals.iter().zip(&vals[1..])) {
                        if v0 == v1 {
                            continue;
                        }
                        let inst = begin + k * d;
                        if !on_grid(inst) {
                            err(
                                &mut out,
                                "MOTION",
                                format!(
                                    "discrete instant {} s off the grid ({attr_name}, begin {}, keyTime {})",
                                    fixed(inst, 3),
                                    g(begin),
                                    g(*k)
                                ),
                            );
                        }
                        if is_loop {
                            add(&mut instants, round_n(pymod96(inst), 3));
                        }
                    }
                    if is_loop && vals.last() != vals.first() {
                        add(&mut instants, round_n(pymod96(begin + d), 3));
                    }
                }
                _ if is_loop && calc != "discrete" => add(&mut instants, f64::INFINITY),
                _ => {}
            }
        }
    }

    let sheet = sheet_of(name);
    if let (Some((indef, repaints)), false) = (budget(sheet), frozen) {
        if loops > indef {
            err(
                &mut out,
                "MOTION-BUDGET",
                format!("{loops} indefinite animations, budget {indef} for {sheet}"),
            );
        }
        if let Some(rp) = repaints {
            let rps = pyv::float_repr(rp);
            if instants.contains(&f64::INFINITY) {
                err(
                    &mut out,
                    "MOTION-BUDGET",
                    format!("continuous loop on {sheet}: budget is {rps} repaints/s discrete"),
                );
            } else {
                let rate = instants.len() as f64 / 96.0;
                if rate > rp + 1e-9 {
                    err(
                        &mut out,
                        "MOTION-BUDGET",
                        format!(
                            "≈{} repaints/s after the opening, budget {rps} for {sheet}",
                            fixed(rate, 2)
                        ),
                    );
                }
            }
        }
    }
    Ok(out)
}

/// `_report_from(ctx)`: the report dict, or the first readable candidate file when the ctx holds none.
fn report_from(ctx: &Ctx) -> Option<Value> {
    if let Some(r @ Value::Object(_)) = &ctx.report {
        return Some(r.clone());
    }
    let cands = [
        ctx.report_path.clone(),
        ctx.root.join("assets").join("build-report.json"),
        ctx.root.join("build-report.json"),
    ];
    let p = cands.iter().find(|p| p.exists())?;
    let t = super::read_text_universal(p).ok()?;
    serde_json::from_str(&t).ok()
}

fn attr_err(v: &Value, attr: &str) -> String {
    crash(PyErr::other(format!(
        "AttributeError: '{}' object has no attribute '{attr}'",
        pyv::type_name(v)
    )))
}

/// The name a file's findings carry: repo-relative when under the root (Python's string prefix test).
fn label(path: &Path, root: &Path) -> String {
    let p = path.to_string_lossy().into_owned();
    let r = root.to_string_lossy();
    if p.starts_with(r.as_ref()) {
        relpath(path, root).unwrap_or(p)
    } else {
        p
    }
}

pub fn check(ctx: &Ctx) -> CheckResult {
    let mut out: Vec<Finding> = Vec::new();
    if ctx.svgs.is_empty() {
        // `_files_from`: with no sheets in the ctx, whatever *.svg lies in assets/v9, else in assets/
        for base in [ctx.root.join("assets").join("v9"), ctx.root.join("assets")] {
            let mut cands: Vec<String> = match std::fs::read_dir(&base) {
                Ok(rd) => rd
                    .filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|f| f.ends_with(".svg") && !f.starts_with('.'))
                    .map(|f| base.join(f).to_string_lossy().into_owned())
                    .collect(),
                Err(_) => Vec::new(),
            };
            if cands.is_empty() {
                continue;
            }
            cands.sort();
            for p in cands {
                let p = Path::new(&p);
                let text = super::read_text_universal(p).map_err(|e| e.to_string())?;
                out.extend(scan(&text, &label(p, &ctx.root))?);
            }
            break;
        }
    }
    for (name, path) in &ctx.svgs {
        let text = ctx.svg_text(name)?;
        out.extend(scan(&text, &label(path, &ctx.root))?);
    }
    let Some(rep) = report_from(ctx) else {
        return Ok(out);
    };
    if !pyv::truthy(&rep) {
        return Ok(out);
    }
    let Value::Object(ro) = &rep else {
        return Err(attr_err(&rep, "get"));
    };
    let mut motion: Vec<(String, Value)> = Vec::new();
    let top = ro.get("motion").unwrap_or(&Value::Null);
    if pyv::truthy(top) {
        let Value::Object(o) = top else {
            return Err(attr_err(top, "items"));
        };
        motion = o.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    } else {
        let sheets = pyv::or(ro.get("sheets").unwrap_or(&Value::Null), &Value::Null);
        if pyv::truthy(sheets) {
            let Value::Object(o) = sheets else {
                return Err(attr_err(sheets, "items"));
            };
            for (k, v) in o {
                if let Value::Object(vo) = v
                    && let Some(m) = vo.get("motion").filter(|m| pyv::truthy(m))
                {
                    motion.push((k.clone(), m.clone()));
                }
            }
        }
    }
    let empty = Value::Object(Default::default());
    for (sheet, m) in &motion {
        let m = pyv::or(m, &empty);
        let viol = pyv::sget(m, "violations").map_err(crash)?;
        for v in pyv::as_seq(pyv::or(viol, &Value::Array(vec![]))).map_err(crash)? {
            out.push(
                fail(
                    "MOTION-REPORT",
                    format!("Timeline violation: {}", pyv::to_str(&v)),
                )
                .at(format!("build-report:{sheet}")),
            );
        }
        let cls = pyv::sget(m, "class").map_err(crash)?;
        if cls == &Value::from("ambient") && !sheet.starts_with("footer") {
            out.push(
                fail("MOTION-REPORT", "ambient class on a non-footer sheet")
                    .at(format!("build-report:{sheet}")),
            );
        }
    }
    Ok(out)
}
