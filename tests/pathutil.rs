//! Port of `tests/test_pathutil.py` (class DisplayPathTests) to `bsr::build_assets::display_path`, the
//! Rust home of `scripts/pathutil.display_path`. Test names are the Python method names without `test_`.
//!
//! Not ported: nothing. Python's `skipTest` (no temp dir on another drive than the repo) has no Rust
//! counterpart; `other_drive_falls_back_to_absolute` prints why and returns early in that case, the same
//! condition under which Python skips.

use bsr::build_assets::display_path;
use std::path::{Component, Path};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// `os.path.splitdrive(p)[0].lower()`
fn drive(p: &Path) -> String {
    match p.components().next() {
        Some(Component::Prefix(pr)) => pr.as_os_str().to_string_lossy().to_lowercase(),
        _ => String::new(),
    }
}

#[test]
fn relative_when_on_the_same_drive() {
    let target = root().join("assets").join("v9").join("x.svg");
    let want = Path::new("assets").join("v9").join("x.svg");
    assert_eq!(display_path(&target, root()), want.to_str().unwrap());
}

#[test]
fn other_drive_falls_back_to_absolute() {
    // A temp dir on another drive than the repo (repo on E:, temp on D: here). No other drive: skip.
    let temp = std::path::absolute(std::env::temp_dir()).unwrap();
    if drive(&temp) == drive(root()) {
        eprintln!("skipped: needs a temp dir on a different drive than the repo");
        return;
    }
    let target = temp.join("stats.json");
    assert_eq!(
        display_path(&target, root()),
        std::path::absolute(&target).unwrap().to_str().unwrap()
    );
}
