//! Port of `scripts/edition.py`: the Edition record, the SVG envelope, id prefixing, writing and counting.

use crate::pyfmt::{fixed_stripped, int_str};
use crate::tokens::{self, Theme};
use regex::{Captures, Regex};
use std::io::Write;
use std::sync::LazyLock;

pub const RELEASE: &str = "v9";
pub const BUILDER: &str = "scripts/build_assets.py";
pub const STATS_SHA_PLACEHOLDER: &str = "@STATS_SHA@";
pub const DESK_W: i64 = 1280;
pub const PHONE_W: i64 = 720;

#[derive(Clone, Copy)]
pub struct Edition {
    pub name: &'static str,
    pub theme: &'static Theme,
    pub motion: bool,
    pub scale: &'static str,
    pub width: i64,
}

impl Edition {
    pub fn dark(&self) -> bool {
        self.theme.edition == "night"
    }
    pub fn still(&self) -> bool {
        !self.motion
    }
    pub fn phone(&self) -> bool {
        self.scale == "phone"
    }
    pub fn form(&self) -> &'static str {
        if self.phone() {
            "phone"
        } else if self.still() {
            "still"
        } else {
            "desk"
        }
    }
    pub fn as_still(&self) -> Edition {
        Edition {
            motion: false,
            ..*self
        }
    }
}

const fn ed(
    name: &'static str,
    theme: &'static Theme,
    motion: bool,
    scale: &'static str,
) -> Edition {
    Edition {
        name,
        theme,
        motion,
        scale,
        width: if scale.len() == 5 { PHONE_W } else { DESK_W },
    }
}

pub const EDITION_NAMES: [&str; 6] = [
    "day",
    "night",
    "still-day",
    "still-night",
    "phone-day",
    "phone-night",
];
pub const HERO_EXTRA: [&str; 2] = ["phone-still-day", "phone-still-night"];

pub static EDITIONS: [Edition; 8] = [
    ed("day", &tokens::DAY, true, "desk"),
    ed("night", &tokens::NIGHT, true, "desk"),
    ed("still-day", &tokens::DAY, false, "desk"),
    ed("still-night", &tokens::NIGHT, false, "desk"),
    ed("phone-day", &tokens::DAY, true, "phone"),
    ed("phone-night", &tokens::NIGHT, true, "phone"),
    ed("phone-still-day", &tokens::DAY, false, "phone"),
    ed("phone-still-night", &tokens::NIGHT, false, "phone"),
];

pub fn edition(name: &str) -> Option<Edition> {
    EDITIONS.iter().find(|e| e.name == name).copied()
}

pub fn file_name(sheet: &str, ed: &str) -> String {
    format!("{sheet}-{ed}.svg")
}

/// `I(x)`: integer coordinate, half away from zero.
#[allow(non_snake_case)]
pub fn I(x: f64) -> i64 {
    if x >= 0.0 {
        (x + 0.5).floor() as i64
    } else {
        -((-x + 0.5).floor() as i64)
    }
}

/// `edition.fmt(v, places=1)`.
pub fn fmt(v: f64) -> String {
    fmt_places(v, 1)
}

pub fn fmt_places(v: f64, places: i32) -> String {
    let q = 10f64.powi(places);
    let a = (v.abs() * q + 0.5).floor() / q;
    let r = if v < 0.0 { -a } else { a };
    if r == 0.0 {
        return "0".into();
    }
    if r == r.trunc() {
        return int_str(r);
    }
    let s = fixed_stripped(r, places as usize);
    if s == "-0" || s.is_empty() {
        "0".into()
    } else {
        s
    }
}

static ID_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r##"\bid="([^"#]+)""##).unwrap());
static URL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"url\(#([^)]+)\)").unwrap());
static HREF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"\b((?:xlink:)?href)="#([^"]+)""##).unwrap());
static TIMING_ATTR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\b(begin|end)="([^"]*)""#).unwrap());
static TIMING_REF_AT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([A-Za-z_][\w-]*)\.(begin|end|repeat\(\d+\))").unwrap());

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `_TIMING_REF_RE.sub(...)` with its `(?<![\w.-])` look-behind done by hand.
fn fix_timing_refs(val: &str, fix: &dyn Fn(&str) -> String) -> String {
    let mut out = String::new();
    let mut i = 0;
    let mut prev: Option<char> = None;
    while i < val.len() {
        let ok_before = !matches!(prev, Some(c) if is_word(c) || c == '.' || c == '-');
        if ok_before && let Some(m) = TIMING_REF_AT.captures(&val[i..]) {
            let whole = m.get(0).unwrap().as_str();
            out.push_str(&format!("{}.{}", fix(&m[1]), &m[2]));
            i += whole.len();
            prev = whole.chars().last();
            continue;
        }
        let c = val[i..].chars().next().unwrap();
        out.push(c);
        prev = Some(c);
        i += c.len_utf8();
    }
    out
}

pub fn prefix_ids(markup: &str, sheet: &str) -> String {
    let p = format!("{sheet}-");
    let fix = |name: &str| -> String {
        if name.starts_with(&p) {
            name.to_string()
        } else {
            format!("{p}{name}")
        }
    };
    let m = ID_RE.replace_all(markup, |c: &Captures| format!("id=\"{}\"", fix(&c[1])));
    let m = URL_RE.replace_all(&m, |c: &Captures| format!("url(#{})", fix(&c[1])));
    let m = HREF_RE.replace_all(&m, |c: &Captures| format!("{}=\"#{}\"", &c[1], fix(&c[2])));
    let m = TIMING_ATTR_RE.replace_all(&m, |c: &Captures| {
        format!("{}=\"{}\"", &c[1], fix_timing_refs(&c[2], &fix))
    });
    m.into_owned()
}

pub fn header(ed: &Edition, sheet: &str, stats_sha: &str) -> String {
    format!(
        "<!-- chart {RELEASE} · sheet {sheet} · edition {} · built by {BUILDER} from assets/stats.json {stats_sha} · do not edit: the next run redraws it -->",
        ed.name
    )
}

pub fn paper(ed: &Edition, w: i64, h: i64) -> String {
    format!(
        "<rect width=\"{w}\" height=\"{h}\" fill=\"{}\"/>",
        ed.theme.paper
    )
}

pub fn svg(ed: &Edition, w: i64, h: i64, body: &str, defs: &str, sheet: &str) -> String {
    let inner = prefix_ids(
        &if defs.is_empty() {
            String::new()
        } else {
            format!("<defs>{defs}</defs>")
        },
        sheet,
    ) + &prefix_ids(body, sheet);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" role=\"img\" data-sheet=\"{sheet}\" data-edition=\"{}\">\n{}{inner}\n</svg>\n",
        header(ed, sheet, STATS_SHA_PLACEHOLDER),
        ed.name,
        paper(ed, w, h)
    )
}

pub fn stamp(doc: &str, stats_sha: &str) -> String {
    doc.replace(STATS_SHA_PLACEHOLDER, stats_sha)
}

/// `len(gzip.compress(data, compresslevel=9, mtime=0))`: 10-byte header + raw deflate (zlib, level 9) + 8.
pub fn gz_size(data: &[u8]) -> usize {
    let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(9));
    e.write_all(data).expect("deflate");
    e.finish().expect("deflate").len() + 18
}

/// Write the document unless the file already holds these bytes; (bytes, gz bytes).
pub fn write(path: &std::path::Path, doc: &str) -> std::io::Result<(usize, usize)> {
    let data = doc.as_bytes();
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let same = std::fs::read(path).map(|d| d == data).unwrap_or(false);
    if !same {
        std::fs::write(path, data)?;
    }
    Ok((data.len(), gz_size(data)))
}

pub fn count_elements(doc: &str) -> usize {
    let b = doc.as_bytes();
    b.windows(2)
        .filter(|w| w[0] == b'<' && w[1].is_ascii_alphabetic())
        .count()
}

pub fn count_paths(doc: &str) -> usize {
    let mut n = 0;
    let mut rest = doc;
    while let Some(i) = rest.find("<path") {
        let after = &rest[i + 5..];
        if !after.chars().next().is_some_and(is_word) {
            n += 1;
        }
        rest = &rest[i + 5..];
    }
    n
}

// ---- ported for sheet: log ----

/// `svg(ed, w, h, body, defs, sheet=sheet, paper_fill=paper_fill)`: the envelope on another paper (the log's).
pub fn svg_paper(
    ed: &Edition,
    w: i64,
    h: i64,
    body: &str,
    defs: &str,
    sheet: &str,
    paper_fill: &str,
) -> String {
    let inner = prefix_ids(
        &if defs.is_empty() {
            String::new()
        } else {
            format!("<defs>{defs}</defs>")
        },
        sheet,
    ) + &prefix_ids(body, sheet);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" role=\"img\" data-sheet=\"{sheet}\" data-edition=\"{}\">\n<rect width=\"{w}\" height=\"{h}\" fill=\"{paper_fill}\"/>{inner}\n</svg>\n",
        header(ed, sheet, STATS_SHA_PLACEHOLDER),
        ed.name,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fmt_matches_python() {
        assert_eq!(fmt(12.0), "12");
        assert_eq!(fmt(12.25), "12.3");
        assert_eq!(fmt(-0.04), "0");
        assert_eq!(fmt(-1.25), "-1.3");
        assert_eq!(I(2.5), 3);
        assert_eq!(I(-2.5), -3);
    }

    #[test]
    fn prefixing() {
        let s = r##"<g id="a"><use href="#a"/><rect fill="url(#g)"/><animate begin="x.end+1s; hero-y.begin" end="2s"/></g>"##;
        assert_eq!(
            prefix_ids(s, "hero"),
            r##"<g id="hero-a"><use href="#hero-a"/><rect fill="url(#hero-g)"/><animate begin="hero-x.end+1s; hero-y.begin" end="2s"/></g>"##
        );
    }
}
