//! `bsr charts` against the original Python build (`tests/golden/gen_charts_golden.py`): on the committed fixture
//! (tests/fixtures/stats.json) every edition of each ported sheet (the hero: `golden/charts`; `_blank`:
//! `golden/charts_blank`; `instruments`: `golden/charts_instruments`; `log`: `golden/charts_log*`, with
//! assets/log.json; `footer`: `golden/charts_footer`; `soundings`:
//! `golden/charts_soundings`) and the build report must be byte-identical to
//! Python's.
//!
//! The run happens in a scratch root (chart.toml, the fonts and the fixture copied in), laid out like the repository,
//! so the report's repo-relative paths are the same as in the golden. Those two path fields use the OS separator
//! (Python's os.path.relpath does too); they are compared with "/" on every OS.

use bsr::build_assets::{self, Args};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_file() {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

fn normalise_report(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            let s = line.trim_start();
            if s.starts_with("\"svg\": ") || s.starts_with("\"stats\": ") {
                line.replace("\\\\", "/")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Copy a text input with LF line ends, as the workflow's Linux checkout has it: a CRLF checkout would change
/// the stats' sha256, which the sheets and the report print.
fn copy_lf(from: &Path, to: &Path) {
    let data = std::fs::read(from).unwrap();
    let text = String::from_utf8(data).unwrap().replace("\r\n", "\n");
    std::fs::write(to, text).unwrap();
}

/// Goldens may be checked out with CRLF (core.autocrlf); the build writes LF.
fn read_golden(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap().replace("\r\n", "\n")
}

/// Build `sheets` (None: the default build) on the fixture in a scratch root and compare every file and the
/// report with the Python goldens in `tests/golden/<folder>/` (which must hold `n` sheet-editions).
fn assert_matches_python(folder: &str, sheets: Option<Vec<String>>, n: usize) {
    assert_matches_python_with(folder, sheets, n, false, true);
}

/// [`assert_matches_python`] with the run's `--no-sounding` and `--heartbeat`/`--no-heartbeat` flags.
fn assert_matches_python_with(
    folder: &str,
    sheets: Option<Vec<String>>,
    n: usize,
    no_sounding: bool,
    heartbeat: bool,
) {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let golden = repo.join("tests").join("golden").join(folder);
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{folder}-golden"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("tests").join("fixtures")).unwrap();
    copy_lf(&repo.join("chart.toml"), &root.join("chart.toml"));
    copy_dir(
        &repo.join("scripts").join("fonts"),
        &root.join("scripts").join("fonts"),
    );
    std::fs::create_dir_all(root.join("assets")).unwrap();
    copy_lf(
        &repo.join("assets").join("log.json"),
        &root.join("assets").join("log.json"),
    );
    let stats = root.join("tests").join("fixtures").join("stats.json");
    copy_lf(
        &repo.join("tests").join("fixtures").join("stats.json"),
        &stats,
    );

    let args = Args {
        editions: None,
        no_sounding,
        sheets,
        out: root.join("assets").join("v9"),
        report: root.join("assets").join("build-report.json"),
        cfg: root.join("chart.toml"),
        stats: stats.clone(),
        quiet: true,
        heartbeat,
    };
    let problems = build_assets::run(&root, &args).expect("build failed");
    assert_eq!(problems, 0, "the fixture builds clean in Python");

    let report_golden = read_golden(&golden.join("build-report.json"));
    let report: serde_json::Value = serde_json::from_str(&report_golden).unwrap();
    let entries = report["sheets"].as_object().unwrap();
    assert_eq!(entries.len(), n);
    let mut built: Vec<String> = std::fs::read_dir(root.join("assets").join("v9"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    built.sort();
    let mut want: Vec<String> = entries.keys().map(|k| format!("{k}.svg")).collect();
    want.sort();
    assert_eq!(built, want, "the files built");
    for (key, entry) in entries {
        let name = format!("{key}.svg");
        let ours = std::fs::read(root.join("assets").join("v9").join(&name)).unwrap();
        // Python's own sha256 of its bytes: byte identity whatever the checkout did to the golden's line endings.
        assert_eq!(
            format!("{:x}", Sha256::digest(&ours)),
            entry["sha256"].as_str().unwrap(),
            "{name}: bytes differ from Python's"
        );
        assert_eq!(
            String::from_utf8(ours).unwrap(),
            read_golden(&golden.join(&name)),
            "{name}"
        );
    }
    let ours = std::fs::read_to_string(root.join("assets").join("build-report.json")).unwrap();
    let ours = normalise_report(&ours);
    if ours != report_golden {
        let diff = similar::TextDiff::from_lines(&report_golden, &ours);
        panic!(
            "{folder}/build-report.json differs from Python's:\n{}",
            diff.unified_diff().context_radius(2)
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// The two builds share one process: clear the variables they read once, before either runs.
fn clear_env() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: called before any build reads them; nothing in this binary sets them.
        unsafe {
            std::env::remove_var("SOURCE_DATE_EPOCH");
            std::env::remove_var("MOTION");
        }
    });
}

#[test]
fn hero_editions_and_report_match_python() {
    clear_env();
    assert_matches_python("charts", None, 8);
}

#[test]
fn blank_editions_and_report_match_python() {
    clear_env();
    assert_matches_python("charts_blank", Some(vec!["_blank".into()]), 6);
}

#[test]
fn instruments_editions_and_report_match_python() {
    clear_env();
    assert_matches_python("charts_instruments", Some(vec!["instruments".into()]), 6);
}

#[test]
fn log_editions_and_report_match_python() {
    clear_env();
    assert_matches_python_with("charts_log", Some(vec!["log".into()]), 6, false, true);
    assert_matches_python_with(
        "charts_log_nosounding",
        Some(vec!["log".into()]),
        6,
        true,
        true,
    );
    assert_matches_python_with(
        "charts_log_noheartbeat",
        Some(vec!["log".into()]),
        6,
        false,
        false,
    );
}

#[test]
fn footer_editions_and_report_match_python() {
    clear_env();
    assert_matches_python("charts_footer", Some(vec!["footer".into()]), 6);
}

#[test]
fn soundings_editions_and_report_match_python() {
    clear_env();
    assert_matches_python("charts_soundings", Some(vec!["soundings".into()]), 6);
}

#[test]
fn approaches_editions_and_report_match_python() {
    clear_env();
    assert_matches_python("charts_approaches", Some(vec!["approaches".into()]), 6);
}
