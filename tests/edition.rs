//! Port of `tests/test_edition.py` (classes EditionTable, IdPrefixing, Envelope, Numbers, Writing) to
//! `bsr::edition`. Test names are the Python method names without the `test_` prefix.
//!
//! Not ported:
//! - The `E.pt(3.4, 7.6) == "3,8"` line of `Numbers.test_fmt`: `edition.pt` has no Rust counterpart (the
//!   hero formats its points with `I` and `fmt` directly). The rest of `test_fmt` is ported.
//! - `assertIsInstance(E.I(7.0), int)` in `Numbers.test_I_rounds_half_away_from_zero` is a type check;
//!   Rust's `I` returns `i64`, so the compiler holds it.
//!
//! Python's `file_name` takes an Edition or a name; Rust's takes the name, so the Edition case passes
//! `ed.name`. `E.edition("dusk")` raising KeyError is `edition("dusk")` returning None. `svg` takes the
//! width as an integer (Python passed 1280.0 and printed it as 1280).

use bsr::edition::{
    self as e, EDITION_NAMES, EDITIONS, HERO_EXTRA, I, STATS_SHA_PLACEHOLDER, count_elements,
    count_paths, edition, file_name, gz_size, prefix_ids, stamp, svg,
};
use bsr::tokens;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// A temp folder removed on drop (`tempfile.TemporaryDirectory`).
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("bsr-edition-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ---------------------------------------------------------------------------------------------------------
// EditionTable
// ---------------------------------------------------------------------------------------------------------

#[test]
fn six_plus_two() {
    assert_eq!(
        EDITION_NAMES,
        [
            "day",
            "night",
            "still-day",
            "still-night",
            "phone-day",
            "phone-night"
        ]
    );
    assert_eq!(HERO_EXTRA, ["phone-still-day", "phone-still-night"]);
    let all: BTreeSet<&str> = EDITIONS.iter().map(|ed| ed.name).collect();
    let want: BTreeSet<&str> = EDITION_NAMES
        .iter()
        .chain(HERO_EXTRA.iter())
        .copied()
        .collect();
    assert_eq!(all, want);
}

#[test]
fn flags() {
    for ed in EDITIONS.iter() {
        let name = ed.name;
        assert_eq!(edition(name).unwrap().name, name);
        assert_eq!(ed.motion, !name.contains("still"), "{name}");
        assert_eq!(
            ed.scale,
            if name.starts_with("phone") {
                "phone"
            } else {
                "desk"
            },
            "{name}"
        );
        assert_eq!(ed.width, if ed.phone() { 720 } else { 1280 }, "{name}");
        let want: &tokens::Theme = if name.ends_with("night") {
            &tokens::NIGHT
        } else {
            &tokens::DAY
        };
        assert!(std::ptr::eq(ed.theme, want), "{name}");
        assert!(
            std::ptr::eq(
                ed.theme,
                tokens::theme(if name.ends_with("night") {
                    "night"
                } else {
                    "day"
                })
            ),
            "{name}"
        );
    }
    assert_eq!(edition("day").unwrap().form(), "desk");
    assert_eq!(edition("still-day").unwrap().form(), "still");
    assert_eq!(edition("phone-night").unwrap().form(), "phone");
    assert!(!edition("day").unwrap().as_still().motion);
}

#[test]
fn file_names() {
    assert_eq!(
        file_name("hero", edition("phone-still-day").unwrap().name),
        "hero-phone-still-day.svg"
    );
    assert_eq!(file_name("footer", "night"), "footer-night.svg");
    assert!(edition("dusk").is_none(), "an unknown edition is an error");
}

// ---------------------------------------------------------------------------------------------------------
// IdPrefixing
// ---------------------------------------------------------------------------------------------------------

#[test]
fn every_reference_form() {
    let body = concat!(
        r##"<clipPath id="neat"/><g clip-path="url(#neat)" fill="url(#hatch)">"##,
        r##"<use href="#g-13-48"/><use xlink:href="#boat"/>"##,
        r##"<animate id="arrive" begin="sea10.begin+3.3s; serpent.end+93.6s" end="arrive.end"/>"##,
        r##"<a href="https://example.org/x#frag">x</a></g>"##
    );
    let out = prefix_ids(body, "footer");
    for want in [
        r#"id="footer-neat""#,
        "url(#footer-neat)",
        "url(#footer-hatch)",
        r##"href="#footer-g-13-48""##,
        r##"xlink:href="#footer-boat""##,
        r#"id="footer-arrive""#,
        r#"begin="footer-sea10.begin+3.3s; footer-serpent.end+93.6s""#,
        r#"end="footer-arrive.end""#,
    ] {
        assert!(out.contains(want), "{want} not in {out}");
    }
    assert!(
        out.contains(r##"href="https://example.org/x#frag""##),
        "external hrefs are not ids"
    );
}

#[test]
fn idempotent() {
    let once = prefix_ids(r##"<rect id="a" fill="url(#b)"/><use href="#a"/>"##, "hero");
    assert_eq!(prefix_ids(&once, "hero"), once);
    assert!(!once.contains("hero-hero-"));
}

#[test]
fn numeric_begin_untouched() {
    assert_eq!(
        prefix_ids(r#"<animate begin="4s" dur="24s"/>"#, "hero"),
        r#"<animate begin="4s" dur="24s"/>"#
    );
}

// ---------------------------------------------------------------------------------------------------------
// Envelope
// ---------------------------------------------------------------------------------------------------------

#[test]
fn header_paper_and_prefix() {
    let ed = edition("night").unwrap();
    let doc = svg(
        &ed,
        1280,
        740,
        r#"<rect id="x" width="10" height="10"/>"#,
        r#"<clipPath id="c"/>"#,
        "hero",
    );
    assert!(
        doc.starts_with(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- chart v9 · sheet hero · edition night"
        ),
        "{doc}"
    );
    assert!(doc.contains("built by scripts/build_assets.py"));
    assert!(doc.contains(STATS_SHA_PLACEHOLDER));
    assert!(doc.contains("do not edit"));
    assert!(doc.contains(r#"viewBox="0 0 1280 740" width="1280" height="740""#));
    // the paper is the first element and is opaque in the theme's paper colour
    let re = Regex::new(r"<svg[^>]*>\n(<rect [^>]*/>)").unwrap();
    let m = re.captures(&doc).expect("paper rect after <svg>");
    let paper = &m[1];
    assert!(
        paper.contains(&format!("fill=\"{}\"", tokens::NIGHT.paper)),
        "{paper}"
    );
    assert!(!paper.contains("opacity"), "{paper}");
    assert!(doc.contains(r#"<defs><clipPath id="hero-c"/></defs>"#));
    assert!(doc.contains(r#"id="hero-x""#));
    assert!(doc.contains(r#"data-edition="night""#));
    let stamped = stamp(&doc, "abc123def456");
    assert!(!stamped.contains(STATS_SHA_PLACEHOLDER));
    assert!(stamped.contains("stats.json abc123def456"));
}

#[test]
fn no_timestamps() {
    let doc = svg(&edition("day").unwrap(), 100, 100, "", "", "t");
    assert!(
        !Regex::new(r"20\d\d-\d\d-\d\dT").unwrap().is_match(&doc),
        "{doc}"
    );
}

// ---------------------------------------------------------------------------------------------------------
// Numbers
// ---------------------------------------------------------------------------------------------------------

#[test]
#[allow(non_snake_case)]
fn I_rounds_half_away_from_zero() {
    assert_eq!(I(2.5), 3);
    assert_eq!(I(3.5), 4);
    assert_eq!(I(-2.5), -3);
    assert_eq!(I(2.4999), 2);
    assert_eq!(I(0.0), 0);
    let _: i64 = I(7.0);
}

#[test]
fn fmt() {
    assert_eq!(e::fmt(12.0), "12");
    assert_eq!(e::fmt(12.25), "12.3");
    assert_eq!(e::fmt(12.24), "12.2");
    assert_eq!(e::fmt(-0.04), "0");
    assert_eq!(e::fmt(0.5), "0.5");
    assert_eq!(e::fmt(-3.10), "-3.1");
    assert_eq!(e::fmt_places(1.004, 2), "1");
}

// ---------------------------------------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------------------------------------

#[test]
fn write_returns_sizes_and_is_stable() {
    let doc = svg(
        &edition("day").unwrap(),
        200,
        100,
        &r#"<rect id="r" width="5" height="5"/>"#.repeat(50),
        "",
        "t",
    );
    {
        let tmp = Tmp::new("write");
        let path = tmp.0.join("sub").join("t-day.svg");
        let (nbytes, gz) = e::write(&path, &doc).unwrap();
        let data = std::fs::read(&path).unwrap();
        assert_eq!(nbytes, data.len());
        assert_eq!(gz, gz_size(&data));
        assert!(gz < nbytes);
        let sha = Sha256::digest(&data);
        assert_eq!(e::write(&path, &doc).unwrap(), (nbytes, gz));
        assert_eq!(Sha256::digest(std::fs::read(&path).unwrap()), sha);
    }
    assert_eq!(count_elements(&doc), 2 + 50); // svg + paper + 50 rects
    assert_eq!(count_paths(&doc), 0);
}
