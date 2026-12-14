//! `bsr::logsim` and `bsr::claims` against the Python (`tests/golden/gen_stats_logsim.py`): every case in
//! tests/golden/stats/logsim/cases.json is run through the Rust port and its result, written the way the
//! generator writes it (`json.dumps(indent=1, ensure_ascii=False)`), must equal the golden byte for byte.

use bsr::pyjson::dumps;
use bsr::pyops::exc_line;
use bsr::pyv::{PyResult, to_str};
use bsr::{claims, logsim};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

fn int(i: i128) -> Value {
    Value::from(i64::try_from(i).expect("fits an i64"))
}

fn opt_int(i: Option<i128>) -> Value {
    i.map_or(Value::Null, int)
}

fn arg<'a>(a: &'a Value, k: &str) -> &'a Value {
    a.get(k).unwrap_or_else(|| panic!("argument {k}"))
}

fn hosts(a: &Value) -> i128 {
    arg(a, "hosts").as_i64().expect("hosts is an int") as i128
}

fn run(f: &str, a: &Value) -> PyResult<Value> {
    let empty = Map::new();
    Ok(match f {
        "check_log" => Value::from(logsim::check_log(arg(a, "log"))?),
        "simulate" => {
            let entries = arg(a, "entries").as_array().expect("entries list");
            let rows = logsim::simulate(
                arg(a, "profile"),
                entries,
                hosts(a),
                arg(a, "start"),
                arg(a, "context").as_object(),
                arg(a, "measured").as_bool().expect("measured bool"),
            )?;
            logsim::rows_to_dict(&rows)
        }
        "default_log" => logsim::default_log(
            arg(a, "version"),
            arg(a, "date"),
            arg(a, "cores"),
            arg(a, "host"),
            a.get("target")
                .and_then(Value::as_str)
                .unwrap_or(logsim::DEFAULT_TARGET),
        ),
        "wind" => Value::from(logsim::wind(arg(a, "profile"))?),
        "in_flight" => opt_int(logsim::in_flight(arg(a, "profile"), hosts(a))?),
        "health_text" => Value::from(logsim::health_text(
            arg(a, "profile"),
            arg(a, "log"),
            arg(a, "inflight").as_i64().map(i128::from),
        )?),
        "elapsed_label" => Value::from(logsim::elapsed_label(
            arg(a, "seconds").as_f64().expect("seconds"),
        )?),
        "fill" => Value::from(logsim::fill(
            arg(a, "text"),
            arg(a, "ctx").as_object().unwrap_or(&empty),
        )?),
        "claims" => claims::claims(arg(a, "cfg"))?,
        "normalize" => claims::normalize(arg(a, "cid").as_str().expect("cid"), arg(a, "raw"))?,
        "duration_s" => opt_int(claims::duration_s(arg(a, "text").as_str().expect("text"))?),
        "job_interval" => opt_int(claims::job_interval(
            arg(a, "text").as_str().expect("text"),
            arg(a, "job").as_str().expect("job"),
        )?),
        "cited" => match claims::cited(arg(a, "claim"))? {
            Some((repo, path, job)) => json!([repo, path, job]),
            None => Value::Null,
        },
        "verify_scrape_interval" => {
            let files = arg(a, "files");
            let (out, printed) =
                claims::verify_scrape_interval(arg(a, "claims"), |repo, sha, path| {
                    files
                        .get(format!("{repo}|{}|{path}", to_str(sha)))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })?;
            json!({"claims": out, "stdout": printed.map_or(String::new(), |l| l + "\n")})
        }
        other => panic!("unknown fn {other}"),
    })
}

#[test]
fn logsim_and_claims_match_python() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join("stats")
        .join("logsim");
    let read = |name: &str| {
        std::fs::read_to_string(dir.join(name))
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            .replace("\r\n", "\n")
    };
    let cases: Vec<Value> = serde_json::from_str(&read("cases.json")).expect("cases.json");
    assert!(cases.len() >= 25, "only {} cases", cases.len());
    let mut failed = Vec::new();
    for c in &cases {
        let name = c["name"].as_str().unwrap();
        let res = match run(c["fn"].as_str().unwrap(), &c["args"]) {
            Ok(v) => json!({ "ok": v }),
            Err(e) => json!({ "raises": exc_line(&e) }),
        };
        let got = dumps(&res, 1) + "\n";
        let want = read(&format!("{name}.json"));
        if got != want {
            failed.push(format!("--- {name}\nwant:\n{want}\ngot:\n{got}"));
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {} cases differ:\n{}",
        failed.len(),
        cases.len(),
        failed.join("\n")
    );
}
