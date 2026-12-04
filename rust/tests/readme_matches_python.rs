//! Integration checks against the committed README and assets/stats.json.
//! The committed README is current under scripts/render_readme.py, so the Rust engine must leave it byte-identical.

use readme_render::render::render;
use std::path::Path;

fn repo_file(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

#[test]
fn committed_readme_is_unchanged_by_inline_render() {
    let readme = repo_file("README.md");
    let stats: serde_json::Value =
        serde_json::from_str(&repo_file("assets/stats.json")).expect("stats.json parses");
    let r = render(&readme, &stats);
    assert!(
        r.missing_figures.is_empty(),
        "unexpected missing figures: {:?}",
        r.missing_figures
    );
    assert_eq!(r.text, readme);
}

#[test]
fn stale_version_in_stats_is_reflected_in_readme() {
    let readme = repo_file("README.md");
    let mut stats: serde_json::Value =
        serde_json::from_str(&repo_file("assets/stats.json")).expect("stats.json parses");
    stats["edition"]["version"] = serde_json::Value::from("9.9.9");
    let r = render(&readme, &stats);
    assert!(r
        .text
        .contains("<!-- n:edition_version -->9.9.9<!-- /n -->"));
    assert!(!r
        .text
        .contains("<!-- n:edition_version -->0.1.3<!-- /n -->"));
}
