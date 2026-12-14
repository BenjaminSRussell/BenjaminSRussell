//! Port of the part of `scripts/typeset.py` the chart build uses: faces, `shape()` (liga, GPOS kern, KERN_FIX,
//! HAND_KERN/HAND_LIFT, synthetic spaces, tracking), `text()` / `text_use()` / `label()` / `text_width()`, the
//! shared glyph library, the run registry and its lint (`run_records`, `exclusions`, `check_type`,
//! `check_budget`, `warnings`). `runs()`, `sounding()` and `text_on_path()` serve only the on-request sheets and
//! stay in Python.

use crate::font::Font;
use crate::pyfmt::{Num, fixed, int_str, round_i, round_n};
use crate::pyv::{float_repr, repr};
use crate::tokens;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const INLINE_INTEGER_FROM: f64 = 36.0;

const SPACE_KINDS: [&str; 4] = ["space", "thin", "hair", "nbsp"];
const TEXTURE_ROLES: [&str; 3] = ["texture", "texture-italic", "contour-figure"];

pub fn font_file(key: &str) -> Option<&'static str> {
    Some(match key {
        "serif" => "InstrumentSerif-Regular.ttf",
        "serif-italic" => "InstrumentSerif-Italic.ttf",
        "cond" => "IBMPlexSansCondensed-Regular.ttf",
        "cond-italic" => "IBMPlexSansCondensed-Italic.ttf",
        "cond-light" => "IBMPlexSansCondensed-Light.ttf",
        "plex" => "IBMPlexMono-Regular.ttf",
        "plex-light" => "IBMPlexMono-Light.ttf",
        "plex-medium" => "IBMPlexMono-Medium.ttf",
        "plex-italic" => "IBMPlexMono-Italic.ttf",
        _ => return None,
    })
}

fn is_serif(f: &str) -> bool {
    f == "serif" || f == "serif-italic"
}

fn is_italic(f: &str) -> bool {
    matches!(f, "serif-italic" | "cond-italic" | "plex-italic")
}

/// `KERN_FIX[font]` in font units, by glyph name.
fn kern_fix(font: &str, a: &str, b: &str) -> Option<f64> {
    let table: &[(&str, &str, f64)] = match font {
        "serif-italic" => &[
            ("r", "periodcentered", 40.0),
            ("f", "periodcentered", 134.0),
            ("v", "periodcentered", -10.0),
            ("w", "periodcentered", -12.0),
            ("y", "periodcentered", -6.0),
            ("t", "periodcentered", 24.0),
            ("I", "s", 70.0),
            ("I", "a", 70.0),
            ("I", "c", 70.0),
            ("I", "w", 70.0),
            ("I", "h", 70.0),
            ("I", "d", 70.0),
            ("I", "k", 70.0),
            ("I", "t", 70.0),
            ("I", "b", 70.0),
            ("I", "m", 70.0),
            ("I", "r", 70.0),
            ("I", "n", 70.0),
        ],
        "serif" => &[
            ("r", "periodcentered", 28.0),
            ("f", "periodcentered", 52.0),
            ("v", "periodcentered", 36.0),
            ("w", "periodcentered", 36.0),
            ("y", "periodcentered", 36.0),
        ],
        _ => &[],
    };
    table
        .iter()
        .find(|(x, y, _)| *x == a && *y == b)
        .map(|t| t.2)
}

/// HAND_KERN / HAND_LIFT (role "display" only), by character pair.
fn hand_kern(role: &str, a: &str, b: &str) -> Option<f64> {
    if role != "display" {
        return None;
    }
    match (a, b) {
        ("R", "u") => Some(-20.0),
        ("s", "s") => Some(2.0),
        _ => None,
    }
}

fn hand_lift(role: &str, a: &str, b: &str) -> Option<f64> {
    if role != "display" {
        return None;
    }
    match (a, b) {
        ("l", "l") => Some(-1.5),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct Glyph {
    pub gid: u16,
    pub name: String,
    pub adv: f64,
    pub dx: f64,
    pub kind: &'static str,
    pub dy: f64,
    pub cp: Option<u32>,
    pub ch: String,
    pub tracked: bool,
}

impl Glyph {
    pub fn inked(&self) -> bool {
        self.kind == "ink" || self.kind == "lig"
    }
}

pub struct Face {
    pub font: Font,
    pub asc: f64,
}

#[derive(Clone, Debug)]
pub struct Run {
    pub text: String,
    pub role: String,
    pub font: String,
    pub size: Num,
    pub x0: Num,
    pub x1: Num,
    pub y: Num,
    pub angle: Num,
    pub semantic: bool,
    pub within: Option<Vec<Num>>,
    pub truth: Option<String>,
    pub key: Option<String>,
    pub sheet: String,
    pub origin: String,
    pub y0: Num,
    pub y1: Num,
    pub tracking: f64,
    pub tracked_spaces: i64,
}

/// Optional arguments of `text()` / `text_use()` / `label()` / `text_width()`.
#[derive(Clone, Default)]
pub struct Opts<'a> {
    pub fill: Option<&'a str>,
    pub anchor: Option<&'a str>,
    pub within: Option<Vec<Num>>,
    pub semantic: Option<bool>,
    pub truth: Option<&'a str>,
    pub key: Option<String>,
    pub edition: &'a str,
    pub scale: Option<&'a str>,
    pub font: Option<&'a str>,
    pub size: Option<Num>,
    pub tracking: Option<f64>,
    pub opacity: Option<f64>,
    pub rotate: Option<Num>,
}

pub struct Typeset {
    font_dir: PathBuf,
    faces: HashMap<String, Face>,
    glyphs: Vec<(String, String)>,
    glyph_ix: HashMap<String, usize>,
    prefix: String,
    sheet: String,
    runs: Vec<Run>,
    exclude: Vec<(String, Num, Num, Num, Num)>,
    warnings: Vec<String>,
}

/// `_ntos`: one decimal, integral values bare.
pub fn ntos(v: f64) -> String {
    let r = round_n(v, 1);
    if r == r.trunc() {
        int_str(r)
    } else {
        fixed(r, 1)
    }
}

/// `_ntos0`: `str(int(round(v)))`.
pub fn ntos0(v: f64) -> String {
    round_i(v).to_string()
}

/// `_ntos2`
pub fn ntos2(v: f64) -> String {
    let r = round_n(v, 2);
    if r == r.trunc() {
        int_str(r)
    } else {
        fixed(r, 2).trim_end_matches('0').to_string()
    }
}

fn fmt_sz(v: f64, size: f64) -> String {
    if size >= INLINE_INTEGER_FROM {
        ntos0(v)
    } else {
        ntos(v)
    }
}

fn szkey(size: f64) -> String {
    ntos(size).replace('.', "p")
}

/// `sum(g.adv + g.dx for g in glyphs)`: an int 0 when there are none.
pub fn advance(glyphs: &[Glyph]) -> Num {
    if glyphs.is_empty() {
        return Num::I(0);
    }
    Num::F(crate::pyfmt::pysum(glyphs.iter().map(|g| g.adv + g.dx)))
}

fn anchor_x(x: Num, total: Num, anchor: &str) -> Num {
    match anchor {
        "middle" => Num::F(x.f() - total.f() / 2.0),
        "end" => x.sub(total),
        _ => x,
    }
}

/// `_edition`: ("day"|"night", "desk"|"phone") from an edition name and an optional scale.
pub fn norm_edition<'a>(edition: &str, scale: Option<&'a str>) -> (&'static str, &'a str) {
    let ed = if edition.contains("night") {
        "night"
    } else {
        "day"
    };
    let sc = scale.unwrap_or(if edition.contains("phone") {
        "phone"
    } else {
        "desk"
    });
    (ed, sc)
}

pub struct Resolved {
    pub ed: &'static str,
    pub sc: String,
    pub font: String,
    pub size: Num,
    pub tracking: f64,
    pub case: &'static str,
    pub grade: Option<(&'static str, f64)>,
}

pub fn resolve(
    role: &str,
    edition: &str,
    scale: Option<&str>,
    font: Option<&str>,
    size: Option<Num>,
    tracking: Option<f64>,
) -> Result<Resolved, String> {
    let (ed, sc) = norm_edition(edition, scale);
    if sc != "desk" && sc != "phone" {
        return Err(format!("unknown scale {}", repr(&Value::from(sc))));
    }
    let spec = tokens::role(sc, role).ok_or_else(|| {
        let mut names: Vec<&str> = tokens::roles(sc).iter().map(|r| r.0).collect();
        names.sort();
        format!(
            "unknown type role {} for scale {}; roles: {}",
            repr(&Value::from(role)),
            repr(&Value::from(sc)),
            repr(&Value::from(names))
        )
    })?;
    let mut f = font.unwrap_or(spec.font).to_string();
    if ed == "night" {
        f = tokens::night_cut(&f).to_string();
    }
    Ok(Resolved {
        ed,
        sc: sc.to_string(),
        font: f,
        size: size.unwrap_or(Num::I(spec.size)),
        tracking: tracking.unwrap_or(spec.tracking),
        case: spec.case,
        grade: if spec.grade == "grade" {
            Some(tokens::grade(ed))
        } else {
            None
        },
    })
}

fn cased(s: &str, case: &str) -> String {
    if case == "caps" {
        s.to_uppercase()
    } else {
        s.to_string()
    }
}

impl Typeset {
    pub fn new(root: &Path) -> Typeset {
        Typeset {
            font_dir: root.join("scripts").join("fonts"),
            faces: HashMap::new(),
            glyphs: Vec::new(),
            glyph_ix: HashMap::new(),
            prefix: String::new(),
            sheet: String::new(),
            runs: Vec::new(),
            exclude: Vec::new(),
            warnings: Vec::new(),
        }
    }

    pub fn face(&mut self, key: &str) -> Result<&Face, String> {
        if !self.faces.contains_key(key) {
            let file = font_file(key).ok_or_else(|| {
                format!(
                    "unknown font key {}; known: ['cond', 'cond-italic', 'cond-light', 'plex', 'plex-italic', 'plex-light', 'plex-medium', 'serif', 'serif-italic']",
                    repr(&Value::from(key))
                )
            })?;
            let path = self.font_dir.join(file);
            let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let font = Font::parse(&data).map_err(|e| format!("{}: {e}", path.display()))?;
            let asc = font.cap * 1.04;
            self.faces.insert(key.to_string(), Face { font, asc });
        }
        Ok(&self.faces[key])
    }

    /// `begin_asset(sheet, prefix)`
    pub fn begin_asset(&mut self, sheet: &str, prefix: &str) {
        self.prefix = prefix.to_string();
        self.sheet = sheet.to_string();
        self.glyphs.clear();
        self.glyph_ix.clear();
        self.runs.clear();
        self.exclude.clear();
        self.warnings.clear();
    }

    /// `shape(s, font, size, tracking, hand, lift)`; `role` selects HAND_KERN / HAND_LIFT ("display").
    pub fn shape(
        &mut self,
        s: &str,
        font: &str,
        size: Option<f64>,
        tracking: f64,
        hand_role: Option<&str>,
    ) -> Result<Vec<Glyph>, String> {
        self.face(font)?;
        let face = &self.faces[font];
        let f = &face.font;
        let upm = f.upm as f64;
        let scale = match size {
            None => 1.0,
            Some(sz) => sz / upm,
        };
        let chars: Vec<char> = s.chars().collect();
        let n = chars.len();
        let mut items: Vec<Glyph> = Vec::new();
        let space_adv = match f.cmap.get(&0x20) {
            Some(&g) => f.adv[g as usize] as f64,
            None => match f.by_name.get("space") {
                Some(&g) => f.adv[g as usize] as f64,
                None => upm * 0.25,
            },
        };
        let mut warnings = Vec::new();
        let mut i = 0;
        while i < n {
            let ch = chars[i];
            let cp = ch as u32;
            let synth = match cp {
                0x2009 => Some(("thin", 0.20)),
                0x200A => Some(("hair", 0.10)),
                _ => None,
            };
            if let Some((kind, em)) = synth {
                items.push(Glyph {
                    gid: 0,
                    name: String::new(),
                    adv: em * upm * scale,
                    dx: 0.0,
                    kind,
                    dy: 0.0,
                    cp: Some(cp),
                    ch: ch.to_string(),
                    tracked: false,
                });
                i += 1;
                continue;
            }
            if cp == 0xA0 {
                items.push(Glyph {
                    gid: 0,
                    name: String::new(),
                    adv: space_adv * scale,
                    dx: 0.0,
                    kind: "nbsp",
                    dy: 0.0,
                    cp: Some(cp),
                    ch: ch.to_string(),
                    tracked: false,
                });
                i += 1;
                continue;
            }
            let Some(&g) = f.cmap.get(&cp) else {
                warnings.push(format!(
                    "font {} lacks U+{:04X} ({})",
                    repr(&Value::from(font)),
                    cp,
                    repr(&Value::from(ch.to_string()))
                ));
                let notdef = f.by_name.get(".notdef").copied();
                items.push(Glyph {
                    gid: notdef.unwrap_or(0),
                    name: ".notdef".into(),
                    adv: notdef.map(|g| f.adv[g as usize] as f64).unwrap_or(0.0) * scale,
                    dx: 0.0,
                    kind: "missing",
                    dy: 0.0,
                    cp: Some(cp),
                    ch: ch.to_string(),
                    tracked: false,
                });
                i += 1;
                continue;
            };
            let name = f.names[g as usize].clone();
            if ch == ' ' {
                items.push(Glyph {
                    gid: g,
                    name,
                    adv: f.adv[g as usize] as f64 * scale,
                    dx: 0.0,
                    kind: "space",
                    dy: 0.0,
                    cp: Some(cp),
                    ch: ch.to_string(),
                    tracked: false,
                });
                i += 1;
                continue;
            }
            let mut matched = false;
            if let Some(ligs) = f.liga.get(&g) {
                for (comps, lig) in ligs {
                    let k = comps.len();
                    if i + k <= n {
                        let follow: Vec<Option<u16>> = chars[i + 1..(i + 1 + k).min(n)]
                            .iter()
                            .map(|c| f.cmap.get(&(*c as u32)).copied())
                            .collect();
                        if follow.len() == k
                            && follow.iter().zip(comps).all(|(a, b)| *a == Some(*b))
                        {
                            items.push(Glyph {
                                gid: *lig,
                                name: f.names[*lig as usize].clone(),
                                adv: f.adv[*lig as usize] as f64 * scale,
                                dx: 0.0,
                                kind: "lig",
                                dy: 0.0,
                                cp: None,
                                ch: chars[i..i + 1 + k].iter().collect(),
                                tracked: false,
                            });
                            i += 1 + k;
                            matched = true;
                            break;
                        }
                    }
                }
            }
            if matched {
                continue;
            }
            items.push(Glyph {
                gid: g,
                name,
                adv: f.adv[g as usize] as f64 * scale,
                dx: 0.0,
                kind: "ink",
                dy: 0.0,
                cp: Some(cp),
                ch: ch.to_string(),
                tracked: false,
            });
            i += 1;
        }
        // kerning
        let role = hand_role.unwrap_or("");
        let mut prev: Option<usize> = None;
        let mut last_ink: Option<usize> = None;
        let mut spaces_since = 0;
        for idx in 0..items.len() {
            if items[idx].inked() {
                if let Some(p) = prev
                    && items[p].inked()
                {
                    let kv = f.kern(items[p].gid, items[idx].gid);
                    items[idx].dx += kv * scale;
                    let a: String = items[p]
                        .ch
                        .chars()
                        .last()
                        .map(String::from)
                        .unwrap_or_default();
                    let b: String = items[idx]
                        .ch
                        .chars()
                        .next()
                        .map(String::from)
                        .unwrap_or_default();
                    if let Some(h) = hand_kern(role, &a, &b) {
                        items[idx].dx += h * scale;
                    }
                    if let Some(l) = hand_lift(role, &a, &b) {
                        items[idx].dy += l * if size.is_some() { 1.0 } else { upm / 1000.0 };
                    }
                }
                if let Some(li) = last_ink
                    && spaces_since <= 1
                    && let Some(v) = kern_fix(font, &items[li].name, &items[idx].name)
                {
                    items[idx].dx += v * scale;
                }
                last_ink = Some(idx);
                spaces_since = 0;
            } else if SPACE_KINDS.contains(&items[idx].kind) {
                spaces_since += 1;
            } else {
                last_ink = None;
            }
            prev = Some(idx);
        }
        if tracking != 0.0 {
            for idx in 0..items.len().saturating_sub(1) {
                if items[idx].inked() && items[idx + 1].inked() {
                    items[idx].adv += tracking;
                    items[idx].tracked = true;
                }
            }
        }
        self.warnings.extend(warnings);
        Ok(items)
    }

    fn glyph_id(&self, font: &str, size: f64, g: &Glyph) -> String {
        let tail = match g.cp {
            Some(cp) => cp.to_string(),
            None => g.name.clone(),
        };
        format!("{}g-{font}-{}-{tail}", self.prefix, szkey(size))
    }

    fn def(&mut self, font: &str, size: f64, g: &Glyph) -> Result<String, String> {
        let gid = self.glyph_id(font, size, g);
        if !self.glyph_ix.contains_key(&gid) {
            let face = self.face(font)?;
            let sc = size / face.font.upm as f64;
            let ntos_fn: fn(f64) -> String = if size >= INLINE_INTEGER_FROM {
                ntos0
            } else {
                ntos
            };
            let d = face
                .font
                .svg_path(g.gid, [sc, 0.0, 0.0, -sc, 0.0, 0.0], ntos_fn);
            self.glyph_ix.insert(gid.clone(), self.glyphs.len());
            self.glyphs.push((gid.clone(), d));
        }
        Ok(gid)
    }

    pub fn glyph_defs(&self) -> String {
        self.glyphs
            .iter()
            .map(|(gid, d)| format!("<path id=\"{gid}\" d=\"{d}\"/>"))
            .collect()
    }

    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }

    pub fn warnings(&self) -> Vec<String> {
        self.warnings.clone()
    }

    #[allow(clippy::too_many_arguments)]
    fn register(
        &mut self,
        s: &str,
        role: &str,
        font: &str,
        size: Num,
        x0: Num,
        x1: Num,
        y: Num,
        angle: Num,
        semantic: bool,
        within: Option<Vec<Num>>,
        truth: Option<&str>,
        key: Option<String>,
        origin: &str,
        tracking: f64,
        glyphs: &[Glyph],
        pivot_x: Num,
    ) -> Result<(), String> {
        let face = self.face(font)?;
        let sc = size.f() / face.font.upm as f64;
        let y0 = Num::F(y.f() - face.asc * sc);
        let y1 = Num::F(y.f() + face.font.desc * sc);
        let (x0r, y0r, x1r, y1r) = rot_bbox(x0, y0, x1, y1, pivot_x, y, angle);
        let tracked = glyphs
            .windows(2)
            .filter(|w| {
                w[0].tracked
                    && (SPACE_KINDS.contains(&w[0].kind) || SPACE_KINDS.contains(&w[1].kind))
            })
            .count() as i64;
        self.runs.push(Run {
            text: s.to_string(),
            role: role.to_string(),
            font: font.to_string(),
            size,
            x0: x0r,
            x1: x1r,
            y,
            angle,
            semantic,
            within,
            truth: truth.map(String::from),
            key,
            sheet: self.sheet.clone(),
            origin: origin.to_string(),
            y0: y0r,
            y1: y1r,
            tracking,
            tracked_spaces: tracked,
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn set(
        &mut self,
        s: &str,
        x: Num,
        y: Num,
        role: &str,
        o: &Opts,
        use_: bool,
    ) -> Result<String, String> {
        let r = resolve(role, o.edition, o.scale, o.font, o.size, o.tracking)?;
        let s = cased(s, r.case);
        let mut semantic = o.semantic.unwrap_or(true);
        if TEXTURE_ROLES.contains(&role) {
            semantic = false;
        }
        let sz = r.size.f();
        let glyphs = self.shape(&s, &r.font, Some(sz), r.tracking, Some(role))?;
        let total = advance(&glyphs);
        let x0 = anchor_x(x, total, o.anchor.unwrap_or("start"));
        let theme = tokens::theme(r.ed);
        let fill = o.fill.unwrap_or(theme.ink);
        let rotate = o.rotate.unwrap_or(Num::I(0));
        self.register(
            &s,
            role,
            &r.font,
            r.size,
            x0,
            x0.add(total),
            y,
            rotate,
            semantic,
            o.within.clone(),
            o.truth,
            o.key.clone(),
            if use_ { "text_use" } else { "text" },
            r.tracking,
            &glyphs,
            x,
        )?;
        let mut out = group_open(fill, r.grade, theme.paper, o.opacity, rotate, x, y);
        let mut pen = x0.f();
        let mut parts: Vec<String> = Vec::new();
        for g in &glyphs {
            pen += g.dx;
            if g.inked() {
                if use_ {
                    let gid = self.def(&r.font, sz, g)?;
                    parts.push(format!(
                        "<use href=\"#{gid}\" x=\"{}\" y=\"{}\"/>",
                        fmt_sz(pen, sz),
                        fmt_sz(y.f() + g.dy, sz)
                    ));
                } else {
                    let face = self.face(&r.font)?;
                    let k = sz / face.font.upm as f64;
                    let ntos_fn: fn(f64) -> String = if sz >= INLINE_INTEGER_FROM {
                        ntos0
                    } else {
                        ntos
                    };
                    let d =
                        face.font
                            .svg_path(g.gid, [k, 0.0, 0.0, -k, pen, y.f() + g.dy], ntos_fn);
                    if !d.is_empty() {
                        parts.push(d);
                    }
                }
            }
            pen += g.adv;
        }
        if use_ {
            out.push_str(&parts.concat());
        } else if !parts.is_empty() {
            out.push_str(&format!("<path d=\"{}\"/>", parts.join(" ")));
        }
        out.push_str("</g>");
        Ok(out)
    }

    pub fn text(
        &mut self,
        s: &str,
        x: Num,
        y: Num,
        role: &str,
        o: &Opts,
    ) -> Result<String, String> {
        self.set(s, x, y, role, o, false)
    }

    pub fn text_use(
        &mut self,
        s: &str,
        x: Num,
        y: Num,
        role: &str,
        o: &Opts,
    ) -> Result<String, String> {
        self.set(s, x, y, role, o, true)
    }

    /// `label()`: text_use under 36 px, inline outlines above.
    pub fn label(
        &mut self,
        s: &str,
        x: Num,
        y: Num,
        role: &str,
        o: &Opts,
    ) -> Result<String, String> {
        let sc = o.scale.unwrap_or("desk");
        let sc = if sc == "desk" || sc == "phone" {
            sc
        } else {
            "desk"
        };
        let spec = tokens::role(sc, role);
        let size = match o.size {
            Some(s) if !s.is_zero() => s.f(),
            _ => spec.map(|r| r.size as f64).unwrap_or(13.0),
        };
        if size >= INLINE_INTEGER_FROM {
            self.text(s, x, y, role, o)
        } else {
            self.text_use(s, x, y, role, o)
        }
    }

    /// `text_width(s, role, ...)` (role form).
    pub fn text_width(&mut self, s: &str, role: &str, o: &Opts) -> Result<f64, String> {
        let r = resolve(role, o.edition, o.scale, o.font, o.size, o.tracking)?;
        let s = cased(s, r.case);
        let g = self.shape(&s, &r.font, Some(r.size.f()), r.tracking, Some(role))?;
        Ok(advance(&g).f())
    }

    pub fn run_records(&self) -> Vec<Value> {
        self.runs.iter().map(run_record).collect()
    }

    /// `exclusions(named=True)` as the build report writes them.
    pub fn exclusions_named(&self) -> Vec<Value> {
        let mut out = Vec::new();
        for r in &self.runs {
            let mut m = Map::new();
            m.insert("name".into(), Value::from(format!("text:{}", r.text)));
            m.insert("x".into(), r.x0.json());
            m.insert("y".into(), r.y0.json());
            m.insert("w".into(), r.x1.sub(r.x0).json());
            m.insert("h".into(), r.y1.sub(r.y0).json());
            out.push(Value::Object(m));
        }
        for (n, x, y, w, h) in &self.exclude {
            let mut m = Map::new();
            m.insert("name".into(), Value::from(n.clone()));
            m.insert("x".into(), x.json());
            m.insert("y".into(), y.json());
            m.insert("w".into(), w.json());
            m.insert("h".into(), h.json());
            out.push(Value::Object(m));
        }
        out
    }

    /// `check_type(edition, scale, sheet)`
    pub fn check_type(&self, edition: &str, scale: &str, sheet: &str) -> Vec<String> {
        let sheet = if sheet.is_empty() {
            if self.sheet.is_empty() {
                None
            } else {
                Some(self.sheet.as_str())
            }
        } else {
            Some(sheet)
        };
        lint_records(&self.run_records(), edition, Some(scale), sheet)
    }

    /// `check_budget()`
    pub fn check_budget(&self) -> Vec<String> {
        let sheet = self.sheet.split('-').next().unwrap_or("");
        let (glyph_defs, size_keys, defs_kb) = match sheet {
            "approaches" => (260, 6, 92),
            "hero" => (160, 6, 56),
            "log" => (160, 6, 48),
            _ => (160, 6, 40),
        };
        let mut errors = Vec::new();
        let n = self.glyph_count();
        if n > glyph_defs {
            errors.push(format!("{n} glyph defs (budget {glyph_defs})"));
        }
        let mut keys: Vec<String> = Vec::new();
        for (gid, _) in &self.glyphs {
            let parts: Vec<&str> = gid.rsplitn(3, '-').collect();
            let k = if parts.len() >= 3 {
                parts[1]
            } else {
                parts[parts.len() - 1]
            };
            if !keys.iter().any(|x| x == k) {
                keys.push(k.to_string());
            }
        }
        if keys.len() > size_keys {
            keys.sort();
            errors.push(format!(
                "{} glyph size keys {} (budget {size_keys})",
                keys.len(),
                repr(&Value::from(keys.clone()))
            ));
        }
        let kb = self.glyph_defs().len() as f64 / 1024.0;
        if kb > defs_kb as f64 {
            errors.push(format!("glyph defs {} KB (budget {defs_kb})", fixed(kb, 0)));
        }
        errors
    }
}

fn rot_bbox(
    x0: Num,
    y0: Num,
    x1: Num,
    y1: Num,
    cx: Num,
    cy: Num,
    deg: Num,
) -> (Num, Num, Num, Num) {
    if deg.is_zero() {
        return (x0, y0, x1, y1);
    }
    let a = deg.f().to_radians();
    let (ca, sa) = (a.cos(), a.sin());
    let (cx, cy) = (cx.f(), cy.f());
    let pts = [
        (x0.f(), y0.f()),
        (x1.f(), y0.f()),
        (x0.f(), y1.f()),
        (x1.f(), y1.f()),
    ];
    let rx: Vec<f64> = pts
        .iter()
        .map(|(px, py)| cx + (px - cx) * ca - (py - cy) * sa)
        .collect();
    let ry: Vec<f64> = pts
        .iter()
        .map(|(px, py)| cy + (px - cx) * sa + (py - cy) * ca)
        .collect();
    let mn = |v: &[f64]| v.iter().copied().fold(f64::INFINITY, f64::min);
    let mx = |v: &[f64]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (
        Num::F(mn(&rx)),
        Num::F(mn(&ry)),
        Num::F(mx(&rx)),
        Num::F(mx(&ry)),
    )
}

fn group_open(
    fill: &str,
    grade: Option<(&str, f64)>,
    paper: &str,
    opacity: Option<f64>,
    rotate: Num,
    x: Num,
    y: Num,
) -> String {
    let mut attrs = vec![format!("fill=\"{fill}\"")];
    if let Some((kind, w)) = grade {
        if kind == "spread" {
            attrs.push(format!("stroke=\"{fill}\""));
            attrs.push(format!("stroke-width=\"{}\"", ntos2(w)));
            attrs.push("paint-order=\"stroke\"".into());
            attrs.push("stroke-linejoin=\"round\"".into());
        } else {
            attrs.push(format!("stroke=\"{paper}\""));
            attrs.push(format!("stroke-width=\"{}\"", ntos2(w)));
            attrs.push("stroke-linejoin=\"round\"".into());
        }
    }
    if let Some(o) = opacity {
        attrs.push(format!("opacity=\"{}\"", float_repr(o)));
    }
    if !rotate.is_zero() {
        attrs.push(format!(
            "transform=\"rotate({} {} {})\"",
            ntos(rotate.f()),
            ntos(x.f()),
            ntos(y.f())
        ));
    }
    format!("<g {}>", attrs.join(" "))
}

fn opt_str(s: &Option<String>) -> Value {
    s.as_ref()
        .map(|v| Value::from(v.clone()))
        .unwrap_or(Value::Null)
}

fn run_record(r: &Run) -> Value {
    let tier = if !r.semantic {
        "texture"
    } else if is_serif(&r.font) && r.size.f() >= 22.0 {
        "scan"
    } else {
        "semantic"
    };
    let mut m = Map::new();
    m.insert("s".into(), Value::from(r.text.clone()));
    m.insert("x0".into(), r.x0.round(1).json());
    m.insert("x1".into(), r.x1.round(1).json());
    m.insert("y".into(), r.y.round(1).json());
    m.insert("y0".into(), r.y0.round(1).json());
    m.insert("y1".into(), r.y1.round(1).json());
    m.insert("size".into(), r.size.json());
    m.insert("font".into(), Value::from(r.font.clone()));
    m.insert(
        "slant".into(),
        Value::from(if is_italic(&r.font) {
            "italic"
        } else {
            "upright"
        }),
    );
    m.insert("role".into(), Value::from(r.role.clone()));
    m.insert("tier".into(), Value::from(tier));
    m.insert("truth".into(), opt_str(&r.truth));
    m.insert("key".into(), opt_str(&r.key));
    m.insert("rot".into(), r.angle.round(1).json());
    m.insert("origin".into(), Value::from(r.origin.clone()));
    m.insert("semantic".into(), Value::from(r.semantic));
    m.insert(
        "within".into(),
        match &r.within {
            Some(w) if !w.is_empty() => Value::Array(w.iter().map(|n| n.json()).collect()),
            _ => Value::Null,
        },
    );
    m.insert("tracked_spaces".into(), Value::from(r.tracked_spaces));
    m.insert("tracking".into(), crate::pyfmt::float_value(r.tracking));
    Value::Object(m)
}

fn num_of(v: &Value, default: f64) -> f64 {
    v.as_f64().unwrap_or(default)
}

/// `lint_records(records, edition, scale, sheet)`
pub fn lint_records(
    records: &[Value],
    edition: &str,
    scale: Option<&str>,
    sheet: Option<&str>,
) -> Vec<String> {
    let (_ed, sc) = norm_edition(edition, scale);
    let allowed: Vec<i64> = if sc == "desk" {
        tokens::SCALE.to_vec()
    } else {
        tokens::SCALE_PHONE.to_vec()
    };
    let (f_sem, f_tex, f_serif) = tokens::floors(sc);
    let mut errors = Vec::new();
    let mut caps = 0;
    for r in records {
        let s = r.get("s").and_then(Value::as_str).unwrap_or("");
        let size = num_of(r.get("size").unwrap_or(&Value::Null), 0.0);
        let font = r.get("font").and_then(Value::as_str).unwrap_or("");
        let role = r.get("role").and_then(Value::as_str).unwrap_or("");
        let origin = r.get("origin").and_then(Value::as_str).unwrap_or("text");
        let semantic = match r.get("semantic") {
            Some(v) => crate::pyv::truthy(v),
            None => r.get("tier").and_then(Value::as_str) != Some("texture"),
        };
        let tag = format!(
            "{role} {} px {}",
            crate::pyfmt::g(size),
            repr(&Value::from(s))
        );
        let on_scale = allowed.iter().any(|a| (size - *a as f64).abs() < 1e-6);
        if !on_scale && origin != "runs-figure" {
            let mut a = allowed.clone();
            a.sort();
            errors.push(format!(
                "size off scale: {tag} (scale {})",
                repr(&Value::from(a))
            ));
        }
        if (size - 176.0).abs() < 1e-6
            && let Some(sh) = sheet
            && !sh.is_empty()
            && sh != "hero"
        {
            errors.push(format!(
                "176 px is hero-only: {tag} on sheet {}",
                repr(&Value::from(sh))
            ));
        }
        if semantic && size < f_sem as f64 - 1e-6 && origin != "runs-figure" {
            errors.push(format!("semantic run below floor {f_sem}: {tag}"));
        }
        if (size - f_tex as f64).abs() < 1e-6 && origin != "sounding" && role != "contour-figure" {
            errors.push(format!("{f_tex} px run not made by sounding(): {tag}"));
        }
        if is_serif(font) && size < f_serif as f64 - 1e-6 {
            errors.push(format!("serif below floor {f_serif}: {tag}"));
        }
        if let Some(w) = r.get("within").filter(|w| crate::pyv::truthy(w)) {
            let wv: Vec<f64> = w
                .as_array()
                .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
                .unwrap_or_default();
            if wv.len() == 4 {
                let (wx, wy, ww, wh) = (wv[0], wv[1], wv[2], wv[3]);
                let x0 = num_of(r.get("x0").unwrap_or(&Value::Null), 0.0);
                let x1 = num_of(r.get("x1").unwrap_or(&Value::Null), 0.0);
                let y = num_of(r.get("y").unwrap_or(&Value::Null), 0.0);
                let y0 = r.get("y0").and_then(Value::as_f64).unwrap_or(y - size);
                let y1 = r.get("y1").and_then(Value::as_f64).unwrap_or(y);
                if x0 < wx - 0.5 || x1 > wx + ww + 0.5 || y0 < wy - 0.5 || y1 > wy + wh + 0.5 {
                    errors.push(format!(
                        "run leaves its box {}: {tag} spans x {}..{} y {}..{}",
                        repr(w),
                        fixed(x0, 0),
                        fixed(x1, 0),
                        fixed(y0, 0),
                        fixed(y1, 0)
                    ));
                }
            }
        }
        let key = r.get("key").and_then(Value::as_str);
        if role == "label-caps" && key != Some("chart-number") && key != Some("folio") {
            caps += 1;
        }
        if r.get("tracked_spaces").and_then(Value::as_i64).unwrap_or(0) > 0 {
            errors.push(format!("tracking on a space: {tag}"));
        }
    }
    if caps > 1 {
        errors.push(format!(
            "{caps} label-caps runs (budget: one per sheet plus the chart number)"
        ));
    }
    errors
}

// ---- ported for sheet: footer ----

impl Typeset {
    /// `exclude(name, x, y, w, h)`: a furniture box the cullers must avoid (reported in `exclusions`).
    pub fn exclude(&mut self, name: &str, x: Num, y: Num, w: Num, h: Num) {
        self.exclude.push((name.to_string(), x, y, w, h));
    }
}

// ---- ported for sheet: soundings ----

/// `_SUBSCRIPT`: a digit's encoded subscript (U+2080-2089); anything else as is.
fn subscript(c: char) -> char {
    match c.to_digit(10) {
        Some(d) => char::from_u32(0x2080 + d).unwrap_or(c),
        None => c,
    }
}

/// Optional arguments of `sounding()` beyond value, x and y.
#[derive(Clone, Default)]
pub struct SoundingOpts<'a> {
    pub sub: Option<&'a str>,
    /// "measured" (the default), "illustrative" or "datum"
    pub truth: Option<&'a str>,
    /// "texture" (the default), "label", ...
    pub role: Option<&'a str>,
    /// "middle" (the default)
    pub anchor: Option<&'a str>,
    pub edition: &'a str,
    pub scale: Option<&'a str>,
    pub fill: Option<&'a str>,
    pub key: Option<String>,
    pub opacity: Option<f64>,
}

impl Typeset {
    /// `sounding(value, x, y, ...)`: a chart sounding through the glyph library, digits upright (measured,
    /// datum) or italic (illustrative); `sub` in the encoded subscript digits (else 0.6x digits dropped 0.15 em);
    /// datum underlined. The run is registered origin="sounding", semantic only for role="label".
    pub fn sounding(
        &mut self,
        value: &str,
        x: Num,
        y: Num,
        o: &SoundingOpts,
    ) -> Result<String, String> {
        let truth = o.truth.unwrap_or("measured");
        if !matches!(truth, "measured" | "illustrative" | "datum") {
            return Err(format!(
                "truth must be measured|illustrative|datum, got {}",
                repr(&Value::from(truth))
            ));
        }
        let role = o.role.unwrap_or("texture");
        let anchor = o.anchor.unwrap_or("middle");
        let (ed, sc) = norm_edition(o.edition, o.scale);
        let italic = truth == "illustrative";
        let r = if role == "label" {
            if italic { "label-italic" } else { "label" }
        } else if role == "texture" || role == "texture-italic" {
            if italic { "texture-italic" } else { "texture" }
        } else {
            role
        };
        let res = resolve(r, ed, Some(sc), None, None, None)?;
        let subs: String = o
            .sub
            .map(|s| s.chars().map(subscript).collect())
            .unwrap_or_default();
        let has_subs = if subs.is_empty() {
            true
        } else {
            let face = self.face(&res.font)?;
            subs.chars()
                .all(|c| face.font.cmap.contains_key(&(c as u32)))
        };
        let theme = tokens::theme(ed);
        let fill = o.fill.unwrap_or(theme.ink);
        let semantic = role == "label";
        let base = Opts {
            fill: Some(fill),
            semantic: Some(semantic),
            truth: Some(truth),
            key: o.key.clone(),
            edition: ed,
            scale: Some(sc),
            opacity: o.opacity,
            ..Default::default()
        };
        let mut out;
        let run_ix;
        if has_subs {
            let s = format!("{value}{subs}");
            out = self.text_use(
                &s,
                x,
                y,
                r,
                &Opts {
                    anchor: Some(anchor),
                    ..base.clone()
                },
            )?;
            run_ix = self.runs.len() - 1;
        } else {
            let sub = o.sub.unwrap_or("");
            let w_main = self.text_width(value, r, &base)?;
            let sub_sz = Num::F(round_n(res.size.f() * 0.6, 1));
            let w_sub = self.text_width(
                sub,
                r,
                &Opts {
                    size: Some(sub_sz),
                    ..base.clone()
                },
            )?;
            let x0 = anchor_x(x, Num::F(w_main + w_sub), anchor);
            out = self.text_use(value, x0, y, r, &base)?;
            run_ix = self.runs.len() - 1;
            out += &self.text_use(
                sub,
                Num::F(x0.f() + w_main),
                Num::F(y.f() + 0.15 * res.size.f()),
                r,
                &Opts {
                    semantic: Some(false),
                    truth: None,
                    key: None,
                    size: Some(sub_sz),
                    ..base.clone()
                },
            )?;
            if let Some(last) = self.runs.last_mut() {
                last.origin = "sounding".into();
            }
            let run = &mut self.runs[run_ix];
            run.x1 = Num::F(x0.f() + w_main + w_sub);
            run.text = format!("{value}{subs}");
        }
        let run = &mut self.runs[run_ix];
        run.origin = "sounding".into();
        if truth == "datum" {
            let yy = y.f() + 1.0;
            let op = match o.opacity {
                Some(v) => format!(" opacity=\"{}\"", float_repr(v)),
                None => String::new(),
            };
            out += &format!(
                "<path d=\"M{} {}H{}\" stroke=\"{fill}\" stroke-width=\".8\" fill=\"none\"{op}/>",
                ntos(run.x0.f()),
                ntos(yy),
                ntos(run.x1.f())
            );
        }
        Ok(out)
    }
}

// ---- ported for sheet: approaches ----

impl Typeset {
    /// `exclusions()`: the boxes (x, y, w, h) of every text run, then every `exclude()`d piece of furniture.
    pub fn exclusions(&self) -> Vec<(f64, f64, f64, f64)> {
        let mut out: Vec<(f64, f64, f64, f64)> = self
            .runs
            .iter()
            .map(|r| (r.x0.f(), r.y0.f(), r.x1.sub(r.x0).f(), r.y1.sub(r.y0).f()))
            .collect();
        out.extend(
            self.exclude
                .iter()
                .map(|(_, x, y, w, h)| (x.f(), y.f(), w.f(), h.f())),
        );
        out
    }
}
