//! perf: the repaint budget (perf tier), ported from `scripts/checks/perf.py`.
//!
//! The measuring stays in `scripts/perf_check.js` (Playwright, Node): this plug-in runs it as the Python does,
//! judges its rows and writes them to `out/check/perf.json`.

use super::frames::{node, path_str};
use super::{CheckResult, Ctx, Finding, error, fail, info, warn};
use crate::pyv::{get, list, to_str, truthy};
use serde_json::Value;

const SECONDS: u32 = 8;

/// A perf_check.js run: (warm-up seconds, extra flags).
type Group = (i64, Vec<&'static str>);

fn warm_of(sheet: &str) -> i64 {
    match sheet {
        "hero" => 30,
        "approaches" => 44,
        "log" => 50,
        "footer" => 66,
        _ => 2,
    }
}

/// `os.path.basename`, which on Windows splits on both separators.
fn basename(s: &str) -> &str {
    let seps: &[char] = if cfg!(windows) { &['/', '\\'] } else { &['/'] };
    s.rsplit(seps).next().unwrap_or(s)
}

/// `_run(root, files, warm, extra)`: the rows, or None and the tail of stderr (else stdout).
fn run(
    ctx: &Ctx,
    files: &[String],
    warm: i64,
    extra: &[&str],
) -> Result<(Option<Value>, String), String> {
    let mut args = vec![path_str(&ctx.root.join("scripts").join("perf_check.js"))];
    args.extend(files.iter().cloned());
    args.push(format!("--warm={warm}"));
    args.push(format!("--seconds={SECONDS}"));
    args.push("--json".into());
    args.push("--no-fail".into());
    args.extend(extra.iter().map(|s| s.to_string()));
    let (_rc, so, se) = node(&args, &ctx.root)?;
    if let Some(v) = so
        .find('[')
        .and_then(|i| serde_json::from_str::<Value>(&so[i..]).ok())
    {
        return Ok((Some(v), se));
    }
    let src = if se.is_empty() { &so } else { &se };
    let c: Vec<char> = src.chars().collect();
    Ok((None, c[c.len().saturating_sub(400)..].iter().collect()))
}

pub fn check(ctx: &Ctx) -> CheckResult {
    let mut out: Vec<Finding> = Vec::new();
    if !ctx.root.join("scripts").join("perf_check.js").exists() {
        return Ok(vec![error("PERF-TOOL", "scripts/perf_check.js missing")]);
    }
    let mut rows_all: Vec<Value> = Vec::new();
    // dict insertion order of (warm, extra) -> files
    let mut groups: Vec<(Group, Vec<String>)> = Vec::new();
    let mut add = |key: (i64, Vec<&'static str>), file: String| {
        if let Some(g) = groups.iter_mut().find(|(k, _)| *k == key) {
            g.1.push(file);
        } else {
            groups.push((key, vec![file]));
        }
    };
    let full = ctx.release || ctx.dev;
    let mut names = ctx.svg_names();
    names.sort();
    for name in &names {
        let (sheet, ed) = Ctx::split(name);
        let path = path_str(ctx.svg_path(name).unwrap());
        if ed == "day" || (ed == "night" && full) {
            add((warm_of(sheet), vec![]), path);
        } else if name == "hero-phone-day" {
            add((6, vec!["--width=360", "--dpr=3"]), path);
        } else if name == "hero-still-day" {
            add((2, vec![]), path);
        }
    }
    for (nm, warm) in [("hero-day", 8), ("footer-day", 45)] {
        if let Some(p) = ctx.svg_path(nm) {
            add((warm, vec!["--class=moving"]), path_str(p));
        }
    }
    for ((warm, extra), files) in &groups {
        let (rows, err) = run(ctx, files, *warm, extra)?;
        let Some(rows) = rows else {
            out.push(error("PERF-RUN", format!("perf_check.js failed: {err}")));
            continue;
        };
        let Value::Array(rows) = rows else {
            return Err("TypeError: perf_check.js rows are not a list".into());
        };
        for r in rows {
            if !r.is_object() {
                return Err("AttributeError: a perf_check.js row is not an object".into());
            }
            let file = to_str(r.get("file").unwrap_or(&Value::from("")));
            let base = basename(&file);
            let name = base.strip_suffix(".svg").unwrap_or(base).to_string();
            let verdict = get(&r, "verdict");
            let ok = match r.get("pass") {
                Some(v) => truthy(v),
                None => verdict.get("pass").map(truthy).unwrap_or(true),
            };
            let reasons = if truthy(get(&r, "reasons")) {
                get(&r, "reasons")
            } else {
                get(verdict, "reasons")
            };
            let reasons: Vec<String> = list(reasons).iter().map(to_str).collect();
            let summary = format!(
                "{}/s · {} ms/frame · cpu {} % (warm {warm}s)",
                to_str(get(&r, "repaintsPerS")),
                to_str(get(&r, "msPerFrame")),
                to_str(get(&r, "cpuPct"))
            );
            let moving = extra.contains(&"--class=moving");
            if !ok && moving {
                out.push(
                    warn("PERF-MOVING", format!("{summary}: {}", reasons.join("; "))).at(name),
                );
            } else if !ok {
                out.push(
                    fail("PERF-BUDGET", format!("{summary}: {}", reasons.join("; "))).at(name),
                );
            } else {
                out.push(info("PERF", summary).at(name));
            }
            rows_all.push(r);
        }
    }
    let qa = ctx.root.join("out").join("check");
    std::fs::create_dir_all(&qa).map_err(|e| e.to_string())?;
    let mut text = crate::pyjson::dumps_ascii(&Value::Array(rows_all), 1);
    if cfg!(windows) {
        text = text.replace('\n', "\r\n"); // text mode
    }
    std::fs::write(qa.join("perf.json"), text).map_err(|e| e.to_string())?;
    Ok(out)
}
