//! `readme-render`: fill the inline figures in README.md from assets/stats.json.
//!
//!     cargo run -- --check     exit 1 if the README is stale
//!     cargo run -- --stdout    print the rendered README
//!     cargo run                rewrite README.md in place (only if it changes)

use readme_render::render::render;
use std::path::PathBuf;
use std::process::ExitCode;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/..");

fn main() -> ExitCode {
    let mut readme = PathBuf::from(format!("{ROOT}/README.md"));
    let mut stats_path = PathBuf::from(format!("{ROOT}/assets/stats.json"));
    let mut check = false;
    let mut stdout = false;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--readme" => {
                i += 1;
                readme = PathBuf::from(args.get(i).cloned().unwrap_or_default());
            }
            "--stats" => {
                i += 1;
                stats_path = PathBuf::from(args.get(i).cloned().unwrap_or_default());
            }
            "--check" => check = true,
            "--stdout" => stdout = true,
            other => {
                eprintln!("unknown argument: {other}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    let before = match std::fs::read_to_string(&readme) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cannot read {}: {e}", readme.display());
            return ExitCode::from(2);
        }
    };
    let stats: serde_json::Value = match std::fs::read_to_string(&stats_path)
        .map_err(|e| e.to_string())
        .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
    {
        Ok(v) => v,
        Err(e) => {
            eprintln!("cannot read {}: {e}", stats_path.display());
            return ExitCode::from(2);
        }
    };

    let rendered = render(&before, &stats);
    if !rendered.missing_figures.is_empty() {
        eprintln!(
            "WARNING: no figure for inline keys: {}",
            rendered.missing_figures.join(", ")
        );
    }
    if !rendered.blocks_not_ported.is_empty() {
        eprintln!(
            "note: block regions left as written (Python renderer owns them): {}",
            rendered.blocks_not_ported.join(", ")
        );
    }

    if stdout {
        print!("{}", rendered.text);
        return ExitCode::SUCCESS;
    }
    if rendered.text == before {
        println!("README.md is current");
        return ExitCode::SUCCESS;
    }
    if check {
        println!("README.md is stale: inline figures differ from assets/stats.json");
        return ExitCode::from(1);
    }
    if let Err(e) = std::fs::write(&readme, &rendered.text) {
        eprintln!("cannot write {}: {e}", readme.display());
        return ExitCode::from(2);
    }
    println!("wrote {}", readme.display());
    ExitCode::SUCCESS
}
