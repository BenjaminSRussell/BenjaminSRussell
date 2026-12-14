//! Port of `tests/test_data.py` (classes Identity, CommitDays, Derive, Validate, Instruments, Tree, LogSim,
//! Plugins, LivePath) to the `bsr` library. Test names are the Python method names without the `test_`
//! prefix; none clash across classes.
//!
//! The Python fixture used the owner's real addresses. Here every address is a fake (`*@example.invalid`), and
//! the owner's own addresses are read at run time from chart.toml through `default_identity()`, as
//! src/stats/mod.rs does. That changes nothing the tests check: the fixture's author is matched by name.
//!
//! Python-only mechanisms and how they map:
//! - `Tree.test_rest_runs_reads_main_push_runs` monkeypatched `github._rest`; the port injects the same fake
//!   through `rest_runs_with`, the function the Rust `rest_runs` wraps.
//! - `Instruments.test_fetch_itemises_the_window` passed `gql=fake_gql`; the port passes it to `fetch_at`, with
//!   `now` pinned to the fixture's day (the Python read the clock; any day in 2026 gives the same three years).
//! - `Instruments.test_calendar_finding_names_what_is_compared` and `Plugins.test_checks_run_on_fixture` passed
//!   a bare dict as the check context; the port builds the real `Ctx` with `make_ctx` and overrides `stats`,
//!   `log` and `today`.
//!
//! Not ported: nothing. Every Python test has a Rust counterpart below.

use bsr::check::{self, Ctx};
use bsr::claims::{cited, claims, duration_s, job_interval, upright_ok, verify_scrape_interval};
use bsr::date::Date;
use bsr::logsim;
use bsr::model;
use bsr::pyops::eq;
use bsr::stats::derive::{self as d, SWEEP_MIN_REPOS};
use bsr::stats::survey::{commit_days, parse_log, span_label, summarize};
use bsr::stats::tree::{self, LinesCfg};
use bsr::stats::{
    self, Commit, LOGIN, WEEKS, build, default_identity, github, identity_from_toml, is_ben,
    is_bot, main_language, releases, run, week_starts,
};
use chrono::{TimeZone, Utc};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

// ---------------------------------------------------------------- fixture

const EST: &str = "-05:00";
const EDT: &str = "-04:00";

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn date(y: i32, m: u32, d: u32) -> Date {
    Date::new(y, m, d).unwrap()
}

fn taken() -> Date {
    date(2026, 10, 7)
}

fn ben() -> (&'static str, &'static str) {
    ("Benjamin Russell", "ben@example.invalid")
}

fn bot() -> (&'static str, &'static str) {
    ("google-labs-jules[bot]", "jules@example.invalid")
}

/// An address built at run time, so no address literal sits in the source.
fn addr(user: &str, domain: &str) -> String {
    format!("{user}@{domain}")
}

/// `c(y, m, d, h, who, tz, subject, mi, parents, co)`.
#[allow(clippy::too_many_arguments)]
fn cx(
    y: i32,
    m: u32,
    d: u32,
    h: u32,
    who: (&str, &str),
    tz: &str,
    subject: &str,
    mi: u32,
    parents: usize,
    co: &[&str],
) -> Commit {
    Commit {
        sha: format!("{y}{m:02}{d:02}{h:02}{mi:02}"),
        when: format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:00{tz}"),
        name: who.0.into(),
        email: who.1.into(),
        subject: subject.into(),
        parents,
        co_authors: co.iter().map(|s| s.to_string()).collect(),
    }
}

/// `c(y, m, d, h)` with the defaults: Ben, EDT, "work", minute 0, one parent.
fn c(y: i32, m: u32, d: u32, h: u32) -> Commit {
    cx(y, m, d, h, ben(), EDT, "work", 0, 1, &[])
}

fn cd(day: Date, h: u32, who: (&str, &str), tz: &str, mi: u32) -> Commit {
    cx(day.y, day.m, day.d, h, who, tz, "work", mi, 1, &[])
}

fn summ(name: &str, commits: &[Commit]) -> Value {
    summarize(name, commits, &Value::Null, taken(), None)
}

fn fixture_calendar() -> Value {
    json!({"from": week_starts(taken(), WEEKS)[0].iso(), "to": taken().iso(), "commits": 290, "issues": 930,
           "pull_requests": 40, "reviews": 3, "restricted": 0, "all": 1263,
           "commits_by_repo": {"steady": 100, "sprint": 190, "ghost": 0}, "commits_elsewhere": 0})
}

/// Three repos: a steady one, a one-fortnight sprint with a bot, and a dormant one.
fn fixture_records() -> Vec<Value> {
    let mut steady = vec![];
    let monday = date(2025, 10, 6);
    for k in 0..52 {
        let day = monday.add_days(7 * k);
        steady.push(cd(day, 16, ben(), EDT, 0));
        steady.push(cd(day, 16, ben(), EDT, 30));
    }
    let mut sprint = vec![];
    for k in 0..10 {
        let day = date(2026, 1, 4).add_days(k);
        for i in 0..20 {
            sprint.push(cd(day, 16, ben(), EST, i));
        }
        sprint.push(cd(day, 3, bot(), EST, 0));
    }
    let dormant = vec![c(2025, 11, 9, 14), c(2025, 11, 10, 14), c(2026, 10, 7, 9)];
    let sweep = cx(2026, 10, 7, 9, ben(), EDT, "work", 5, 1, &[]);
    steady.push(sweep.clone());
    sprint.push(sweep);
    vec![
        summ("steady", &steady),
        summ("sprint", &sprint),
        summ("dormant", &dormant),
    ]
}

fn no_cfg_claims() -> Value {
    claims(&json!({})).unwrap()
}

fn fixture_stats() -> Value {
    let recs = fixture_records();
    let gh = json!({"account_since": "2024-10", "followers": 46, "stars": 1, "repo_count": 4, "calendar_total": 900,
                    "calendar_weeks": null, "calendar": fixture_calendar(),
                    "languages": [{"name": "Python", "share": 1.0, "bytes": 10}]});
    let ed = json!({"project": "rustmapper", "version": "0.1.3", "date": "2025-11-08", "releases": 4, "status": "alpha",
                    "wheels": ["cp313-cp313-macosx_11_0_arm64"], "stale": false});
    let mut ed_up = ed.clone();
    ed_up["uploads"] = json!([{"version": "0.1.3", "date": "2025-11-08", "time": "x"}]);
    let notices = releases::from_pypi("Rust-sitemap", Some(&ed_up));
    run::assemble(
        &recs,
        taken(),
        "2026-10-07T06:34:00Z",
        "local",
        "cache",
        &gh,
        &ed,
        &notices,
        json!({"2026": []}),
        no_cfg_claims(),
        Value::Null,
        json!([{"letter": "A", "name": "SITEMAPS", "first": null}]),
        json!([{"name": "ghost", "reason": "no history"}]),
        json!({"clones": "live", "graphql": "cache", "rest": "none", "pypi": "live", "releases": "none"}),
        &Map::new(),
        Value::Null,
        Value::Null,
    )
}

/// `assertEqual` with Python's `==` (1 == 1.0, key order ignored).
#[track_caller]
fn assert_py_eq(got: &Value, want: &Value) {
    assert!(eq(got, want), "got {got}, want {want}");
}

fn i(v: &Value) -> i64 {
    v.as_i64().unwrap_or_else(|| panic!("not an int: {v}"))
}

fn sum_arr(v: &Value) -> i64 {
    v.as_array().unwrap().iter().map(i).sum()
}

fn arr(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap()
}

/// Python's `round(x, 3)` for the ratios these tests compare (none sits on a half).
fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

#[track_caller]
fn assert_close(got: &Value, want: f64) {
    let g = got
        .as_f64()
        .unwrap_or_else(|| panic!("not a number: {got}"));
    assert!((g - want).abs() < 1e-9, "got {g}, want {want}");
}

fn by_name(repos: &Value) -> HashMap<String, Value> {
    arr(repos)
        .iter()
        .map(|r| (r["name"].as_str().unwrap().to_string(), r.clone()))
        .collect()
}

fn derive(recs: &[Value]) -> Value {
    d::derive(recs, taken(), None, SWEEP_MIN_REPOS)
}

fn str_set(v: &Value, key: &str) -> BTreeSet<String> {
    arr(v)
        .iter()
        .map(|x| x[key].as_str().unwrap().to_string())
        .collect()
}

fn load(rel: &str) -> Value {
    bsr::pyload::load(&root().join(rel)).unwrap()
}

// ---------------------------------------------------------------- Identity

#[test]
fn names_and_emails() {
    let id = default_identity();
    assert!(is_ben("Benjamin Russell", "x@y", &id));
    assert!(is_ben("Ben Russell", "x@y", &id));
    // Python: is_ben("someone", <the second chart.toml address>); here every [identity] address.
    let emails = arr(&id["emails"]);
    assert!(!emails.is_empty());
    for e in emails {
        assert!(is_ben("someone", e.as_str().unwrap(), &id), "{e}");
    }
    let noreply = "users.noreply.github.com";
    assert!(is_ben("BenjaminSRussell", &addr("benjamin", noreply), &id)); // the fourth string
    assert!(is_ben(
        "x",
        &addr(&format!("123+{}", LOGIN.to_lowercase()), noreply),
        &id
    ));
    assert!(!is_ben("Claude", "claude@example.invalid", &id));
    assert!(!is_ben(
        bot().0,
        &addr("161369871+google-labs-jules[bot]", noreply),
        &id
    ));
}

#[test]
fn bots() {
    let id = default_identity();
    assert!(is_bot("Claude", &id));
    assert!(is_bot("dependabot[bot]", &id));
    assert!(!is_bot("Benjamin Russell", &id));
}

#[test]
fn toml_identity_merges() {
    let ident =
        identity_from_toml(&json!({"identity": {"names": ["Only Me"]}, "chart": {"login": "me"}}));
    assert_eq!(ident["names"], json!(["Only Me"]));
    assert_eq!(ident["login"], json!("me"));
    // Python: assertIn(<the second chart.toml address>, ident["emails"]); the defaults are chart.toml's.
    let cfg = run::load_chart_toml(root());
    let want = arr(&cfg["identity"]["emails"]);
    assert!(!want.is_empty());
    for e in want {
        assert!(arr(&ident["emails"]).contains(e), "{e}");
    }
}

// ---------------------------------------------------------------- CommitDays

#[test]
fn author_local_dates_and_modal_hour() {
    // 21h UTC on 5 Jan is 16h EST: the day and the hour are the author's, not UTC's
    let mut cs: Vec<Commit> = (0..3)
        .map(|mi| cd(date(2026, 1, 5), 16, ben(), EST, mi))
        .collect();
    cs.push(cd(date(2026, 1, 5), 23, ben(), EST, 0));
    assert_eq!(
        commit_days(&cs),
        vec![json!({"d": "2026-01-05", "h": 16, "n": 4})]
    );
}

#[test]
fn tie_goes_to_earliest_hour() {
    assert_eq!(
        commit_days(&[c(2026, 1, 5, 9), c(2026, 1, 5, 7)])[0]["h"],
        json!(7)
    );
}

#[test]
fn summarize_invariants() {
    let r = &fixture_records()[1];
    let others: i64 = arr(&r["others"]).iter().map(|o| i(&o["commits"])).sum();
    assert_eq!(sum_arr(&r["hours"]), i(&r["commit_days"]));
    assert_eq!(sum_arr(&r["weekdays"]), i(&r["commit_days"]));
    assert_eq!(i(&r["commits"]) + others, i(&r["all_hands"]));
    assert_eq!(i(&r["commits"]), 201);
    assert_eq!(
        r["others"],
        json!([{"name": bot().0, "commits": 10, "bot": true}])
    );
    assert_eq!(i(&r["commit_days"]), 11);
    assert_eq!(i(&r["hours"][16]), 10); // hours count DAYS, not the 200 commits
    assert_eq!(sum_arr(&r["weeks"]), 201);
    assert_py_eq(&r["tz_offsets"], &json!({"-0500": 200, "-0400": 1}));
    assert_eq!(r["span"], json!("Jan 2026–"));
    assert_eq!(i(&r["merges"]), 0);
    assert_py_eq(
        &r["coauthored"],
        &json!({"count": 0, "share": 0.0, "agent": 0, "names": {}}),
    );
    for k in ["tests", "workflows", "manifest", "lines"] {
        assert!(r[k].is_null(), "{k}");
    }
}

#[test]
fn merges_and_co_authors_are_counted_not_reattributed() {
    let claude = ("Claude", "claude@example.invalid");
    let ben_trailer = "Benjamin Russell <ben2@example.invalid>";
    let commits = [
        c(2026, 3, 1, 10),
        cx(
            2026,
            3,
            1,
            11,
            ben(),
            EDT,
            "Merge pull request #4",
            0,
            2,
            &[],
        ),
        cx(
            2026,
            3,
            2,
            9,
            ben(),
            EDT,
            "work",
            0,
            1,
            &["Claude Sonnet 5 <claude@example.invalid>"],
        ),
        cx(2026, 3, 2, 11, ben(), EDT, "work", 0, 1, &[ben_trailer]), // GitHub's squash adds the PR author
        cx(2026, 3, 2, 10, claude, EDT, "work", 0, 1, &[ben_trailer]),
    ];
    let r = summ("r", &commits);
    assert_eq!(i(&r["commits"]), 4); // the trailer naming Ben does not make Claude's commit his
    assert_eq!(i(&r["merges"]), 1);
    assert_py_eq(
        &r["coauthored"],
        &json!({"count": 2, "share": 0.5, "agent": 1, "names": {"Claude Sonnet 5": 1}}),
    );
    assert_eq!(
        r["others"],
        json!([{"name": "Claude", "commits": 1, "bot": true}])
    );
}

#[test]
fn first_and_last_are_the_authors_own() {
    let b = |y, m, d| cx(y, m, d, 9, bot(), EDT, "work", 0, 1, &[]);
    let r = summ("bots", &[b(2025, 1, 1), b(2026, 9, 9)]);
    assert_eq!(i(&r["commits"]), 0);
    assert!(r["first"].is_null() && r["last"].is_null() && r["span"].is_null());
    let r = summ("mixed", &[b(2025, 1, 1), c(2026, 2, 2, 9), b(2026, 9, 9)]);
    assert_eq!(
        (&r["first"], &r["last"]),
        (&json!("2026-02-02"), &json!("2026-02-02"))
    );
}

#[test]
fn parse_log_records() {
    let out = "a1\x1f2026-03-01T10:00:00-04:00\x1fBenjamin Russell\x1fben@example.invalid\x1fp1 p2\x1f\
               Merge pull request #4\x1fClaude <claude@example.invalid>\x1dBen Russell <ben2@example.invalid>\x1e\n\
               b2\x1f2026-03-02T09:00:00-04:00\x1fBenjamin Russell\x1fben@example.invalid\x1fp1\x1fwork\x1f\x1e\n";
    let cs = parse_log(out);
    assert_eq!(
        cs.iter().map(|x| x.sha.as_str()).collect::<Vec<_>>(),
        ["a1", "b2"]
    );
    assert_eq!(cs[0].parents, 2);
    assert_eq!(
        cs[0].co_authors,
        [
            "Claude <claude@example.invalid>",
            "Ben Russell <ben2@example.invalid>"
        ]
    );
    assert_eq!(
        (
            cs[1].parents,
            cs[1].co_authors.len(),
            cs[1].subject.as_str()
        ),
        (1, 0, "work")
    );
}

#[test]
fn span() {
    assert_eq!(
        span_label("2025-09-25", "2026-10-07", taken(), 90),
        "Sep 2025–"
    );
    assert_eq!(
        span_label("2025-09-25", "2026-03-01", taken(), 90),
        "Sep 2025–Mar 2026"
    );
}

// ---------------------------------------------------------------- Derive

fn derive_setup() -> (Vec<Value>, Value) {
    let recs = fixture_records();
    let dd = derive(&recs);
    (recs, dd)
}

fn all_weeks(recs: &[Value]) -> i64 {
    recs.iter().map(|r| sum_arr(&r["weeks"])).sum()
}

#[test]
fn weeks_sum_and_units() {
    let (recs, dd) = derive_setup();
    let weeks = arr(&dd["weeks"]);
    assert_eq!(weeks.len(), 52);
    assert_eq!(
        weeks.iter().map(|w| i(&w["n"])).sum::<i64>(),
        all_weeks(&recs)
    );
    assert_eq!(
        weeks.last().unwrap()["start"],
        json!(week_starts(taken(), WEEKS).last().unwrap().iso())
    );
    for w in weeks {
        let repos: i64 = w["repos"].as_object().unwrap().values().map(i).sum();
        assert_eq!(i(&w["n"]), repos);
    }
}

#[test]
fn tide_hw_cause_and_run() {
    let (_, dd) = derive_setup();
    let t = &dd["tide"];
    assert_eq!(t["hw"]["cause"], json!("sprint"));
    assert_eq!(t["hw"]["start"], json!("2026-01-05"));
    assert_eq!(i(&t["hw"]["n"]), 7 * 20 + 2); // Mon–Sun 5–11 Jan: 140 sprint + 2 steady
    assert_eq!(i(&t["hw"]["cause_days"]), 10); // the consecutive 4–13 Jan run
    assert!(t["median"].is_number());
    assert!(t["slack"].get("month").is_some());
    let weeks = arr(&dd["weeks"]);
    let lw = weeks[..weeks.len() - 1]
        .iter()
        .map(|w| i(&w["n"]))
        .min()
        .unwrap();
    assert_eq!(i(&t["lw"]["n"]), lw);
}

#[test]
fn sweeps_active_dormant() {
    let (_, dd) = derive_setup();
    assert_eq!(i(&dd["sweep_threshold"]), 2); // 3 repos → ceil(3/3) = 1, floored at 2
    let dates = str_set(&dd["sweeps"], "date");
    assert!(dates.contains("2026-10-07")); // all three repos
    assert!(dates.contains("2025-11-10")); // a Monday: steady + dormant = 2 repos
    assert!(!dates.contains("2025-11-09")); // dormant alone is not a sweep
    let by = by_name(&dd["repos"]);
    assert_eq!(by["steady"]["active"], json!(true));
    assert_eq!(by["dormant"]["active"], json!(false));
    assert_eq!(by["dormant"]["dormant"], json!(true)); // its only recent day was a sweep day
    assert_eq!(d::sweep_threshold(21, SWEEP_MIN_REPOS), 5);
    assert_eq!(d::sweep_threshold(9, SWEEP_MIN_REPOS), 3);
}

#[test]
fn variation_thin_prior_window() {
    let (_, dd) = derive_setup();
    let v = &dd["variation"];
    assert_eq!(i(&v["hour"]), 16);
    assert!(v["annual_change"].is_null()); // prior window holds < 60 commit-days
    assert_eq!(i(&v["year"]), 2026);
    assert_eq!(d::circ_diff(1, 23), 2);
    assert_eq!(d::circ_diff(23, 1), -2);
    assert_eq!(d::circ_diff(16, 4), 12);
}

#[test]
fn sweep_days_are_named_not_removed() {
    let (recs, dd) = derive_setup();
    let weeks = arr(&dd["weeks"]);
    let last = weeks.last().unwrap(); // 5–11 Oct 2026: only the 7 Oct sweep, one commit per repo
    assert_eq!(
        (i(&last["n"]), i(&last["sweep"]), i(&last["days"])),
        (3, 3, 1)
    );
    let sweep_dates = str_set(&dd["sweeps"], "date"); // threshold 2: the sprint's two Mondays are sweeps too
    let on_sweeps: i64 = recs
        .iter()
        .flat_map(|r| arr(&r["days"]).iter())
        .filter(|x| sweep_dates.contains(x["d"].as_str().unwrap()))
        .map(|x| i(&x["n"]))
        .sum();
    assert_eq!(weeks.iter().map(|w| i(&w["sweep"])).sum::<i64>(), on_sweeps);
    let hw = &dd["tide"]["hw"]; // 5–11 Jan: Mon 5 Jan is 20 sprint + 2 steady of 142
    assert_close(&hw["sweep_share"], round3(22.0 / 142.0));
    assert_eq!(
        weeks.iter().map(|w| i(&w["n"])).sum::<i64>(),
        all_weeks(&recs)
    ); // nothing removed
    assert_eq!(i(&dd["merges"]), 0);
    assert_py_eq(
        &dd["coauthored_total"],
        &json!({"count": 0, "share": 0.0, "agent": 0, "agent_share": 0.0, "names": {}}),
    );
    let in_order: Vec<Value> = arr(&dd["sweeps"])
        .iter()
        .map(|s| s["date"].clone())
        .collect();
    assert_eq!(dd["sweep_dates"], Value::Array(in_order));
}

#[test]
fn agent_authored_and_agent_share() {
    let mut recs = fixture_records();
    recs[0]["others"] = json!([{"name": "Claude", "commits": 4, "bot": true},
                              {"name": "dependabot[bot]", "commits": 2, "bot": true}]);
    recs[1]["others"] = json!([{"name": "google-labs-jules[bot]", "commits": 10, "bot": true},
                              {"name": "A Person", "commits": 3, "bot": false}]);
    recs[1]["coauthored"] =
        json!({"count": 20, "share": 0.1, "agent": 7, "names": {"Claude Sonnet 5": 7}});
    let dd = derive(&recs);
    assert_py_eq(
        &dd["agent_authored"],
        &json!({"total": 14, "names": {"google-labs-jules[bot]": 10, "Claude": 4},
                "automation": {"dependabot[bot]": 2}}),
    );
    let commits: i64 = recs.iter().map(|r| i(&r["commits"])).sum();
    assert_eq!(i(&dd["coauthored_total"]["agent"]), 7);
    assert_close(
        &dd["coauthored_total"]["agent_share"],
        round3(7.0 / commits as f64),
    );
}

#[test]
fn main_language_per_repo_from_lines() {
    let mut recs = fixture_records();
    recs[0]["lines"] = json!({"HTML": 900, "Python": 120});
    recs[1]["lines"] = Value::Null;
    let by = by_name(&derive(&recs)["repos"]);
    assert_eq!(by["steady"]["main_language"], json!("Python"));
    assert!(by["sprint"]["main_language"].is_null());
}

#[test]
fn zero_test_functions_only_where_counted_languages_lead() {
    let mut recs = fixture_records();
    recs[0]["lines"] = json!({"Swift": 9000, "Python": 40}); // a Swift app with one helper script
    recs[0]["test_functions"] = json!(0);
    recs[1]["lines"] = json!({"Rust": 900}); // Rust with no tests: a true zero
    recs[1]["test_functions"] = json!(0);
    recs[2]["lines"] = json!({"JavaScript": 900, "Python": 400});
    recs[2]["test_functions"] = json!(12);
    let by = by_name(&derive(&recs)["repos"]);
    assert!(by["steady"]["test_functions"].is_null());
    assert_eq!(by["sprint"]["test_functions"], json!(0));
    assert_eq!(by["dormant"]["test_functions"], json!(12));
}

#[test]
fn months_first_last_without_sweeps() {
    let (_, dd) = derive_setup();
    let by = by_name(&dd["repos"]);
    let sweeps: BTreeSet<String> = arr(&dd["sweep_dates"])
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect();
    assert!(sweeps.contains("2026-10-07"));
    let dormant = &by["dormant"]; // 9 Nov 2025, 10 Nov 2025 (a Monday: steady's too, so a sweep at threshold 2), 7 Oct 2026
    assert_py_eq(&dormant["months"], &json!({"2025-11": 1}));
    assert_eq!(
        (&dormant["first_ns"], &dormant["last_ns"]),
        (&json!("2025-11-09"), &json!("2025-11-09"))
    );
    assert_eq!(
        (&dormant["first"], &dormant["last"]),
        (&json!("2025-11-09"), &json!("2026-10-07"))
    ); // raw dates untouched
    for r in arr(&dd["repos"]) {
        let months: i64 = r["months"].as_object().unwrap().values().map(i).sum();
        let days = arr(&r["days"])
            .iter()
            .filter(|x| !sweeps.contains(x["d"].as_str().unwrap()))
            .count() as i64;
        assert_eq!(months, days, "{}", r["name"]);
    }
    let sprint = &by["sprint"];
    assert_py_eq(&sprint["months"], &json!({"2026-01": 10 - 2})); // the two sprint Mondays are sweeps (threshold 2)
    assert_eq!(
        (&sprint["first_ns"], &sprint["last_ns"]),
        (&json!("2026-01-04"), &json!("2026-01-13"))
    );
}

#[test]
fn calendar_check_compares_the_surveyed_repos_only() {
    let recs = fixture_records();
    let dd = d::derive(&recs, taken(), Some(&fixture_calendar()), SWEEP_MIN_REPOS);
    let cc = &dd["calendar_check"];
    let clone: i64 = arr(&dd["weeks"]).iter().map(|w| i(&w["n"])).sum();
    assert_eq!((i(&cc["clone"]), i(&cc["calendar"])), (clone, 290)); // "ghost" is unsurveyed: not counted
    assert_close(
        &cc["disagreement"],
        round3((clone - 290).abs() as f64 / 290.0),
    );
    assert_eq!(cc["from"], json!(week_starts(taken(), WEEKS)[0].iso()));
    assert_eq!(cc["to"], json!("2026-10-07"));
    assert!(derive(&recs).get("calendar_check").is_none());
    let old_list = json!([{"start": "2026-10-05", "n": 9}]); // the old list
    let dd = d::derive(&recs, taken(), Some(&old_list), SWEEP_MIN_REPOS);
    assert!(dd.get("calendar_check").is_none());
}

#[test]
fn hours_are_commit_days() {
    let (recs, dd) = derive_setup();
    let days: i64 = recs.iter().map(|r| i(&r["commit_days"])).sum();
    assert_eq!(sum_arr(&dd["hours"]), days);
    assert_eq!(dd["hours_basis"], json!("author-local commit-days"));
}

#[test]
fn corrections_and_unsurveyed() {
    let cs = [
        cx(2025, 11, 22, 10, ben(), EDT, "profile v1", 0, 1, &[]),
        cx(2026, 1, 2, 10, ben(), EDT, "fix", 0, 1, &[]),
        cx(2026, 1, 3, 10, bot(), EDT, "work", 0, 1, &[]),
    ];
    let corr = d::corrections(&cs, None);
    let ns = |y: &str| arr(&corr[y]).iter().map(|x| i(&x["n"])).collect::<Vec<_>>();
    assert_eq!(ns("2025"), [1]);
    assert_eq!(ns("2026"), [2]);
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(
        d::unsurveyed(&s(&["a", "b", "c"]), &s(&["a"]), &s(&["c"])),
        json!([{"name": "b", "reason": "no history"}, {"name": "c", "reason": "clone failed"}])
    );
}

// ---------------------------------------------------------------- Validate

fn validate(s: &Value) -> Vec<String> {
    model::validate(s, taken()).unwrap()
}

fn any_has(errs: &[String], needle: &str) -> bool {
    errs.iter().any(|e| e.contains(needle))
}

#[test]
fn fixture_is_valid() {
    let s = fixture_stats();
    assert_eq!(validate(&s), Vec::<String>::new());
    assert_eq!(i(&s["commits"]), 105 + 201 + 3);
    assert_eq!(i(&s["all_hands"]), 105 + 211 + 3);
    assert_eq!(i(&s["notices"][0]["n"]), 1);
    assert_eq!(i(&s["repo_count"]), 4);
    assert_eq!(s["repos"][0]["name"], json!("sprint"));
}

#[test]
fn rejects() {
    let s = fixture_stats();
    let mut bad = s.clone();
    bad["seeded"] = json!(false);
    assert!(any_has(&validate(&bad), "seeded"));
    let mut bad = s.clone();
    bad["provenance"]["mode"] = json!("cache-failed");
    assert!(any_has(&validate(&bad), "provenance.mode"));
    let allowed = model::validate_opts(&bad, taken(), true).unwrap();
    assert!(!any_has(&allowed, "provenance.mode"));
    let late = model::validate(&s, taken().add_days(9)).unwrap();
    assert!(any_has(&late, "days old"));
    let mut bad = s.clone();
    bad["repos"][0]["hours"][3] = json!(i(&s["repos"][0]["hours"][3]) + 1);
    assert!(any_has(&validate(&bad), "sum(hours)"));
    let mut bad = s.clone();
    bad["repos"][0]["others"][0]["commits"] = json!(i(&s["repos"][0]["others"][0]["commits"]) + 1);
    assert!(any_has(&validate(&bad), "all_hands"));
    let mut bad = s.clone();
    let as_dict: Map<String, Value> = arr(&s["repos"])
        .iter()
        .map(|r| (r["name"].as_str().unwrap().to_string(), r.clone()))
        .collect();
    bad["repos"] = Value::Object(as_dict);
    assert!(validate(&bad).contains(&"repos must be a list".to_string()));
    let mut bad = s.clone();
    bad["claims"]["workers"]["measured"] = json!(true);
    assert!(any_has(&validate(&bad), "measured without source"));
}

#[test]
fn schema_validator() {
    let sch = json!({"type": "object", "required": ["a"], "properties": {"a": {"type": "integer", "minimum": 1},
                     "b": {"anyOf": [{"type": "null"}, {"type": "string", "pattern": "^x"}]}},
                     "additionalProperties": false});
    let errs = |o: Value| model::schema_errors(&o, &sch, &sch, "$");
    assert_eq!(errs(json!({"a": 1, "b": null})), Vec::<String>::new());
    assert!(!errs(json!({"a": 0})).is_empty());
    assert!(!errs(json!({"a": true})).is_empty()); // bool is not an integer
    assert!(!errs(json!({"a": 1, "b": "y"})).is_empty());
    assert!(!errs(json!({"a": 1, "z": 1})).is_empty());
    assert!(!errs(json!({})).is_empty());
}

#[test]
fn charted_branches_drop_a_bots() {
    let ident = json!({"bots": ["Claude"]});
    let brs = json!([{"name": "claude/x", "last": "2025-11-09", "author": "Claude"},
                     {"name": "fix/1", "last": "2025-11-09", "author": "Benjamin Russell"},
                     {"name": "old-cache", "last": "2025-01-01"},
                     {"name": "dep", "last": "2025-02-01", "author": "dependabot[bot]"}]);
    let names: Vec<Value> = build::charted_branches(&brs, &ident)
        .iter()
        .map(|b| b["name"].clone())
        .collect();
    assert_eq!(names, [json!("fix/1"), json!("old-cache")]);
    assert!(build::charted_branches(&Value::Null, &ident).is_empty());
}

#[test]
fn stats_carries_the_toml_claims() {
    // A chart.toml claim with measured = true and a sha passes through claims() into the committed stats.json.
    let cfg = run::load_chart_toml(root());
    let has = cfg
        .get("claims")
        .and_then(|c| c.get("scrape_interval"))
        .is_some_and(|v| stats::truthy(Some(v)));
    if !has {
        eprintln!("skipped: no chart.toml claims");
        return;
    }
    let want = claims(&cfg).unwrap();
    assert!(upright_ok(&want["scrape_interval"]).unwrap());
    let got = load("assets/stats.json")
        .get("claims")
        .cloned()
        .unwrap_or(json!({}));
    assert_py_eq(&got, &want);
}

/// Scrapy:Scraping_project/monitoring/prometheus.yml at 74fd4f7, lines 1-3 and 25-30, verbatim.
const PROMETHEUS_AT_74FD4F7: &str = "global:
  scrape_interval: 15s
  evaluation_interval: 15s

scrape_configs:
  # Scrape Scrapy application metrics - Multiple instances for extreme throughput
  - job_name: 'scrapy_app'
    scrape_interval: 30s  # OPTIMIZED: Reduced from 10s (66% less load, still plenty for monitoring)
    scrape_timeout: 10s
    static_configs:
      - targets:
          - 'scrapy-app:9410'
  - job_name: 'prometheus'
    static_configs:
      - targets: ['localhost:9090']
";

/// `claims()`: chart.toml as committed.
fn toml_claims() -> Value {
    claims(&run::load_chart_toml(root())).unwrap()
}

#[test]
fn scrape_interval_is_the_jobs_not_the_global() {
    let text = PROMETHEUS_AT_74FD4F7;
    assert_eq!(job_interval(text, "scrapy_app").unwrap(), Some(30));
    assert_eq!(job_interval(text, "prometheus").unwrap(), None); // inherits the 15 s global
    assert_eq!(job_interval(text, "kafka_jmx").unwrap(), None);
    assert_eq!(
        (
            duration_s("1m30s").unwrap(),
            duration_s("500ms").unwrap(),
            duration_s("30").unwrap()
        ),
        (Some(90), Some(0), None)
    );
    let cl = &toml_claims()["scrape_interval"];
    assert_py_eq(&cl["value"], &json!(30));
    assert_eq!(cl["unit"], json!("s"));
    assert_eq!(cl["sha"], json!("74fd4f71b341a2b02f036bf8c8b75b3c4b2818e0"));
    assert_eq!(
        cited(cl).unwrap(),
        Some((
            "Scrapy".to_string(),
            "Scraping_project/monitoring/prometheus.yml".to_string(),
            Some("scrapy_app".to_string())
        ))
    );
    assert!(upright_ok(cl).unwrap());
}

#[test]
fn verify_scrape_interval_against_the_file() {
    let cl = toml_claims();
    let mut reads: Vec<(String, Value, String)> = vec![];
    let (out, _) = verify_scrape_interval(&cl, |repo: &str, sha: &Value, path: &str| {
        reads.push((repo.into(), sha.clone(), path.into()));
        Some(PROMETHEUS_AT_74FD4F7.to_string())
    })
    .unwrap();
    assert_eq!(out["scrape_interval"]["measured"], json!(true));
    assert_eq!(
        reads,
        [(
            "Scrapy".to_string(),
            cl["scrape_interval"]["sha"].clone(),
            "Scraping_project/monitoring/prometheus.yml".to_string()
        )]
    );
    let read = |_: &str, _: &Value, _: &str| Some(PROMETHEUS_AT_74FD4F7.to_string());
    let mut wrong = cl.clone(); // the global, quoted as the job's
    wrong["scrape_interval"]["value"] = json!(15);
    let (out, _) = verify_scrape_interval(&wrong, read).unwrap();
    assert_eq!(out["scrape_interval"]["measured"], json!(false));
    let mut no_job = cl.clone();
    no_job["scrape_interval"]["source"] = json!("Scrapy:x/prometheus.yml (global)");
    let (out, _) = verify_scrape_interval(&no_job, read).unwrap();
    assert_eq!(out["scrape_interval"]["measured"], json!(false));
    let (out, _) = verify_scrape_interval(&cl, |_: &str, _: &Value, _: &str| None).unwrap(); // no clone: as stated
    assert_eq!(out["scrape_interval"]["measured"], json!(true));
}

#[test]
fn committed_stats_carry_the_f2_keys() {
    let stats = load("assets/stats.json");
    if stats.get("agent_authored").is_none() {
        eprintln!("skipped: stats.json predates F2");
        return;
    }
    let ag = &stats["agent_authored"];
    let bots: i64 = arr(&stats["repos"])
        .iter()
        .flat_map(|r| arr(&r["others"]).iter())
        .filter(|o| o["bot"] == json!(true))
        .map(|o| i(&o["commits"]))
        .sum();
    let automation: i64 = ag["automation"].as_object().unwrap().values().map(i).sum();
    assert_eq!(i(&ag["total"]) + automation, bots);
    let ct = &stats["coauthored_total"];
    assert_close(
        &ct["agent_share"],
        round3(i(&ct["agent"]) as f64 / i(&stats["commits"]) as f64),
    );
    for r in arr(&stats["repos"]) {
        assert!(r.get("test_functions").is_some(), "{}", r["name"]);
        let want = main_language(r.get("lines").unwrap_or(&Value::Null));
        assert_eq!(
            r["main_language"].as_str(),
            want.as_deref(),
            "{}",
            r["name"]
        );
    }
}

#[test]
fn claims_default_never_upright() {
    for (cid, cl) in no_cfg_claims().as_object().unwrap() {
        assert_eq!(cl["measured"], json!(false), "{cid}");
        assert!(!upright_ok(cl).unwrap(), "{cid}");
    }
    let ok = claims(&json!({"claims": {"workers": {"value": "512", "unit": "permits", "source": "x", "sha": "abc",
                                                    "measured": true}}}))
    .unwrap();
    assert!(upright_ok(&ok["workers"]).unwrap());
    let no_sha =
        claims(&json!({"claims": {"workers": {"value": "512", "source": "x", "measured": true}}}))
            .unwrap();
    assert_eq!(no_sha["workers"]["measured"], json!(false));
}

// ---------------------------------------------------------------- Instruments

fn none(v: &Value, k: &str) -> bool {
    v.get(k).is_none_or(Value::is_null)
}

#[test]
fn cached_graphql_figures_need_a_dated_fetch() {
    let undated = json!({"schema": 2, "followers": 46, "stars": 0, "calendar_total": 1828, "account_since": "2024-10",
                         "languages": [{"name": "Python", "share": 0.46}], "provenance": {"graphql_at": null}});
    let gh = build::cache_fields(&undated);
    assert!(none(&gh, "calendar_total"));
    assert!(none(&gh, "followers"));
    assert!(none(&gh, "account_since"));
    assert_eq!(gh["languages"], json!([]));
    let v1 = build::cache_fields(&json!({"commits": 1828, "since": "Oct 2024", "seeded": true}));
    assert!(none(&v1, "calendar_total"));
    let mut dated = undated.clone();
    dated["provenance"] = json!({"graphql_at": "2026-10-08T06:20:00Z"});
    dated["calendar"] = fixture_calendar();
    let gh = build::cache_fields(&dated);
    assert_eq!(i(&gh["calendar_total"]), 1828);
    assert_eq!(i(&gh["followers"]), 46);
    assert_eq!(gh["account_since"], json!("2024-10"));
    assert_eq!(gh["graphql_at"], json!("2026-10-08T06:20:00Z"));
    assert_py_eq(
        &gh["calendar"]["commits_by_repo"],
        &json!({"steady": 100, "sprint": 190, "ghost": 0}),
    );
    assert_eq!(build::cache_fields(&json!({})), json!({}));
}

#[test]
fn fetch_itemises_the_window() {
    let mut calls: Vec<(String, Value)> = vec![];
    let mut fake_gql = |_token: &str, query: &str, variables: &Value| -> Result<Value, String> {
        calls.push((query.to_string(), variables.clone()));
        if query.contains("createdAt") {
            return Ok(
                json!({"user": {"createdAt": "2024-10-03T00:00:00Z", "followers": {"totalCount": 46},
                "repositories": {"totalCount": 2, "nodes": [
                    {"name": "steady", "stargazerCount": 1, "isArchived": false, "pushedAt": "2026-10-07T00:00:00Z",
                     "createdAt": "2025-09-25T00:00:00Z", "primaryLanguage": {"name": "Python"},
                     "languages": {"edges": [{"size": 10, "node": {"name": "Python"}}]}},
                    {"name": "sprint", "stargazerCount": 0, "isArchived": false, "pushedAt": null, "createdAt": null,
                     "primaryLanguage": null, "languages": {"edges": []}}]}}}),
            );
        }
        if query.contains("totalIssueContributions") {
            return Ok(json!({"user": {"contributionsCollection": {
                "totalCommitContributions": 300, "totalIssueContributions": 930, "totalPullRequestContributions": 40,
                "totalPullRequestReviewContributions": 3, "restrictedContributionsCount": 7,
                "contributionCalendar": {"totalContributions": 1280, "weeks": [
                    {"contributionDays": [{"contributionCount": 2, "date": "2025-10-12"},
                                          {"contributionCount": 3, "date": "2025-10-13"}]},
                    {"contributionDays": []}]},
                "commitContributionsByRepository": [
                    {"repository": {"name": "steady", "owner": {"login": "BenjaminSRussell"}, "isPrivate": false},
                     "contributions": {"totalCount": 100}},
                    {"repository": {"name": "sprint", "owner": {"login": "BenjaminSRussell"}, "isPrivate": false},
                     "contributions": {"totalCount": 190}},
                    {"repository": {"name": "secret", "owner": {"login": "BenjaminSRussell"}, "isPrivate": true},
                     "contributions": {"totalCount": 6}},
                    {"repository": {"name": "theirs", "owner": {"login": "someone"}, "isPrivate": false},
                     "contributions": {"totalCount": 4}}]}}}));
        }
        Ok(json!({"user": {"contributionsCollection": {"totalCommitContributions": 500}}}))
    };
    let lo = week_starts(taken(), WEEKS)[0];
    let now = Utc.with_ymd_and_hms(2026, 10, 7, 12, 0, 0).unwrap();
    let gh = github::fetch_at(
        "t",
        "BenjaminSRussell",
        Some((lo, taken())),
        &mut fake_gql,
        now,
    )
    .unwrap();
    let cal = &gh["calendar"];
    assert_eq!(
        (&cal["from"], &cal["to"]),
        (&json!(lo.iso()), &json!("2026-10-07"))
    );
    let figures: Vec<i64> = [
        "commits",
        "issues",
        "pull_requests",
        "reviews",
        "restricted",
        "all",
    ]
    .iter()
    .map(|k| i(&cal[*k]))
    .collect();
    assert_eq!(figures, [300, 930, 40, 3, 7, 1280]);
    assert_py_eq(
        &cal["commits_by_repo"],
        &json!({"steady": 100, "sprint": 190}),
    ); // private and others' repos stay out
    assert_eq!(i(&cal["commits_elsewhere"]), 10);
    assert_py_eq(
        &gh["calendar_weeks"],
        &json!([{"start": "2025-10-12", "n": 5}]),
    );
    assert_eq!(i(&gh["calendar_total"]), 500 * 3); // 2024, 2025, 2026
    assert_eq!((i(&gh["stars"]), i(&gh["repo_count"])), (1, 2));
    assert_eq!(gh["account_since"], json!("2024-10-03"));
    let window = &calls
        .iter()
        .find(|(q, _)| q.contains("totalIssueContributions"))
        .unwrap()
        .1;
    assert_eq!(window["from"], json!(format!("{}T00:00:00Z", lo.iso())));
    assert_eq!(window["to"], json!("2026-10-07T23:59:59Z"));
}

/// The check context `{"stats": ..., "today": TAKEN, "log": ...}`: the real one, with those three set.
fn ctx(stats: Value, log: Option<Value>) -> Ctx {
    let mut ctx = check::make_ctx(root(), None, (false, false, false), None, None).unwrap();
    ctx.stats = Some(stats);
    ctx.log = log;
    ctx.today = (taken().y, taken().m, taken().d);
    ctx
}

#[test]
fn calendar_finding_names_what_is_compared() {
    let mut s = fixture_stats();
    s["calendar_check"] = json!({"clone": 1894, "calendar": 1700, "disagreement": 0.114, "from": "2025-10-13",
                                 "to": "2026-10-07", "basis": "x"});
    let msgs: Vec<String> = check::data::check(&ctx(s.clone(), None))
        .unwrap()
        .into_iter()
        .filter(|f| f.code == "data.calendar")
        .map(|f| f.msg)
        .collect();
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    assert!(msgs[0].contains("surveyed repositories"), "{}", msgs[0]);
    assert!(msgs[0].contains("GitHub credits 1700"), "{}", msgs[0]);
    s["calendar_check"]["disagreement"] = json!(0.05);
    let left: Vec<_> = check::data::check(&ctx(s, None))
        .unwrap()
        .into_iter()
        .filter(|f| f.code == "data.calendar")
        .collect();
    assert_eq!(left, []);
}

// ---------------------------------------------------------------- Tree

fn tree_cfg() -> LinesCfg {
    LinesCfg {
        exclude_dirs: tree::EXCLUDE_DIRS.iter().map(|s| s.to_string()).collect(),
        exclude: vec![("game_engine".into(), vec!["src/engine".into()])],
    }
}

#[test]
fn patterns_and_exclusions() {
    let paths: Vec<String> = [
        "tests/test_a.py",
        "pkg/b_test.go",
        "web/c.test.ts",
        "Tests/DTests.swift",
        "tests/e.rs",
        "src/f.rs",
        "node_modules/x/test_y.py",
        "conftest.py",
        ".github/workflows/ci.yml",
        ".github/workflows/cd.yaml",
        ".github/workflows/README.md",
        "src/engine/test_gen.py",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let cfg = tree_cfg();
    assert_eq!(tree::count_tests(&paths, "r", &cfg), 6);
    assert_eq!(tree::count_tests(&paths, "game_engine", &cfg), 5); // src/engine/test_gen.py is excluded there
    assert_eq!(tree::count_workflows(&paths), 2);
    assert!(tree::excluded("target/debug/a.rs", "r", &cfg));
    assert!(!tree::excluded("src/target.rs", "r", &cfg));
}

#[test]
fn test_function_patterns() {
    let rust: &[u8] = b"fn helper() {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn a() {}\n    #[tokio::test]\n    async fn b() {}\n\
        \x20   #[tokio::test(flavor = \"multi_thread\", worker_threads = 2)]\n    async fn c() {}\n    #[rstest]\n    fn d() {}\n\
        \x20   #[test_case(1)]\n    fn e() {}\n    // #[test] in a comment is not at line start\n    #[testing]\n    fn f() {}\n}\n";
    assert_eq!(tree::RUST_TEST.find_iter(rust).count(), 4);
    let py: &[u8] = b"def test_a():\n    pass\nasync def test_b():\n    pass\nclass T:\n    def test_c(self):\n        pass\n\
        \x20   def helper_test_(self):\n        pass\ndef testing():\n    pass\nx = 'def test_d('\n";
    assert_eq!(tree::PY_TEST.find_iter(py).count(), 3);
}

#[test]
fn main_language_skips_markup_and_data() {
    assert_eq!(
        main_language(&json!({"HTML": 9000, "CSS": 4000, "Python": 100})).as_deref(),
        Some("Python")
    );
    assert_eq!(
        main_language(&json!({"JSON": 50, "HTML": 90})).as_deref(),
        Some("HTML")
    ); // nothing else: the largest
    assert_eq!(
        main_language(&json!({"Swift": 10, "Rust": 10})).as_deref(),
        Some("Rust")
    ); // tie: alphabetical, stable
    assert_eq!(main_language(&json!({})), None);
    assert_eq!(main_language(&Value::Null), None);
}

#[test]
fn manifest_parsers() {
    assert_eq!(
        tree::deps_from(
            "Cargo.toml",
            "[package]\nname=\"x\"\n[dependencies]\ntokio = { version = \"1\" }\nredb = \"2\"\n\
             [dev-dependencies]\ncriterion = \"0.5\"\n"
        ),
        ["tokio", "redb"]
    );
    assert_eq!(
        tree::deps_from(
            "pyproject.toml",
            "[project]\nname=\"x\"\ndependencies = [\"scrapy>=2.11\", \"Delta-Lake[extra] ; python_version>'3'\", \"pyarrow\"]\n"
        ),
        ["scrapy", "delta-lake", "pyarrow"]
    );
    assert_eq!(
        tree::deps_from(
            "package.json",
            r#"{"dependencies": {"three": "^0.160", "lit": "3"}, "devDependencies": {"vite": "5"}}"#
        ),
        ["three", "lit"]
    );
    assert_eq!(
        tree::deps_from(
            "go.mod",
            "module m\n\ngo 1.22\n\nrequire (\n\tgithub.com/PuerkitoBio/goquery v1.9.2\n\
             \tgithub.com/chromedp/chromedp v0.9.5\n\tgithub.com/x/y/v3 v3.0.1\n\tgolang.org/x/net v0.25.0 // indirect\n)\n"
        ),
        ["goquery", "chromedp", "y"]
    );
    assert_eq!(
        tree::deps_from(
            "Package.swift",
            r#"let p = Package(dependencies: [.package(url: "https://github.com/a/SwiftUIX.git", from: "1.0"), .package(name: "Local", path: "../Local")])"#
        ),
        ["SwiftUIX", "Local"]
    );
    assert_eq!(
        tree::deps_from("Cargo.toml", "not = toml ["),
        Vec::<String>::new()
    );
}

/// A temp folder removed on drop (`tempfile.TemporaryDirectory`).
struct Tmp(PathBuf);

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn lines_by_language_from_a_real_repository() {
    let d = Tmp(std::env::temp_dir().join(format!("bsr-data-tree-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&d.0);
    std::fs::create_dir_all(&d.0).unwrap();
    let git = |args: &[&str]| {
        let st = Command::new("git")
            .args(["-c", "core.autocrlf=false", "-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(&d.0)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .status()
            .unwrap();
        assert!(st.success(), "git {args:?}");
    };
    git(&["init", "-q", "."]);
    let w = |rel: &str, body: &[u8]| {
        let p = d.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    };
    w("main.py", b"a\nb\nc\n");
    w("src/lib.rs", b"fn main() {}\n// two"); // no final newline: 2 lines
    w("src/engine/gen.c", "x\n".repeat(50).as_bytes());
    w("node_modules/x/i.js", "y\n".repeat(9).as_bytes());
    w("README.md", b"not code\n");
    w("blob.py", b"\x00\x01\n\n");
    w("big.js", "z\n".repeat(300_000).as_bytes()); // 600 KB: data, skipped
    w("src/engine/gen_test.py", b"def test_gen():\n    pass\n");
    w("helpers.py", b"def test_connection():\n    pass\n"); // not collected by pytest
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "x"]);
    let git_dir = d.0.join(".git");
    let cfg = tree_cfg();
    let want = json!({"C": 50, "Python": 7, "Rust": 2});
    assert_py_eq(&tree::lines_by_language(&git_dir, "r", Some(&cfg)), &want);
    assert_py_eq(
        &tree::lines_by_language(&git_dir, "game_engine", Some(&cfg)),
        &json!({"Python": 5, "Rust": 2}),
    );
    assert_py_eq(&tree::scan_head(&git_dir, "r", Some(&cfg))["lines"], &want);
    assert_eq!(
        tree::scan_head(&git_dir, "r", Some(&cfg))["test_functions"],
        json!(1)
    ); // gen_test.py; helpers.py is not collected
    assert_eq!(
        tree::scan_head(&git_dir, "game_engine", Some(&cfg))["test_functions"],
        json!(0)
    ); // excluded there
    let facts = tree::tree_facts(&git_dir, "r", Some(&cfg));
    assert_eq!((i(&facts["tests"]), i(&facts["workflows"])), (1, 0)); // src/engine/gen_test.py
    assert!(facts["manifest"].is_null());
    drop(d);
    assert!(tree::lines_by_language(Path::new("/nonexistent/.git"), "r", Some(&cfg)).is_null());
}

#[test]
fn rest_runs_reads_main_push_runs() {
    let mut calls: Vec<String> = vec![];
    let mut fake_rest = |path: &str, _token: Option<&str>| -> Option<Value> {
        calls.push(path.to_string());
        Some(json!({"workflow_runs": [
            {"name": "CI", "conclusion": "success", "updated_at": "2026-10-07T23:59:21Z", "html_url": "u1"},
            {"name": "CI", "conclusion": "failure", "updated_at": "2026-10-07T20:00:00Z", "html_url": "u2"}]}))
    };
    let ci = github::rest_runs_with(&mut fake_rest, "o", "r", None, "main", 5);
    assert_eq!(
        ci,
        Some(
            json!({"workflow": "CI", "conclusion": "success", "date": "2026-10-07", "url": "u1",
                    "recent": ["success", "failure"]})
        )
    );
    assert!(
        calls[0].contains("branch=main&event=push&status=completed"),
        "{}",
        calls[0]
    );
    let mut nothing = |_: &str, _: Option<&str>| -> Option<Value> { None };
    assert_eq!(
        github::rest_runs_with(&mut nothing, "o", "r", None, "main", 5),
        None
    );
    let mut empty =
        |_: &str, _: Option<&str>| -> Option<Value> { Some(json!({"workflow_runs": []})) };
    assert_eq!(
        github::rest_runs_with(&mut empty, "o", "r", None, "main", 5),
        None
    );
}

// ---------------------------------------------------------------- LogSim

fn default_log() -> Value {
    logsim::default_log(
        &json!("0.1.3"),
        &json!("2026-10-07"),
        &json!(8),
        &Value::Null,
        logsim::DEFAULT_TARGET,
    )
}

fn with(v: &Value, k: &str, x: Value) -> Value {
    let mut out = v.clone();
    out[k] = x;
    out
}

#[test]
fn arithmetic() {
    let log = default_log();
    let p = &log["profile"];
    assert_eq!(logsim::rate_of(p, 1).unwrap(), 2.0);
    assert_eq!(logsim::in_flight(p, 1).unwrap(), None); // v9.2: no p95 in the settings, no Little's law
    assert_eq!(
        logsim::in_flight(&with(p, "p95_fetch_ms", json!(812)), 1).unwrap(),
        Some(2)
    ); // 2 of 512
    assert_eq!(logsim::wind(p).unwrap(), ""); // no measured ratios: the sheet prints a dash
    assert_eq!(
        logsim::wind(&with(p, "failed_ratio", json!(0.004))).unwrap(),
        "light"
    );
    let close = |t: f64, want: f64| {
        let got = logsim::position(t, p, 1).unwrap();
        assert!(
            (got - want).abs() < 1e-7,
            "position({t}) = {got}, want {want}"
        );
    };
    close(120.0, 230.0); // 1405
    close(1620.0, 3230.0); // 1430
    close(5.0, 2.5); // inside the ramp: r·t²/2·ramp
    assert_eq!(logsim::position(10_000.0, p, 1).unwrap(), 12440.0); // plateau
    assert_eq!(logsim::t_complete(p, 1).unwrap(), Some(6225.0));
    assert_eq!(logsim::elapsed_label(6225.0).unwrap(), "1h 43m");
    assert_eq!(logsim::hhmm("1403", 6225).unwrap(), "1546");
}

#[test]
fn rows() {
    let log = default_log();
    let rows = logsim::simulate(
        &log["profile"],
        arr(&log["entries"]),
        1,
        &json!("1403"),
        None,
        false,
    )
    .unwrap();
    let by: BTreeMap<(String, String), &logsim::LogRow> = rows
        .iter()
        .map(|r| ((r.time.clone(), r.kind.as_str().unwrap().to_string()), r))
        .collect();
    let key = |t: &str, k: &str| (t.to_string(), k.to_string());
    let health = by[&key("1405", "health")];
    assert_py_eq(&health.log, &json!(230));
    assert_eq!(health.text, "fetched 230 · 512 permits"); // v9.2: settings only
    for word in ["p95", "fsync", "failed", "timeout", " of 512"] {
        assert!(!health.text.contains(word), "{word}");
    }
    assert!(health.wind.is_null());
    let out = by[&key("1546", "out")];
    assert_py_eq(&out.log, &json!(12440));
    assert_py_eq(&out.speed, &json!(0.0));
    assert_eq!(out.text, "crawl complete · plateau · 12,440 urls"); // no elapsed time
    let all: Vec<&str> = rows.iter().map(|r| r.text.as_str()).collect();
    assert!(!all.join(" ").contains("1h 43m"));
    assert!(by[&key("1402", "cmd")].log.is_null());
    assert!(by[&key("1403", "out")].text.contains("frontier 8 shards"));
    let logs: Vec<f64> = rows
        .iter()
        .filter(|r| !r.log.is_null())
        .map(|r| r.log.as_f64().unwrap())
        .collect();
    let mut sorted = logs.clone();
    sorted.sort_by(f64::total_cmp);
    assert_eq!(logs, sorted);
}

#[test]
fn rate_cap_per_host() {
    let log = default_log();
    let p = with(&log["profile"], "rate_rps", json!(50));
    assert_eq!(logsim::rate_of(&p, 1).unwrap(), 2.0);
    assert_eq!(logsim::rate_of(&p, 3).unwrap(), 6.0);
}

#[test]
fn check_log_accepts_default() {
    let log = default_log();
    assert_eq!(logsim::check_log(&log).unwrap(), Vec::<String>::new());
    let schema = &*model::LOG_SCHEMA;
    assert_eq!(
        model::schema_errors(&log, schema, schema, "$"),
        Vec::<String>::new()
    );
}

#[test]
fn check_log_rejects_v8() {
    let mut v8 = default_log();
    v8["source"] = json!("session");
    v8["measured"] = json!(true);
    v8["target"] = json!("example.com");
    v8["profile"]["rate_rps"] = json!(2.0);
    v8["entries"] = json!([
        {"time": "1403", "kind": "crawl", "text": "rustmapper crawl --start-url example.com --workers 512", "log": 0, "speed": 0},
        {"time": "1404", "kind": "out", "text": "crawl under way · 512 in flight", "log": 48213, "speed": 203},
        {"time": "1405", "kind": "remark", "text": "remarks · nothing to report", "log": 48213, "speed": 203},
    ]);
    let errs = logsim::check_log(&v8).unwrap();
    assert!(any_has(&errs, "example.com"), "{errs:?}");
    assert!(any_has(&errs, "Δposition"), "{errs:?}");
    assert!(any_has(&errs, "speed"), "{errs:?}");
}

#[test]
fn check_log_rules() {
    let log = default_log();
    let errs = |v: &Value| logsim::check_log(v).unwrap();
    let mut bad = log.clone();
    bad["measured"] = json!(true);
    assert!(any_has(&errs(&bad), "computed cannot be measured"));
    let mut bad = log.clone();
    bad["source"] = json!("session");
    bad["measured"] = json!(true);
    assert!(any_has(&errs(&bad), "no stored log"));
    let mut bad = log.clone();
    bad["entries"][4]["log"] = json!(230);
    assert!(any_has(&errs(&bad), "stores numbers while measured:false"));
    let mut bad = log.clone();
    bad["entries"]
        .as_array_mut()
        .unwrap()
        .push(json!({"time": "+1m", "kind": "out", "text": "x"}));
    assert!(any_has(&errs(&bad), "entries"));
    let mut bad = log.clone();
    bad["machine"]["cores"] = json!(4);
    assert!(any_has(&errs(&bad), "decision 14"));
    let mut bad = log.clone();
    bad["profile"]["rate_rps"] = json!(5);
    assert!(any_has(&errs(&bad), "rate_rps"));
}

#[test]
fn measured_session_accepted() {
    let mut s = default_log();
    s["source"] = json!("session");
    s["measured"] = json!(true);
    s["entries"] = json!([
        {"time": "1403", "kind": "crawl", "text": "rustmapper crawl --start-url http://127.0.0.1:8080"},
        {"time": "1405", "kind": "health", "text": "fetched 230", "log": 230, "speed": 1.9, "wind": "calm"},
        {"time": "1430", "kind": "remark", "text": "nothing to report", "log": 3100, "speed": 1.9, "wind": "calm"},
    ]);
    assert_eq!(logsim::check_log(&s).unwrap(), Vec::<String>::new());
}

// ---------------------------------------------------------------- Plugins

#[test]
fn checks_run_on_fixture() {
    let c = ctx(fixture_stats(), Some(default_log()));
    let fails: Vec<_> = check::data::check(&c)
        .unwrap()
        .into_iter()
        .filter(|f| f.level == "fail")
        .collect();
    assert_eq!(fails, []);
    let fails: Vec<_> = check::log::check(&c)
        .unwrap()
        .into_iter()
        .filter(|f| f.level == "fail")
        .collect();
    assert_eq!(fails, []);
}

#[test]
fn committed_assets_if_present() {
    let (sp, lp) = (
        root().join("assets/stats.json"),
        root().join("assets/log.json"),
    );
    if !(sp.exists() && lp.exists()) {
        eprintln!("skipped: assets not built");
        return;
    }
    let stats = load("assets/stats.json");
    if stats.get("schema") != Some(&json!(2)) {
        eprintln!("skipped: stats.json is not v2 yet");
        return;
    }
    let t = Date::from_iso(stats["taken"].as_str().unwrap()).unwrap();
    assert_eq!(model::validate(&stats, t).unwrap(), Vec::<String>::new());
    assert!(stats.get("seeded").is_none());
    assert_eq!(
        logsim::check_log(&load("assets/log.json")).unwrap(),
        Vec::<String>::new()
    );
}

// ---------------------------------------------------------------- LivePath

/// The first live run on GitHub failed: derive() adds `calendar_check` when a GraphQL calendar is present, and
/// the schema rejected it. Re-derive the committed stats with a synthetic calendar and validate.
#[test]
fn live_calendar_model_validates() {
    let stats = load("assets/stats.json");
    let repos = arr(&stats["repos"]);
    let mut calendar = fixture_calendar();
    calendar["commits_by_repo"] = Value::Object(
        repos
            .iter()
            .enumerate()
            .map(|(k, r)| {
                let n = sum_arr(&r["weeks"]) + (k % 3) as i64;
                (r["name"].as_str().unwrap().to_string(), json!(n))
            })
            .collect(),
    );
    let t = Date::from_iso(stats["taken"].as_str().unwrap()).unwrap();
    let mut live = stats.clone();
    live["calendar"] = calendar.clone();
    let derived = d::derive(repos, t, Some(&calendar), SWEEP_MIN_REPOS);
    for (k, v) in derived.as_object().unwrap() {
        live[k] = v.clone();
    }
    assert!(live.get("calendar_check").is_some());
    let keys: BTreeSet<&str> = live["calendar_check"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        BTreeSet::from(["clone", "calendar", "disagreement", "from", "to", "basis"])
    );
    let errors = model::validate(&live, t).unwrap();
    assert_eq!(
        errors,
        Vec::<String>::new(),
        "a live-mode model must validate against stats_schema.json"
    );
}
