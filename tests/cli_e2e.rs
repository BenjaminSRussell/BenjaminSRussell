//! The real `bsr` binary on real files: check, write, idempotence, line endings, failures.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn bsr(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_bsr"))
        .args(args)
        .current_dir(root())
        .output()
        .unwrap()
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bsr-e2e-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The license block prints only when LICENSE, LICENSE-ASSETS.md and chart.toml sit beside the README.
fn with_license_files(d: &Path) {
    for f in ["LICENSE", "LICENSE-ASSETS.md", "chart.toml"] {
        std::fs::copy(root().join(f), d.join(f)).unwrap();
    }
}

fn text(o: &[u8]) -> String {
    String::from_utf8_lossy(o).into_owned()
}

#[test]
fn check_passes_on_the_committed_readme() {
    let o = bsr(&["readme", "--check"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert_eq!(text(&o.stdout).trim(), "README.md is current");
}

#[test]
fn stdout_is_the_committed_readme() {
    let o = bsr(&["readme", "--stdout"]);
    let committed = std::fs::read_to_string(root().join("README.md"))
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(text(&o.stdout), committed);
}

#[test]
fn a_stale_readme_fails_check_with_a_diff_and_write_fixes_it() {
    let d = tmp("stale");
    with_license_files(&d);
    let readme = d.join("README.md");
    let committed = std::fs::read_to_string(root().join("README.md"))
        .unwrap()
        .replace("\r\n", "\n");
    let stale = committed.replace(
        "<!-- n:edition_version -->0.1.3<!-- /n -->",
        "<!-- n:edition_version -->0.0.1<!-- /n -->",
    );
    assert_ne!(stale, committed);
    std::fs::write(&readme, &stale).unwrap();
    let r = readme.to_str().unwrap();

    let o = bsr(&["readme", "--readme", r, "--check"]);
    assert_eq!(o.status.code(), Some(1));
    let out = text(&o.stdout);
    let minus: Vec<&str> = out
        .lines()
        .filter(|l| l.starts_with('-') && !l.starts_with("---"))
        .collect();
    let plus: Vec<&str> = out
        .lines()
        .filter(|l| l.starts_with('+') && !l.starts_with("+++"))
        .collect();
    assert!(
        minus.len() == 1 && minus[0].contains("n:edition_version -->0.0.1"),
        "{out}"
    );
    assert!(
        plus.len() == 1 && plus[0].contains("n:edition_version -->0.1.3"),
        "{out}"
    );

    let o = bsr(&["readme", "--readme", r]);
    assert_eq!(o.status.code(), Some(0));
    assert!(text(&o.stdout).starts_with("wrote "), "{}", text(&o.stdout));
    assert_eq!(std::fs::read_to_string(&readme).unwrap(), committed);

    let o = bsr(&["readme", "--readme", r]);
    assert_eq!(text(&o.stdout).trim(), "README.md is current", "idempotent");
}

#[test]
fn crlf_files_keep_their_line_endings() {
    let d = tmp("crlf");
    with_license_files(&d);
    let readme = d.join("README.md");
    let committed = std::fs::read_to_string(root().join("README.md"))
        .unwrap()
        .replace("\r\n", "\n");
    let stale = committed.replace("0.1.3", "9.9.9").replace('\n', "\r\n");
    std::fs::write(&readme, &stale).unwrap();
    let o = bsr(&["readme", "--readme", readme.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let after = std::fs::read(&readme).unwrap();
    let s = String::from_utf8(after).unwrap();
    assert!(
        s.contains("\r\n") && !s.replace("\r\n", "").contains('\n'),
        "all line endings stay CRLF"
    );
    assert_eq!(s.replace("\r\n", "\n"), committed);
}

#[test]
fn warnings_go_to_stderr_and_do_not_fail() {
    let d = tmp("warn");
    let readme = d.join("README.md");
    std::fs::write(&readme, "<!-- n:no_such_figure -->x<!-- /n -->\n").unwrap();
    let o = bsr(&["readme", "--readme", readme.to_str().unwrap(), "--stdout"]);
    assert_eq!(o.status.code(), Some(0));
    assert!(
        text(&o.stderr).contains("WARNING: inline marker n:no_such_figure has no figure"),
        "{}",
        text(&o.stderr)
    );
}

#[test]
fn missing_inputs_exit_2() {
    assert_eq!(
        bsr(&["readme", "--readme", "does-not-exist.md"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        bsr(&["readme", "--stats", "nope.json"]).status.code(),
        Some(2)
    );
    assert_eq!(
        bsr(&["readme", "--cfg", "nope.toml"]).status.code(),
        Some(2)
    );
}

#[test]
fn a_changed_stat_flows_into_the_page() {
    let d = tmp("stat");
    let stats_text = std::fs::read_to_string(root().join("assets/stats.json")).unwrap();
    let mut stats: serde_json::Value = serde_json::from_str(&stats_text).unwrap();
    stats["repo_count"] = serde_json::json!(31);
    let stats_path = d.join("stats.json");
    std::fs::write(&stats_path, serde_json::to_string(&stats).unwrap()).unwrap();
    let o = bsr(&[
        "readme",
        "--stats",
        stats_path.to_str().unwrap(),
        "--stdout",
    ]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let out = text(&o.stdout);
    assert!(
        out.contains("Ben Russell's 31 repositories by week"),
        "hero alt follows the stat"
    );
    assert!(
        out.contains("clones of 31 public repositories"),
        "provenance line follows the stat"
    );
}
