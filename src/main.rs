use bsr::readme::{self, Env};
use clap::{Parser, Subcommand};
use similar::TextDiff;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "bsr",
    version,
    about = "BenjaminSRussell profile README and chart tooling"
)]
struct Cli {
    /// Repository root (where README.md, chart.toml and assets/ live)
    #[arg(long, global = true, default_value = ".")]
    root: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Fill README.md's build-written regions from chart.toml and assets/stats.json
    Readme {
        #[arg(long)]
        readme: Option<PathBuf>,
        #[arg(long)]
        cfg: Option<PathBuf>,
        #[arg(long)]
        stats: Option<PathBuf>,
        /// Exit 1 with a diff if the README is stale
        #[arg(long)]
        check: bool,
        /// Print instead of writing
        #[arg(long)]
        stdout: bool,
        /// Use the [alt] templates, not the sheets' alt text
        #[arg(long)]
        no_sheet_alts: bool,
    },
}

struct ReadmeArgs {
    readme_path: PathBuf,
    default_readme: PathBuf,
    cfg_path: PathBuf,
    stats_path: PathBuf,
    check: bool,
    stdout: bool,
    no_sheet_alts: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Readme {
            readme,
            cfg,
            stats,
            check,
            stdout,
            no_sheet_alts,
        } => {
            let root = cli.root;
            let default_readme = root.join("README.md");
            let args = ReadmeArgs {
                readme_path: readme.unwrap_or_else(|| default_readme.clone()),
                cfg_path: cfg.unwrap_or_else(|| root.join("chart.toml")),
                stats_path: stats.unwrap_or_else(|| root.join("assets").join("stats.json")),
                default_readme,
                check,
                stdout,
                no_sheet_alts,
            };
            run_readme(&root, &args)
        }
    }
}

/// Python reads text with universal newlines (CRLF and lone CR become LF); the file keeps its own style on write.
fn read_text(path: &Path) -> std::io::Result<(String, bool)> {
    let raw = std::fs::read_to_string(path)?;
    let crlf = raw.contains("\r\n");
    Ok((raw.replace("\r\n", "\n").replace('\r', "\n"), crlf))
}

fn run_readme(root: &Path, a: &ReadmeArgs) -> ExitCode {
    let (cfg, stats) = match readme::load(&a.cfg_path, &a.stats_path) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let (before, crlf) = match read_text(&a.readme_path) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("error: {}: {e}", a.readme_path.display());
            return ExitCode::from(2);
        }
    };
    // The README's own folder is the root for the license and log lede unless it is the default README.
    let readme_dir = match a.readme_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let env = Env {
        root: if a.readme_path == a.default_readme {
            root
        } else {
            readme_dir
        },
        repo_root: root,
    };
    let mut warnings = Vec::new();
    let after = match readme::render(&before, &cfg, &stats, &env, !a.no_sheet_alts, &mut warnings) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };
    for w in &warnings {
        eprintln!("WARNING: {w}");
    }
    if a.stdout {
        print!("{after}");
        return ExitCode::SUCCESS;
    }
    if after == before {
        println!("README.md is current");
        return ExitCode::SUCCESS;
    }
    if a.check {
        let diff = TextDiff::from_lines(&before, &after);
        print!(
            "{}",
            diff.unified_diff()
                .header("README.md (committed)", "README.md (rendered)")
        );
        return ExitCode::from(1);
    }
    let out = if crlf {
        after.replace('\n', "\r\n")
    } else {
        after
    };
    if let Err(e) = std::fs::write(&a.readme_path, out) {
        eprintln!("error: {}: {e}", a.readme_path.display());
        return ExitCode::from(2);
    }
    println!(
        "wrote {}",
        a.readme_path
            .strip_prefix(root)
            .unwrap_or(&a.readme_path)
            .display()
    );
    ExitCode::SUCCESS
}
