//! `bsr check` against the original Python gate (`tests/golden/gen_check_golden.py`): on a root laid out from the
//! committed fixtures, the fast tier's printed findings, verdict and exit code must equal Python's.
//!
//! `data` and `expiry` are left out (they judge against today's date); tests/golden/check_parity.sh covers them,
//! and every plug-in's failure paths, side by side with Python. Timings become "N ms" and path separators "/".

use bsr::build_assets::{self, Args};
use bsr::check::{self, Opts};
use std::path::{Path, PathBuf};

const PLUGINS: &str =
    "alt,bounds,contrast,flash,legend,log,motion,position,readme,size,strings,type,xml";

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let ty = e.file_type().unwrap();
        if ty.is_dir() && e.file_name() != "__pycache__" {
            copy_tree(&e.path(), &to.join(e.file_name()));
        } else if ty.is_file() {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

/// Text inputs with LF line ends, as the workflow's Linux checkout has them.
fn copy_lf(from: &Path, to: &Path) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    let text = std::fs::read_to_string(from).unwrap().replace("\r\n", "\n");
    std::fs::write(to, text).unwrap();
}

fn normalise(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\\', "/")
        .split('\n')
        .map(|line| match line.rfind(" finding(s)") {
            Some(i) if line.starts_with("-- ") && line.ends_with(" ms") => {
                format!("{} N ms", &line[..i + " finding(s)".len()])
            }
            _ => line.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn fast_tier_matches_python() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let fx = repo.join("tests").join("fixtures");
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("check-golden");
    let _ = std::fs::remove_dir_all(&root);
    copy_lf(&repo.join("chart.toml"), &root.join("chart.toml"));
    copy_lf(&fx.join("README.md"), &root.join("README.md"));
    copy_lf(
        &fx.join("stats.json"),
        &root.join("assets").join("stats.json"),
    );
    copy_lf(&fx.join("log.json"), &root.join("assets").join("log.json"));
    copy_tree(&repo.join("scripts"), &root.join("scripts"));

    // SAFETY: this is the only test in this binary that reads these variables.
    unsafe {
        std::env::remove_var("SOURCE_DATE_EPOCH");
        std::env::remove_var("MOTION");
    }
    let args = Args {
        editions: None,
        no_sounding: false,
        sheets: None,
        out: root.join("assets").join("v9"),
        report: root.join("assets").join("build-report.json"),
        cfg: root.join("chart.toml"),
        stats: root.join("assets").join("stats.json"),
        quiet: true,
        heartbeat: true,
    };
    assert_eq!(build_assets::run(&root, &args).expect("build failed"), 0);

    let opts = Opts {
        ci: false,
        release: false,
        dev: true,
        only: Some(check::split_list(PLUGINS)),
        tiers: Some(vec!["fast".into()]),
        out_dir: None,
        report: None,
        quiet: false,
        summary: None,
    };
    let mut out: Vec<u8> = Vec::new();
    let code = check::run(&root, &opts, &mut out).expect("check failed to run");
    let ours = format!(
        "exit {code}\n{}",
        normalise(&String::from_utf8(out).unwrap())
    );
    let golden = std::fs::read_to_string(
        repo.join("tests")
            .join("golden")
            .join("check")
            .join("fast.txt"),
    )
    .unwrap()
    .replace("\r\n", "\n");
    if ours != golden {
        let diff = similar::TextDiff::from_lines(&golden, &ours);
        panic!(
            "bsr check differs from check.py:\n{}",
            diff.unified_diff().context_radius(2)
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}
