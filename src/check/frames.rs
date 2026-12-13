//! frames: the still-frame gate and the silhouette test (render tier), ported from `scripts/checks/frames.py`.
//!
//! The rendering itself stays in `scripts/render.mjs` (Playwright, Node): this plug-in runs it exactly as the
//! Python does and judges its JSON.

use super::{CheckResult, Ctx, Finding, error, fail, info, warn};
use crate::pyfmt::{fixed, round_n};
use crate::pyv::{float_of, float_repr, get, to_str, truthy};
use regex::Regex;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

/// BASE_T = [0, 0.5, 24, 48, 72, 95, 600]: (value, is a Python int).
const BASE_T: [(f64, bool); 7] = [
    (0.0, true),
    (0.5, false),
    (24.0, true),
    (48.0, true),
    (72.0, true),
    (95.0, true),
    (600.0, true),
];

static STILL_ANIM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<(animate|animateTransform|animateMotion|set)\b").unwrap());
static ANIM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<(animate|animateTransform|set)\b").unwrap());

fn events(sheet: &str) -> &'static [(f64, bool)] {
    match sheet {
        "hero" => &[(4.1, false), (28.1, false)],
        "approaches" => &[(28.1, false), (42.1, false)],
        "log" => &[(44.5, false), (48.0, true)],
        "footer" => &[(40.5, false), (64.1, false), (84.5, false)],
        _ => &[],
    }
}

/// `str()` of a Python int or float.
fn show((v, is_int): (f64, bool)) -> String {
    if is_int {
        format!("{}", v as i64)
    } else {
        float_repr(v)
    }
}

/// `subprocess.run(["node", *args], cwd=cwd, capture_output=True, text=True)`
pub(crate) fn node(args: &[String], cwd: &Path) -> Result<(i32, String, String), String> {
    let o = Command::new("node")
        .args(args)
        .current_dir(cwd)
        .output()
        .map_err(|e| format!("FileNotFoundError: {e}"))?;
    Ok((
        o.status.code().unwrap_or(-1),
        // text=True: universal newlines
        super::universal_newlines(&String::from_utf8_lossy(&o.stdout)),
        super::universal_newlines(&String::from_utf8_lossy(&o.stderr)),
    ))
}

/// `s.strip()[-n:]`
pub(crate) fn tail_chars(s: &str, n: usize) -> String {
    let c: Vec<char> = s.trim().chars().collect();
    c[c.len().saturating_sub(n)..].iter().collect()
}

pub(crate) fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn num(v: &Value) -> Result<f64, String> {
    float_of(v).map_err(|e| e.to_string())
}

/// `d[key]`: KeyError when missing.
fn key<'a>(v: &'a Value, k: &str) -> Result<&'a Value, String> {
    v.get(k).ok_or_else(|| format!("KeyError: '{k}'"))
}

pub fn check(ctx: &Ctx) -> CheckResult {
    let mut out: Vec<Finding> = Vec::new();
    let root = &ctx.root;
    let render = root.join("scripts").join("render.mjs");
    if !render.exists() {
        return Ok(vec![error("FRAMES-TOOL", "scripts/render.mjs missing")]);
    }
    let empty = Value::Object(Default::default());
    let report = ctx
        .report
        .as_ref()
        .filter(|r| truthy(r))
        .map(|r| get(r, "sheets"))
        .unwrap_or(&empty);
    let out_dir: PathBuf = root.join("out").join("check").join("frames");
    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let mut names = ctx.svg_names();
    names.sort();
    for name in &names {
        let (sheet, ed) = Ctx::split(name);
        if ed != "day" {
            continue;
        }
        let path = ctx.svg_path(name).unwrap().to_path_buf();
        let still_name = format!("{sheet}-still-day");
        let Some(still) = ctx.svg_path(&still_name).map(Path::to_path_buf) else {
            out.push(
                warn("FRAMES-NO-STILL", "no still edition to compare against").at(name.as_str()),
            );
            continue;
        };
        if STILL_ANIM.is_match(&ctx.svg_text(&still_name)?) {
            out.push(
                fail(
                    "FRAMES-STILL-ANIM",
                    "still edition contains animation elements",
                )
                .at(still_name.as_str()),
            );
        }
        let motion = get(get(report, name), "motion");
        let opening_v = get(motion, "opening_end_s");
        let opening = if truthy(opening_v) {
            num(opening_v)?
        } else {
            0.0
        };
        let frozen = !ANIM.is_match(&ctx.svg_text(name)?);
        // sorted(set(BASE_T + EVENTS.get(sheet, []) + ([round(opening + 0.1, 2)] if opening else [])))
        let mut cand: Vec<(f64, bool)> = BASE_T.to_vec();
        cand.extend_from_slice(events(sheet));
        if opening != 0.0 {
            cand.push((round_n(opening + 0.1, 2), false));
        }
        let mut times: Vec<(f64, bool)> = Vec::new();
        for c in cand {
            if !times.iter().any(|t| t.0 == c.0) {
                times.push(c);
            }
        }
        times.sort_by(|a, b| a.0.total_cmp(&b.0));
        if frozen {
            times = vec![(0.0, true), (95.0, true)];
        }
        let sheet_dir = out_dir.join(sheet);
        std::fs::create_dir_all(&sheet_dir).map_err(|e| e.to_string())?;
        let js = sheet_dir.join("frames.json");
        let args = vec![
            path_str(&render),
            "frames".into(),
            path_str(&path),
            path_str(&sheet_dir),
            times.iter().map(|t| show(*t)).collect::<Vec<_>>().join(","),
            "--still".into(),
            path_str(&still),
            "--strip".into(),
            path_str(&sheet_dir.join("strip.png")),
            "--json".into(),
            path_str(&js),
        ];
        let (rc, _so, se) = node(&args, root)?;
        if rc != 0 || !js.exists() {
            out.push(
                error(
                    "FRAMES-RENDER",
                    format!("render.mjs failed: {}", tail_chars(&se, 300)),
                )
                .at(name.as_str()),
            );
            continue;
        }
        let text = std::fs::read_to_string(&js).map_err(|e| e.to_string())?;
        let rows: Value =
            serde_json::from_str(&text).map_err(|e| format!("JSONDecodeError: {e}"))?;
        let rows = match rows {
            Value::Object(ref m) if m.contains_key("frames") => m["frames"].clone(),
            r => r,
        };
        let Value::Array(rows) = rows else {
            return Err("AttributeError: frames.json rows are not a list of objects".into());
        };
        let mut worst = 1.0f64;
        for r in &rows {
            if !r.is_object() {
                return Err("AttributeError: a frames.json row is not an object".into());
            }
            let t = num(r.get("t").unwrap_or(&Value::from(0)))?;
            let cov = get(r, "coverage");
            if cov.is_null() {
                continue;
            }
            let cov = num(cov)?;
            worst = worst.min(cov);
            let mut floor = (0.95, false);
            if sheet == "hero" && t < 4.1 {
                if t < 0.0 {
                    return Err("ValueError: max() iterable argument is empty".into());
                }
                floor = (if t >= 2.0 { 0.7 } else { 0.6 }, false);
            }
            if cov < floor.0 {
                out.push(
                    fail(
                        "FRAMES-COVERAGE",
                        format!(
                            "t={}s ink coverage {} < {}",
                            float_repr(t),
                            fixed(cov, 3),
                            show(floor)
                        ),
                    )
                    .at(name.as_str()),
                );
            }
            if t < opening {
                continue;
            }
            let cf = get(r, "changedFrac");
            if !cf.is_null() {
                let cf = num(cf)?;
                if cf > 0.015 {
                    let moving = (sheet == "hero" && (4.0..=28.5).contains(&t))
                        || (sheet == "footer" && (40.0..=64.5).contains(&t))
                        || (sheet == "approaches" && (28.0..=42.5).contains(&t))
                        || (sheet == "log" && (44.0..=48.5).contains(&t));
                    if !moving {
                        out.push(
                            fail(
                                "FRAMES-CHANGED",
                                format!(
                                    "t={}s differs from the still by {} % > 1.5 %",
                                    float_repr(t),
                                    fixed(100.0 * cf, 2)
                                ),
                            )
                            .at(name.as_str()),
                        );
                    }
                }
            }
            if truthy(get(r, "blankLedger")) {
                let e = num(r.get("emptiedCellFrac").unwrap_or(&Value::from(0)))?;
                out.push(
                    fail(
                        "FRAMES-LEDGER",
                        format!(
                            "t={}s empties {} % of the still's inked cells",
                            float_repr(t),
                            fixed(100.0 * e, 0)
                        ),
                    )
                    .at(name.as_str()),
                );
            }
            if sheet == "footer" && num(r.get("inkFrac").unwrap_or(&Value::from(1)))? < 0.002 {
                out.push(
                    fail(
                        "FRAMES-EMPTY",
                        format!("t={}s footer frame is blank", float_repr(t)),
                    )
                    .at(name.as_str()),
                );
            }
        }
        out.push(
            info(
                "FRAMES",
                format!(
                    "{} frames · worst coverage {} · {}/strip.png",
                    rows.len(),
                    fixed(worst, 3),
                    path_str(&sheet_dir)
                ),
            )
            .at(name.as_str()),
        );
    }
    // the six desk stills: a phone still never shares a page with a desk sheet (v9.1)
    let stills: Vec<String> = names
        .iter()
        .filter(|n| n.ends_with("-still-day") && !n.contains("phone"))
        .map(|n| path_str(ctx.svg_path(n).unwrap()))
        .collect();
    if stills.len() >= 2 {
        let mut args = vec![path_str(&render), "silhouette".into()];
        args.extend(stills);
        args.push("--out".into());
        args.push(path_str(&out_dir.join("silhouette")));
        let (_rc, so, se) = node(&args, root)?;
        let res: Option<Value> = so
            .find('{')
            .and_then(|i| serde_json::from_str::<Value>(&so[i..]).ok());
        match res {
            None => out.push(error(
                "FRAMES-SILHOUETTE",
                format!("silhouette run failed: {}", tail_chars(&se, 200)),
            )),
            Some(res) => {
                for p in crate::pyv::list(get(&res, "pairs")) {
                    if !truthy(get(p, "pass")) {
                        out.push(fail(
                            "FRAMES-SILHOUETTE",
                            format!(
                                "{} and {} look alike at 128 px (L1 {} < 0.25)",
                                to_str(key(p, "a")?),
                                to_str(key(p, "b")?),
                                to_str(key(p, "l1")?)
                            ),
                        ));
                    }
                }
                out.push(info(
                    "FRAMES-SILHOUETTE",
                    format!("min pairwise L1 {}", to_str(get(&res, "minL1"))),
                ));
            }
        }
    }
    Ok(out)
}
