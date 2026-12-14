//! Port of the `Readme` unit tests in the original `tests/test_pipeline.py` (against `scripts/render_readme.py`).
//! The byte-level parity over generated cases lives in `readme_parity.rs`; these are the named behaviour checks.

use bsr::pyv::{get, split_ws, to_str, truthy};
use bsr::readme::{self, Env, NOTICES_ON_PAGE, SHEETS};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::path::Path;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn env() -> Env<'static> {
    Env {
        root: root(),
        repo_root: root(),
    }
}

/// `setUp`: the committed chart.toml and the pinned tests/fixtures/stats.json (as the Python; the live
/// assets/stats.json is rewritten weekly, so assertions on its values would break every week).
fn load() -> (Value, Value) {
    readme::load(
        &root().join("chart.toml"),
        &root().join("tests").join("fixtures").join("stats.json"),
    )
    .unwrap()
}

fn figs(stats: &Value, cfg: &Value) -> Map<String, Value> {
    readme::figures(stats, cfg).unwrap()
}

fn main_of(tmpl: &str, cfg: &Value, stats: &Value) -> String {
    let mut warnings = Vec::new();
    readme::render(tmpl, cfg, stats, &env(), false, &mut warnings).unwrap()
}

/// Python's `dict(base, key=value)`.
fn with(base: &Value, key: &str, v: Value) -> Value {
    let mut b = base.clone();
    b[key] = v;
    b
}

fn without(base: &Value, key: &str) -> Value {
    let mut b = base.clone();
    b.as_object_mut().unwrap().remove(key);
    b
}

/// Python: `survey_block(stats)` with figs None falls back to `figures(stats, {})`.
fn survey(stats: &Value) -> String {
    readme::survey_block(stats, &readme::figures(stats, &json!({})).unwrap()).unwrap()
}

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn picture_order() {
    let (cfg, _) = load();
    let hero = readme::picture("hero", &cfg, "A \"boat\" & co").unwrap();
    let hero_lines: Vec<&str> = hero.lines().collect();
    assert_eq!(hero_lines.len(), 10);
    let re = Regex::new(r"/hero-([\w-]+)\.svg").unwrap();
    let order: Vec<String> = hero_lines[1..hero_lines.len() - 1]
        .iter()
        .map(|l| re.captures(l).unwrap()[1].to_string())
        .collect();
    assert_eq!(
        order,
        names(&[
            "phone-still-night",
            "phone-still-day",
            "phone-night",
            "phone-day",
            "still-night",
            "still-day",
            "night",
            "day"
        ])
    );
    assert!(hero_lines[hero_lines.len() - 2].contains("alt=\"A &quot;boat&quot; &amp; co\""));
    // no pixel height: GitHub's markdown CSS keeps it while it narrows the width (letterboxed sheet)
    assert!(!hero.contains("height="));
    assert!(hero_lines[hero_lines.len() - 2].contains("width=\"100%\""));

    let log = readme::picture("log", &cfg, "x").unwrap();
    let log_lines: Vec<&str> = log.lines().collect();
    assert_eq!(log_lines.len(), 8);
    assert!(
        log_lines[1]
            .starts_with("<source media=\"(max-width: 767px) and (prefers-color-scheme: dark)\"")
    );
    assert!(log_lines[log_lines.len() - 2].starts_with("<img src=\"https://raw.githubusercontent.com/BenjaminSRussell/BenjaminSRussell/chart/assets/v9/log-day.svg\""));
}

#[test]
fn blocks_and_inline_are_idempotent() {
    let (cfg, stats) = load();
    let tmpl = "<!-- picture:footer:start -->old<!-- picture:footer:end -->\n\
                <!-- position:start — note kept -->\n<p>⟨role⟩</p>\n<!-- position:end -->\n\
                <!-- figures:start -->\n<!-- figures:end -->\n\
                <!-- instruments:start -->x<!-- instruments:end -->\n\
                <!-- notices:start -->\n<!-- notices:end -->\n\
                <sub>since <!-- n:account_since -->?<!-- /n --> · <!-- n:repo_count -->0<!-- /n --></sub>\n\
                <picture><img src=\"https://x/main/assets/hero-light.svg\"></picture>\n";
    let once = main_of(tmpl, &cfg, &stats);
    assert_eq!(main_of(&once, &cfg, &stats), once);
    assert!(
        once.contains("<!-- position:start — note kept -->\n<!-- position:end -->"),
        "empty position omits the slot"
    );
    assert!(!once.contains('⟨'));
    // account_since is null without a dated GraphQL fetch
    let f = figs(&stats, &cfg);
    assert!(once.contains(&format!(
        "<!-- n:account_since -->{}<!-- /n -->",
        to_str(&f["account_since"])
    )));
    assert!(once.contains("<!-- n:repo_count -->21<!-- /n -->"));
    assert!(
        once.contains("<!-- picture:hero:start -->\n<picture>\n<source media="),
        "bare pictures are wrapped"
    );
    assert!(once.contains("1. **Boring under load.**"));
    assert!(
        once.contains("<!-- instruments:start -->\n<!-- instruments:end -->"),
        "v9.1: the sheet shows it, no mirror"
    );
    assert!(
        once.contains("/footer-still-day.svg"),
        "a picture block the README carries is written"
    );
    assert!(
        !once.contains("/soundings-day.svg"),
        "a picture block the README does not carry is not"
    );
}

#[test]
fn notices_first_four_and_no_release_line() {
    let (cfg, _) = load();
    let block = readme::notices_block(&cfg, NOTICES_ON_PAGE).unwrap();
    let rows: Vec<&str> = block.lines().filter(|r| !r.trim().is_empty()).collect();
    assert_eq!(rows.len(), 4, "{block}");
    assert!(rows[0].starts_with("1. **Boring under load.**"));
    assert!(rows[3].starts_with("4. **Parse, don't pattern-match.**"));
    assert!(!block.contains("The surface is part of the system"));
    assert!(!block.contains("editions"));
    assert!(!block.contains("pypi.org"));
}

#[test]
fn provenance_line_is_from_stats_only() {
    // D5 / F3.4: measured when, from how many clones, my commits on their default branches, the bulk-edit days
    // named and defined; the agent share and the agent-authored commits; no commit total, no instruments.
    let (cfg, stats) = load();
    let f = figs(&stats, &cfg);
    let block = readme::survey_block(&stats, &f).unwrap();
    assert!(
        block.starts_with(&format!(
            "<sub>Measured {} from clones of {} public repositories, my commits on their default branches",
            to_str(&f["taken"]),
            to_str(&f["repo_count"])
        )) && block.ends_with(" · regenerated weekly.</sub>"),
        "{block}"
    );
    for figure in ["commits", "all_hands", "calendar_total"] {
        // a null figure is not printed anywhere, so there is nothing to look for
        if truthy(get(&stats, figure)) {
            assert!(
                !block.contains(&readme::fmt_n(get(&stats, figure))),
                "{figure}"
            );
        }
    }
    let cot = get(&stats, "coauthored_total");
    let agent_commits = format!("{} commits", to_str(get(cot, "agent")));
    for word in [
        "all hands",
        "calendar",
        "surveyed",
        "instruments",
        "GraphQL",
        "clones live",
        "Data</b>",
        "sweep",
        "author's commits",
        agent_commits.as_str(),
    ] {
        assert!(!block.contains(word), "{word}");
    }
    if truthy(get(&stats, "sweep_dates")) || truthy(get(&stats, "sweeps")) {
        assert!(block.contains("; bulk-edit days ("));
        assert!(
            block
                .contains(", when one change touched most repositories) are left out of the chart")
        );
    }
    assert_eq!(
        block.contains("% of my commits carry an AI co-author trailer"),
        cot.as_object()
            .is_some_and(|o| o.contains_key("agent_share"))
    );
    let agent_written =
        block.contains("written by coding agents") || block.contains("written by a coding agent");
    assert_eq!(
        agent_written,
        truthy(get(get(&stats, "agent_authored"), "total"))
    );

    // F3.4's own example, from a fixture carrying the keys the data builder adds
    let full = json!({
        "taken": "2026-10-09",
        "repo_count": 21,
        "commits": 2032,
        "sweep_dates": ["2025-11-10", "2025-11-09", "2026-10-07", "2026-10-01"],
        "coauthored_total": {"count": 502, "share": 0.247, "agent": 63, "agent_share": 0.031,
                             "names": {"Claude Sonnet 5": 45}},
        "agent_authored": {"total": 297, "names": {"google-labs-jules[bot]": 125, "Claude": 172}}
    });
    assert_eq!(
        survey(&full),
        "<sub>Measured 9 Oct 2026 from clones of 21 public repositories, my commits on their default branches; \
         bulk-edit days (9–10 Nov 2025, 1 and 7 Oct 2026, when one change touched most repositories) are left \
         out of the chart · 3\u{a0}% of my commits carry an AI co-author trailer; 297 more were written by \
         coding agents (Claude, jules) and are not counted as mine · regenerated weekly.</sub>"
    );
    assert!(!survey(&full).contains("2,032"), "no commit total");

    let no_share = with(
        &full,
        "coauthored_total",
        json!({"count": 502, "agent": 63}),
    );
    assert_eq!(
        readme::agent_clause(&no_share),
        "297 commits were written by coding agents (Claude, jules) and are not counted as mine"
    );
    let no_agents = without(&full, "agent_authored");
    assert_eq!(
        readme::agent_clause(&no_agents),
        "3\u{a0}% of my commits carry an AI co-author trailer"
    );
    assert_eq!(readme::agent_clause(&json!({})), "");
    let tiny = with(&full, "coauthored_total", json!({"agent_share": 0.004}));
    assert_eq!(
        readme::agent_clause(&tiny).split(';').next().unwrap(),
        "under 1\u{a0}% of my commits carry an AI co-author trailer"
    );
    let zero = with(&full, "coauthored_total", json!({"agent_share": 0}));
    assert_eq!(
        readme::agent_clause(&zero).split(';').next().unwrap(),
        "none of my commits carry an AI co-author trailer"
    );
    let one = with(
        &full,
        "agent_authored",
        json!({"total": 1, "names": ["Claude Sonnet 5"]}),
    );
    assert_eq!(
        readme::agent_clause(&one).split("; ").nth(1).unwrap(),
        "1 more was written by a coding agent (Claude) and is not counted as mine"
    );
    let zero_agents = with(
        &no_share,
        "agent_authored",
        json!({"total": 0, "names": {}}),
    );
    assert_eq!(
        readme::agent_clause(&zero_agents),
        "",
        "zero agent commits, no half"
    );

    let shorts: Vec<String> = [
        "google-labs-jules[bot]",
        "Claude",
        "Claude Haiku 4.5",
        "other[bot]",
    ]
    .iter()
    .map(|n| readme::agent_short(&json!(n)))
    .collect();
    assert_eq!(shorts, names(&["jules", "Claude", "Claude", "other"]));
    assert_eq!(
        readme::fmt_days(&[
            json!("2026-03-01"),
            json!("2026-03-02"),
            json!("2026-03-03"),
            json!("2026-03-09"),
            json!("2026-05-20")
        ])
        .unwrap(),
        "1–3 and 9 Mar 2026, 20 May 2026"
    );

    // a thin stats.json prints only what it holds; nothing is guessed
    let thin = survey(&json!({"taken": "2026-10-07", "commits": 12, "repo_count": 2}));
    assert_eq!(
        thin,
        "<sub>Measured 7 Oct 2026 from clones of 2 public repositories, my commits on their default \
         branches · regenerated weekly.</sub>"
    );
    assert_eq!(survey(&json!({})), "");
    let failed = survey(&json!({"taken": "2026-10-07", "repo_count": 2,
                "provenance": {"mode": "cache-failed", "failed_at": "2026-10-11T06:20:00Z"}}));
    assert!(
        failed.contains(
            " · the last run failed on 11 Oct 2026; these figures are from the run before · "
        ),
        "{failed}"
    );
}

#[test]
fn facts_block_prints_only_present_keys() {
    // D4 / F3.3: one plain italic line under a flagship; an absent key is omitted, never estimated.
    let (cfg, stats) = load();
    let full = json!({"repos": [
        {"name": "Rust-sitemap", "aliases": ["rustmapper"],
         "manifest": {"files": ["Cargo.toml"],
                      "deps": ["clap", "rkyv", "rkyv_derive", "redb", "reqwest", "tokio", "serde"]},
         "tests": 3, "test_functions": 115, "workflows": 1, "main_language": "Rust",
         "ci": {"workflow": "CI", "conclusion": "success", "date": "2026-10-07", "url": "https://x",
                "recent": ["success"]},
         "lines": {"Rust": 16234, "Python": 412}, "last_ns": "2026-08-08"},
        {"name": "Scrapy", "tests": 257, "workflows": 5,
         "ci": {"workflow": "CI/CD", "conclusion": "failure", "date": "2026-10-08", "stale": true},
         "lines": {"Python": 69120, "Rust": 1003}, "main_language": "Python", "last_ns": null}
    ]});
    assert_eq!(
        readme::facts_block(&full, "rustmapper", Some(&cfg)).unwrap(),
        "*Built on tokio, redb, rkyv, reqwest, clap · 115 tests · CI passed 7 Oct 2026 · 16k lines of Rust · \
         last commit 8 Aug 2026*"
    );
    // no test_functions, no tests item (a file count reads wrong for inline Rust tests); stale CI says so
    assert_eq!(
        readme::facts_block(&full, "Scrapy", None).unwrap(),
        "*CI failed 8 Oct 2026 (last known run) · 69k lines of Python*"
    );
    assert_eq!(readme::facts_block(&full, "nowhere", None).unwrap(), "");
    assert_eq!(
        readme::facts_block(
            &json!({"repos": [{"name": "Scrapy", "commits": 900, "tests": 257}]}),
            "Scrapy",
            None
        )
        .unwrap(),
        "",
        "no D2 keys the line prints, no line"
    );
    assert_eq!(
        readme::facts_block(
            &json!({"repos": [{"name": "x", "test_functions": 1}]}),
            "x",
            None
        )
        .unwrap(),
        "*1 test*"
    );
    assert_eq!(
        readme::facts_block(
            &json!({"repos": [{"name": "x", "workflows": 2}]}),
            "x",
            None
        )
        .unwrap(),
        "*2 CI workflows*",
        "workflows without a CI result"
    );
    let lang = json!({"repos": [{"name": "x", "lines": {"Python": 900, "Rust": 2000}, "main_language": "Python"}]});
    assert_eq!(
        readme::facts_block(&lang, "x", None).unwrap(),
        "*900 lines of Python*",
        "main_language wins over the largest"
    );
    assert_eq!(
        readme::facts_block(
            &json!({"repos": [{"name": "x", "lines": {"Python": 900, "Rust": 2000}}]}),
            "x",
            None
        )
        .unwrap(),
        "*2k lines of Rust*"
    );

    // Built on: chart.toml [facts] built_on in its order, only where the manifest has it; else the first five non-helpers
    let fcfg = json!({"facts": {"built_on": {"Scrapy": ["deltalake", "Redis", "psycopg2", "prometheus_client", "not-in-manifest"]}}});
    let scrapy = json!({"repos": [{"name": "Scrapy", "manifest": {"deps": ["scrapy", "redis", "psycopg2-binary", "deltalake", "prometheus-client"]}}]});
    assert_eq!(
        readme::facts_block(&scrapy, "Scrapy", Some(&fcfg)).unwrap(),
        "*Built on deltalake, Redis, psycopg2, prometheus_client*",
        "case and -/_ ignored, a -binary build matches, an absent name is skipped"
    );
    let helpers = json!({"repos": [{"name": "Rust-sitemap", "manifest": {"files": ["Cargo.toml"], "deps": [
        "clap", "rkyv", "rkyv_derive", "redb", "serde-derive", "reqwest", "tokio_macros", "tokio-macros", "tokio", "url"]}}]});
    assert_eq!(
        readme::facts_block(&helpers, "Rust-sitemap", None).unwrap(),
        "*Built on clap, rkyv, redb, reqwest, tokio*"
    );
    assert_eq!(
        readme::facts_block(
            &json!({"repos": [{"name": "x", "manifest": {"deps": ["derive", "macros"]}}]}),
            "x",
            None
        )
        .unwrap(),
        "*Built on derive, macros*",
        "a crate named only 'derive' is not a helper"
    );

    // every name chart.toml lists is in the committed manifest, so the configured line prints in full
    let built_on = get(get(&cfg, "facts"), "built_on").as_object().unwrap();
    for (repo, wanted) in built_on {
        let wanted: Vec<&str> = wanted
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let r = readme::repo_of(&stats, repo).unwrap();
        let r = r.unwrap_or_else(|| panic!("{repo}"));
        let deps: Vec<String> = get(get(&r, "manifest"), "deps")
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        for name in &wanted {
            assert!(
                readme::in_manifest(name, &deps),
                "{repo}: {name} is not in its manifest"
            );
        }
        let line = readme::facts_block(&stats, repo, Some(&cfg)).unwrap();
        assert!(
            line.starts_with(&format!("*Built on {} · ", wanted.join(", "))),
            "{line}"
        );
    }

    // the committed stats.json: each printed figure is the file's own
    for name in ["Scrapy", "Rust-sitemap"] {
        let r = readme::repo_of(&stats, name).unwrap().unwrap();
        let live = readme::facts_block(&stats, name, Some(&cfg)).unwrap();
        assert!(
            live.starts_with('*') && live.ends_with('*') && !live.contains("<sub>"),
            "{live}"
        );
        assert!(!live.contains("test file"));
        assert!(!live.contains("last worked"));
        if bsr::pyv::is_int(get(&r, "test_functions")) {
            let n = get(&r, "test_functions").as_i64().unwrap() as i128;
            assert!(
                live.contains(&format!(" · {} · ", readme::plural(n, "test"))),
                "{name}"
            );
        }
        if get(get(&r, "ci"), "conclusion") == "success" {
            assert!(live.contains(&format!(
                "CI passed {}",
                readme::fmt_date(get(get(&r, "ci"), "date"), false)
            )));
        }
        if truthy(get(&r, "last_ns")) {
            assert!(
                live.ends_with(&format!(
                    " · last commit {}*",
                    readme::fmt_date(get(&r, "last_ns"), false)
                )),
                "{live}"
            );
        }
    }

    let tmpl = "<!-- facts:Rust-sitemap:start -->\nold\n<!-- facts:Rust-sitemap:end -->\n\
                <!-- facts:Scrapy:start -->\n<!-- facts:Scrapy:end -->\n\
                <!-- facts:nowhere:start -->x<!-- facts:nowhere:end -->\n";
    let once = main_of(tmpl, &cfg, &full);
    assert!(once.contains(
        "<!-- facts:Rust-sitemap:start -->\n*Built on tokio, redb, rkyv, reqwest, clap · 115 tests"
    ));
    assert!(once.contains("<!-- facts:Scrapy:start -->\n*CI failed"));
    assert!(
        once.contains("<!-- facts:nowhere:start -->\n<!-- facts:nowhere:end -->"),
        "an unknown repository prints nothing"
    );
    assert_eq!(main_of(&once, &cfg, &full), once);
    assert_eq!(readme::fmt_k(950), "950");
    assert_eq!(readme::fmt_k(1_300_000), "1.3M");
}

#[test]
fn page_sheets_and_position_inline() {
    let (cfg, _) = load();
    assert_eq!(
        readme::page_sheets("<!-- picture:footer:start -->\n<!-- picture:hero:start -->"),
        names(&["hero", "footer"])
    );
    assert!(readme::page_sheets("no pictures").is_empty());
    let mut with_pos = cfg.clone();
    with_pos["position"] = json!({"text": "open to work · UTC−5"});
    assert_eq!(
        readme::position_block(&with_pos),
        "<i>open to work · UTC−5</i><br>"
    );
    assert_eq!(
        readme::position_block(&cfg),
        "",
        "chart.toml's position is empty today"
    );
    let license = readme::license_block(root());
    assert!(license.contains("License"));
    assert!(license.ends_with(" · how it's built → [DESIGN.md](DESIGN.md)</sub>"));
    assert!(license.starts_with("<sub>"));
}

#[test]
fn committed_readme_is_the_one_chart_page() {
    // D1/D8: the README carries the hero's picture block and no other sheet, in the decided order.
    let text = std::fs::read_to_string(root().join("README.md")).unwrap();
    assert_eq!(readme::page_sheets(&text), names(&["hero"]));
    for sheet in ["soundings", "approaches", "log", "instruments", "footer"] {
        assert!(!text.contains(&format!("/{sheet}-day.svg")), "{sheet}");
    }
    let order = [
        "<!-- picture:hero:end -->",
        "<!-- position:start",
        "<a href=\"https://github.com/BenjaminSRussell/Rust-sitemap\"><b>rustmapper</b></a>",
        "<!-- contact:start",
        "**Ben Russell builds**",
        "**Languages**",
        "**Stack**",
        "**[rustmapper](https://github.com/BenjaminSRussell/Rust-sitemap)** is a concurrent sitemap crawler",
        "<!-- n:edition_version -->",
        "<!-- facts:Rust-sitemap:start -->",
        "pip install rustmapper",
        "- Prebuilt wheel for Apple silicon",
        "**[Scrapy](https://github.com/BenjaminSRussell/Scrapy)** is a multi-stage",
        "<!-- facts:Scrapy:start -->",
        "**Also**",
        "<summary>15 more repositories",
        "**Working rules**",
        "<!-- notices:start -->",
        "4. **Parse, don't pattern-match.**",
        "Found a mistake? [Open an issue]",
        "<!-- survey:start -->",
        "<sub>Measured ",
        " · regenerated weekly.</sub>",
        "<!-- license:start -->",
        "**License**",
        "[DESIGN.md](DESIGN.md)",
    ];
    let positions: Vec<usize> = order
        .iter()
        .map(|m| text.find(m).unwrap_or_else(|| panic!("{m}")))
        .collect();
    assert!(
        positions.windows(2).all(|w| w[0] <= w[1]),
        "the page's blocks are out of D8's order"
    );
    for gone in [
        "## Soundings",
        "## Approaches",
        "## Ship's log",
        "## Instruments",
        "<summary><b>Colophon</b>",
        "5. **The surface",
        "editions:",
        "<!-- figures:start",
        "<!-- instruments:start",
        "<!-- log_lede:start",
        // v11: the text is written straight; the theme lives in the image only
        "survey vessel",
        "Other waters",
        "Below the waterline",
        "Notices to mariners",
        "Survey log",
        "wrong depth",
        "all hands",
        "mark in the channel",
        "leaves the harbor",
        "sheets and copy",
        "redraw",
        // round 5, D3: the real name, no worker figure until the repository agrees with itself, no "provisional"
        "**Other repositories**",
        "256 and 1,024",
        "provisional",
        "pre-1.0",
        "<b>Data</b>",
        // round 5, F3: the role caption repeats the sheet; no generated-by footer; facts in plain italic
        "Crawl and data infrastructure · Python and Rust",
        "Generated from my repositories",
        "test files",
        "last worked",
        "<sub>Built on",
    ] {
        assert!(!text.contains(gone), "{gone}");
    }
    // the hero's alt is the hero builder's
    let hero_block =
        Regex::new(r"(?s)<!--\s*picture:hero:start\b.*?picture:hero:end\s*-->").unwrap();
    let body = hero_block.replace_all(&text, "");
    assert!(
        !body.contains("Scrapy Harbor"),
        "D3: the project is Scrapy; 'Scrapy Harbor' was coined for the v8 chart"
    );
}

#[test]
fn figures_from_v1_and_v2() {
    let (cfg, stats) = load();
    let live = figs(&stats, &cfg); // whatever stats.json holds today
    let commits = to_str(&live["commits"]);
    let comma = Regex::new(r"^\d{1,3}(,\d{3})*$").unwrap();
    assert!(comma.is_match(&commits), "{commits}");
    assert!(to_str(&live["repo_count"]).parse::<i64>().unwrap() > 0);
    let taken = Regex::new(r"^\d{1,2} [A-Z][a-z]{2} \d{4}$").unwrap();
    assert!(
        taken.is_match(&to_str(&live["taken"])),
        "{}",
        to_str(&live["taken"])
    );

    let v1 = figs(
        &json!({"commits": 1828, "repos": vec![json!({}); 21], "since": "Oct 2024",
                "updated": "2026-10-07", "seeded": true}),
        &cfg,
    );
    assert_eq!(
        (
            to_str(&v1["commits"]),
            to_str(&v1["repo_count"]),
            to_str(&v1["account_since"]),
            to_str(&v1["taken"])
        ),
        (
            "1,828".into(),
            "21".into(),
            "Oct 2024".into(),
            "7 Oct 2026".into()
        )
    );
    let v2 = figs(
        &json!({"repo_count": 24, "commits": 1700, "account_since": "2024-10-03",
                "taken": "2026-10-07", "updated_at": "2026-10-07T06:34:12Z"}),
        &cfg,
    );
    assert_eq!(
        (
            to_str(&v2["commits"]),
            to_str(&v2["repo_count"]),
            to_str(&v2["account_since"]),
            to_str(&v2["taken"]),
            to_str(&v2["taken_time"])
        ),
        (
            "1,700".into(),
            "24".into(),
            "Oct 2024".into(),
            "7 Oct 2026".into(),
            "06:34 UTC".into()
        )
    );
}

#[test]
fn alts_within_budget() {
    let (cfg, stats) = load();
    let f = figs(&stats, &cfg);
    // every sheet the build knows, on the page or built on request
    for sheet in SHEETS {
        let alt = readme::alt_for(sheet, &stats, &cfg, &f, false, &env()).unwrap();
        assert!(!alt.is_empty(), "{sheet}");
        let words = split_ws(&alt);
        assert!(words.len() <= 25, "{sheet}: {alt}");
        assert_ne!(words[0].to_lowercase(), "the", "{sheet}");
    }
    assert_eq!(
        get(get(&cfg, "alt"), "alt_poem").as_array().unwrap().len(),
        SHEETS.len()
    );
}
