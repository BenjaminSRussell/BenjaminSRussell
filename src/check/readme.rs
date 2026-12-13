//! Port of scripts/checks/readme.py: README.md structure (picture blocks, `<details>`, the license block)
//! and render_readme staleness (the committed README is what `bsr readme` would write).

use super::pytext::{re, splitlines};
use super::{CheckResult, Ctx, Finding, fail, warn};
use crate::readme::{self, Env};
use regex::Regex;
use serde_json::Value;
use std::path::Path;
use std::sync::LazyLock;

const REQUIRED: [&str; 1] = ["hero"];
static PICTURE_MARK: LazyLock<Regex> =
    LazyLock::new(|| re(r"<!--\s*picture:([\w-]+):(?:start|end)\b"));
static LICENSE: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?s)<!--\s*license:start\b[^>]*-->(.*?)<!--\s*license:end\s*-->"));

/// `page_sheets(text)`: the hero, then every other sheet with a picture marker, in order.
pub fn page_sheets(text: &str) -> Vec<String> {
    let mut out: Vec<String> = REQUIRED.iter().map(|s| s.to_string()).collect();
    for c in PICTURE_MARK.captures_iter(text) {
        let s = &c[1];
        if !out.iter().any(|x| x == s) {
            out.push(s.to_string());
        }
    }
    out
}

/// `str(exc)` for a failure of `render_readme.load()` or `main()`.
fn exc_text(msg: &str) -> String {
    // the Rust port prefixes some messages with the exception type, which str(exc) leaves out
    if let Some(i) = msg.find(": ") {
        let head = &msg[..i];
        if head.ends_with("Error") && head.bytes().all(|c| c.is_ascii_alphanumeric()) {
            return msg[i + 2..].to_string();
        }
    }
    msg.to_string()
}

fn not_found(path: &Path) -> String {
    format!(
        "[Errno 2] No such file or directory: {}",
        crate::pyv::repr(&Value::from(path.to_string_lossy().as_ref()))
    )
}

/// `render_readme.load()`: chart.toml and assets/stats.json from the repository root.
fn load(root: &Path) -> Result<(Value, Value), String> {
    let cfg_path = root.join("chart.toml");
    let stats_path = root.join("assets").join("stats.json");
    let cfg_text = std::fs::read(&cfg_path).map_err(|_| not_found(&cfg_path))?;
    let cfg_text = String::from_utf8(cfg_text).map_err(|e| e.to_string())?;
    let cfg: toml::Value = toml::from_str(&cfg_text).map_err(|e| e.to_string())?;
    let cfg = serde_json::to_value(cfg).map_err(|e| e.to_string())?;
    let stats_text = super::read_text_universal(&stats_path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            not_found(&stats_path)
        } else {
            e.to_string()
        }
    })?;
    let stats: Value = serde_json::from_str(&stats_text).map_err(|e| e.to_string())?;
    Ok((cfg, stats))
}

fn stale(ctx: &Ctx, text: &str) -> Result<bool, String> {
    let (cfg, stats) = load(&ctx.root)?;
    let env = Env {
        root: &ctx.root,
        repo_root: &ctx.root,
    };
    let mut warnings = Vec::new();
    let rendered =
        readme::render(text, &cfg, &stats, &env, true, &mut warnings).map_err(|e| e.to_string())?;
    Ok(rendered != text)
}

pub fn check(ctx: &Ctx) -> CheckResult {
    let mut out: Vec<Finding> = Vec::new();
    let text = ctx.readme.as_str();
    if text.is_empty() {
        return Ok(vec![warn("README-MISSING", "README.md not found")]);
    }
    for sheet in page_sheets(text) {
        let q = regex::escape(&sheet);
        let starts = re(&format!(r"<!--\s*picture:{q}:start\b"))
            .find_iter(text)
            .count();
        let ends = re(&format!(r"<!--\s*picture:{q}:end\s*-->"))
            .find_iter(text)
            .count();
        if starts != 1 || ends != 1 {
            out.push(
                fail(
                    "README-PICTURE",
                    format!("picture:{sheet} has {starts} start / {ends} end markers (want 1/1)"),
                )
                .at("README.md"),
            );
            continue;
        }
        let block = re(&format!(
            r"(?s)<!--\s*picture:{q}:start\b[^>]*-->(.*?)<!--\s*picture:{q}:end\s*-->"
        ));
        let body = block
            .captures(text)
            .map(|c| c.get(1).unwrap().as_str())
            .unwrap_or("");
        if body.matches("<picture>").count() != 1 || body.matches("</picture>").count() != 1 {
            out.push(
                fail(
                    "README-PICTURE",
                    format!("picture:{sheet} block does not hold exactly one <picture>"),
                )
                .at("README.md"),
            );
        }
        if !body.contains(&format!("{sheet}-day.svg")) {
            out.push(
                fail(
                    "README-PICTURE",
                    format!("picture:{sheet} block does not reference {sheet}-day.svg"),
                )
                .at("README.md"),
            );
        }
    }
    let mut depth: i64 = 0;
    for (i, ln) in splitlines(text).into_iter().enumerate() {
        let i = i + 1;
        depth += ln.matches("<details>").count() as i64 - ln.matches("</details>").count() as i64;
        if depth < 0 {
            out.push(
                fail(
                    "README-DETAILS",
                    format!("</details> without <details> at line {i}"),
                )
                .at("README.md"),
            );
            depth = 0;
        }
        if ln.contains("picture:") && ln.contains(":start") && depth > 0 {
            out.push(
                fail(
                    "README-PICTURE-FOLDED",
                    format!("a picture block opens inside <details> at line {i}"),
                )
                .at("README.md"),
            );
        }
    }
    if depth != 0 {
        out.push(fail("README-DETAILS", format!("<details> left open ({depth})")).at("README.md"));
    }
    if ["LICENSE", "LICENSE-ASSETS.md"]
        .iter()
        .all(|f| ctx.root.join(f).exists())
    {
        let ok = LICENSE
            .captures(text)
            .is_some_and(|c| c[1].contains("License"));
        if !ok {
            out.push(
                fail(
                    "README-LICENSE",
                    "LICENSE files exist but the License bullet is not rendered",
                )
                .at("README.md"),
            );
        }
    }
    match stale(ctx, text) {
        Ok(false) => {}
        Ok(true) => out.push(
            fail(
                "README-STALE",
                "README.md differs from what render_readme.py would write; run it",
            )
            .at("README.md"),
        ),
        Err(e) => out.push(
            warn(
                "README-RENDER",
                format!(
                    "could not re-render README for the staleness check: {}",
                    exc_text(&e)
                ),
            )
            .at("README.md"),
        ),
    }
    Ok(out)
}
