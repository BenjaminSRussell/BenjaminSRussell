//! Port of scripts/checks/size.py: raw and gzip bytes, element counts and the build report's hashes
//! against tokens.BUDGETS.

use super::{CheckResult, Ctx, Finding, error, fail, warn};
use crate::build_assets::display_path;
use crate::pyv::{to_str, truthy};
use crate::tokens::{ELEMENTS, GZ_KB, PHONE_SVG_KB, SVG_KB};
use serde_json::Value;
use sha2::{Digest, Sha256};

const PAGE_GZ_KB: usize = 250;

/// `BUDGETS["targets_kb"]`: per-sheet (raw KB, gz KB) targets.
fn target_kb(sheet: &str) -> Option<(usize, usize)> {
    Some(match sheet {
        "hero" => (170, 60),
        "approaches" => (245, 75),
        "soundings" => (80, 25),
        "log" => (95, 30),
        "instruments" => (50, 18),
        "footer" => (75, 25),
        _ => return None,
    })
}

fn hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `<[A-Za-z]` occurrences.
fn elements(data: &[u8]) -> usize {
    data.windows(2)
        .filter(|w| w[0] == b'<' && w[1].is_ascii_alphabetic())
        .count()
}

/// Python `==` between a JSON value and an int.
fn eq_int(v: &Value, n: usize) -> bool {
    match v {
        Value::Number(x) => x.as_f64() == Some(n as f64),
        Value::Bool(b) => (*b as usize) == n,
        _ => false,
    }
}

pub fn check(ctx: &Ctx) -> CheckResult {
    let mut out: Vec<Finding> = Vec::new();
    let empty = Value::Object(Default::default());
    let report = ctx.report.as_ref().unwrap_or(&empty);
    let sheets = report.get("sheets").unwrap_or(&empty);
    let mut per_edition_gz: Vec<(String, usize)> = Vec::new();
    for (name, path) in &ctx.svgs {
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let raw = data.len();
        let gz = crate::edition::gz_size(&data);
        let elems = elements(&data);
        let (sheet, ed) = Ctx::split(name);
        let phone = ed.starts_with("phone");
        let n = name.as_str();
        if raw > SVG_KB * 1024 {
            out.push(fail("SIZE-RAW", format!("{} KB raw > {SVG_KB} KB", raw / 1024)).at(n));
        }
        if gz > GZ_KB * 1024 {
            out.push(fail("SIZE-GZ", format!("{} KB gz > {GZ_KB} KB", gz / 1024)).at(n));
        }
        if phone && raw > PHONE_SVG_KB * 1024 {
            out.push(
                fail(
                    "SIZE-PHONE",
                    format!("{} KB raw > phone budget {PHONE_SVG_KB} KB", raw / 1024),
                )
                .at(n),
            );
        }
        if elems > ELEMENTS {
            out.push(fail("SIZE-ELEMENTS", format!("{elems} elements > {ELEMENTS}")).at(n));
        }
        if let Some((t0, t1)) = target_kb(sheet)
            && !phone
            && (raw > t0 * 1024 || gz > t1 * 1024)
        {
            out.push(
                warn(
                    "SIZE-TARGET",
                    format!(
                        "{}/{} KB over the {t0}/{t1} KB target",
                        raw / 1024,
                        gz / 1024
                    ),
                )
                .at(n),
            );
        }
        if !phone {
            match per_edition_gz.iter_mut().find(|(e, _)| e == ed) {
                Some((_, t)) => *t += gz,
                None => per_edition_gz.push((ed.to_string(), gz)),
            }
        }
        match sheets.get(n) {
            None => out.push(fail("REPORT-MISSING", "file is not in build-report.json").at(n)),
            Some(e) => {
                if e.get("sha256").and_then(Value::as_str) != Some(hex(&data).as_str()) {
                    out.push(
                        fail(
                            "REPORT-SHA",
                            "sha256 in build-report.json does not match the file",
                        )
                        .at(n),
                    );
                }
                let bytes = e.get("bytes").unwrap_or(&Value::Null);
                if !eq_int(bytes, raw) {
                    out.push(
                        warn(
                            "REPORT-BYTES",
                            format!("report says {} bytes, file has {raw}", to_str(bytes)),
                        )
                        .at(n),
                    );
                }
            }
        }
    }
    for (ed, total) in &per_edition_gz {
        if *total > PAGE_GZ_KB * 1024 {
            out.push(fail(
                "SIZE-PAGE",
                format!(
                    "the {ed} edition set is {} KB gz > {PAGE_GZ_KB} KB",
                    total / 1024
                ),
            ));
        }
    }
    let on_disk = ctx.sheets();
    if let Some(o) = sheets.as_object() {
        for name in o.keys() {
            if ctx.svg_path(name).is_none()
                && (ctx.svgs.is_empty() || on_disk.iter().any(|s| s == Ctx::sheet_of(name)))
            {
                out.push(
                    fail(
                        "REPORT-ORPHAN",
                        "build-report.json lists a file that is not on disk",
                    )
                    .at(name.as_str()),
                );
            }
        }
    }
    if truthy(report) && ctx.stats.is_some() {
        match std::fs::read(&ctx.stats_path) {
            Ok(data) => {
                let sha = hex(&data);
                if let Some(want) = report.get("stats_sha").filter(|v| truthy(v))
                    && want.as_str() != Some(sha.as_str())
                {
                    out.push(fail(
                        "REPORT-STATS",
                        "report.stats_sha is not the sha256 of assets/stats.json: rebuild",
                    ));
                }
            }
            Err(_) => out.push(error(
                "REPORT-STATS",
                format!("cannot read {}", display_path(&ctx.stats_path, &ctx.root)),
            )),
        }
    }
    Ok(out)
}
