//! Port of `scripts/tokens.py`: themes, line weights, roles, motion and budget tokens.

pub struct Theme {
    pub edition: &'static str,
    pub paper: &'static str,
    pub paper_log: &'static str,
    pub land: &'static str,
    pub ink: &'static str,
    pub ink2: &'static str,
    pub muted: &'static str,
    pub shallow_a: &'static str,
    pub shallow_b: &'static str,
    pub accent: &'static str,
    pub ok: &'static str,
    pub flare: &'static str,
    pub light_core: &'static str,
    pub hair: &'static str,
    pub unsurveyed: &'static str,
}

pub static DAY: Theme = Theme {
    edition: "day",
    paper: "#F4EEE1",
    paper_log: "#F8EEDB",
    land: "#E9DFCA",
    ink: "#1B2A41",
    ink2: "#34465F",
    muted: "#56657B",
    shallow_a: "#D8E7F1",
    shallow_b: "#BEDAEC",
    accent: "#D73626",
    ok: "#227A48",
    flare: "#C81392",
    light_core: "#F8F5EE",
    hair: "#CDC3AE",
    unsurveyed: "#34465F",
};

pub static NIGHT: Theme = Theme {
    edition: "night",
    paper: "#0F1A2B",
    paper_log: "#121C30",
    land: "#263040",
    ink: "#BBC5D1",
    ink2: "#98A7BF",
    muted: "#8894A6",
    shallow_a: "#12325A",
    shallow_b: "#1A4470",
    accent: "#FF6853",
    ok: "#45E499",
    flare: "#FF5ACD",
    light_core: "#F8F5EE",
    hair: "#2A3A55",
    unsurveyed: "#8894A6",
};

pub fn theme(ed: &str) -> &'static Theme {
    if ed == "night" { &NIGHT } else { &DAY }
}

/// Line weights `W` (px in 1280-space).
pub fn weight(key: &str) -> Option<f64> {
    match key {
        "HAIR" => Some(0.8),
        "PEN" => Some(1.3),
        "LINE" => Some(2.1),
        "BRUSH" => Some(3.4),
        _ => None,
    }
}

pub const NIGHT_WEIGHT: f64 = 1.2;

pub fn dash(key: &str) -> Option<&'static str> {
    match key {
        "DANGER" => Some("0.1 {g}"),
        "COURSE" => Some("0.1 7"),
        "TRACK" => Some("1 5"),
        "PECK" => Some("4 4"),
        "LIMIT" => Some("1.5 4"),
        "APPROX" => Some("3 3"),
        "RESTRICT" => Some("6 3"),
        _ => None,
    }
}

pub const SCALE: [i64; 10] = [16, 19, 25, 32, 41, 53, 68, 88, 141, 176];
pub const SCALE_PHONE: [i64; 5] = [18, 26, 30, 40, 132];

/// (semantic, texture, serif) floors per scale.
pub fn floors(scale: &str) -> (i64, i64, i64) {
    if scale == "phone" {
        (26, 18, 30)
    } else {
        (19, 16, 25)
    }
}

/// role → (font key, size, tracking, case, grade)
#[derive(Clone, Copy)]
pub struct Role {
    pub font: &'static str,
    pub size: i64,
    pub tracking: f64,
    pub case: &'static str,
    pub grade: &'static str,
}

const fn r(
    font: &'static str,
    size: i64,
    tracking: f64,
    case: &'static str,
    grade: &'static str,
) -> Role {
    Role {
        font,
        size,
        tracking,
        case,
        grade,
    }
}

pub static DESK: &[(&str, Role)] = &[
    ("display", r("serif", 176, -3.0, "mixed", "none")),
    ("figure", r("serif", 141, -2.0, "figures", "none")),
    ("figure-2", r("serif", 68, -1.0, "figures", "none")),
    ("thesis", r("serif-italic", 41, -0.2, "mixed", "none")),
    ("title", r("serif", 41, -1.0, "mixed", "grade")),
    ("sea-name", r("serif-italic", 41, 0.0, "mixed", "grade")),
    ("place-water", r("serif-italic", 25, 0.0, "mixed", "grade")),
    ("place-land", r("serif", 25, 0.0, "mixed", "grade")),
    ("note", r("serif-italic", 25, 0.0, "mixed", "grade")),
    ("label", r("cond", 19, 0.0, "mixed", "none")),
    ("label-italic", r("cond-italic", 19, 0.0, "mixed", "none")),
    ("label-caps", r("cond", 19, 1.6, "caps", "none")),
    ("texture", r("cond", 16, 0.0, "figures", "none")),
    (
        "texture-italic",
        r("cond-italic", 16, 0.0, "figures", "none"),
    ),
    ("machine", r("plex", 19, 0.0, "typed", "none")),
    ("machine-strong", r("plex-medium", 19, 0.0, "typed", "none")),
    ("contour-figure", r("cond", 16, 0.0, "figures", "none")),
];

pub static PHONE: &[(&str, Role)] = &[
    ("display", r("serif", 132, -2.0, "mixed", "none")),
    ("thesis", r("serif-italic", 40, -0.2, "mixed", "none")),
    ("title", r("serif", 30, -0.5, "mixed", "grade")),
    ("place-land", r("serif", 30, 0.0, "mixed", "grade")),
    ("place-water", r("serif-italic", 30, 0.0, "mixed", "grade")),
    ("label", r("cond", 26, 0.0, "mixed", "none")),
    ("label-italic", r("cond-italic", 26, 0.0, "mixed", "none")),
    ("label-caps", r("cond", 26, 1.0, "caps", "none")),
    ("texture", r("cond", 18, 0.0, "figures", "none")),
    (
        "texture-italic",
        r("cond-italic", 18, 0.0, "figures", "none"),
    ),
    ("machine", r("plex", 26, 0.0, "typed", "none")),
    ("machine-strong", r("plex-medium", 26, 0.0, "typed", "none")),
    ("figure", r("serif", 132, -2.0, "figures", "none")),
];

pub fn roles(scale: &str) -> &'static [(&'static str, Role)] {
    if scale == "phone" { PHONE } else { DESK }
}

pub fn role(scale: &str, name: &str) -> Option<Role> {
    roles(scale)
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, r)| *r)
}

/// `NIGHT_LIGHT_CUTS`
pub fn night_cut(font: &str) -> &str {
    match font {
        "cond" => "cond-light",
        "plex" => "plex-light",
        f => f,
    }
}

/// `GRADE[ed]`
pub fn grade(ed: &str) -> (&'static str, f64) {
    if ed == "night" {
        ("choke", 0.18)
    } else {
        ("spread", 0.22)
    }
}

pub const LOOP_PERIODS: [f64; 6] = [1.0, 4.0, 10.0, 15.0, 30.0, 96.0];
pub const QUANTUM: f64 = 0.5;
pub const PAGE_PERIOD: f64 = 96.0;

/// `BUDGETS` (KB and element counts).
pub const SVG_KB: usize = 300;
pub const GZ_KB: usize = 100;
pub const ELEMENTS: usize = 3000;
pub const PHONE_SVG_KB: usize = 120;
