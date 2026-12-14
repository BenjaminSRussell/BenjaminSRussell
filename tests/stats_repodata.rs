//! `bsr survey` (scripts/fetch_repodata.py) against goldens from the original Python
//! (tests/golden/gen_stats_repodata.py): the printed table and the --json dump, byte for byte.

use bsr::stats::repodata::{dump_rows, report};
use serde_json::Value;

#[test]
fn table_and_dump_match_python() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/stats/repodata/cases.json"
    );
    let cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert!(!cases.is_empty());
    let mut bad = Vec::new();
    for c in &cases {
        let name = c["case"].as_str().unwrap();
        let names: Vec<String> = c["names"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        let results: Vec<(String, Option<Value>)> = c["results"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), (!v.is_null()).then(|| v.clone())))
            .collect();
        let (table, rows) = report(&names, &results);
        if table != c["stdout"].as_str().unwrap() {
            bad.push(format!(
                "{name}: table\n--- rust\n{table}--- python\n{}",
                c["stdout"].as_str().unwrap()
            ));
        }
        let dumped = dump_rows(&rows);
        if dumped != c["json"].as_str().unwrap() {
            bad.push(format!(
                "{name}: json\n--- rust\n{dumped}--- python\n{}",
                c["json"].as_str().unwrap()
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {} cases differ:\n{}",
        bad.len(),
        cases.len(),
        bad.join("\n")
    );
}
