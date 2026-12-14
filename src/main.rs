use bsr::build_assets;
use bsr::check;
use bsr::pyfmt::Num;
use bsr::readme::{self, Env};
use bsr::typeset::{Opts, Typeset};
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
    /// Build the chart sheets (the hero, every edition) and the build report, as scripts/build_assets.py
    Charts {
        /// Sheet names (default: the hero)
        names: Vec<String>,
        /// Comma-separated sheet names
        #[arg(long)]
        sheets: Option<String>,
        /// Comma-separated edition names (default: every edition)
        #[arg(long)]
        editions: Option<String>,
        /// Output folder (default assets/v9)
        #[arg(long)]
        out: Option<PathBuf>,
        /// Build report path (default assets/build-report.json)
        #[arg(long)]
        report: Option<PathBuf>,
        #[arg(long)]
        cfg: Option<PathBuf>,
        #[arg(long)]
        stats: Option<PathBuf>,
        /// Draw from cache (marks the report and stats as cache-failed)
        #[arg(long)]
        no_sounding: bool,
        /// Type the heartbeat line on the log (default; accepted for parity, the hero has no log)
        #[arg(long, conflicts_with = "no_heartbeat")]
        heartbeat: bool,
        #[arg(long)]
        no_heartbeat: bool,
        /// Print sheets and editions, build nothing
        #[arg(long)]
        list: bool,
        #[arg(short, long)]
        quiet: bool,
    },
    /// Set a line of text as outlines (scripts/typeset.py): prints the glyph defs and the run, or its width
    Typeset {
        text: String,
        /// Type role (display, label, ...)
        #[arg(long, default_value = "label")]
        role: String,
        #[arg(long, default_value = "desk")]
        scale: String,
        #[arg(long, default_value = "day")]
        edition: String,
        #[arg(long, default_value_t = 0.0)]
        x: f64,
        #[arg(long, default_value_t = 0.0)]
        y: f64,
        #[arg(long)]
        size: Option<f64>,
        #[arg(long)]
        tracking: Option<f64>,
        /// start, middle or end
        #[arg(long, default_value = "start")]
        anchor: String,
        /// Print only the advance width
        #[arg(long)]
        width: bool,
    },
    /// Put the sheets on the orphan `chart` branch as one force-pushed commit, as scripts/publish_chart.py
    Publish {
        /// Build the commit object, print the tree, push nothing
        #[arg(long)]
        dry_run: bool,
        #[arg(long, default_value = bsr::publish::BRANCH)]
        branch: String,
        #[arg(long, default_value = "origin")]
        remote: String,
        /// Build report (default assets/build-report.json)
        #[arg(long)]
        report: Option<PathBuf>,
        /// Social preview folder (default social/)
        #[arg(long)]
        social: Option<PathBuf>,
        #[arg(short, long)]
        message: Option<String>,
    },
    /// Take the day's soundings and write assets/stats.json v2, as scripts/build_stats.py
    Stats {
        #[arg(long, value_parser = ["live", "cache", "cache-failed"])]
        mode: Option<String>,
        /// Output (default assets/stats.json)
        #[arg(long)]
        out: Option<PathBuf>,
        /// The previous stats.json to carry fields from (default: assets/stats.json)
        #[arg(long)]
        cache: Option<PathBuf>,
        /// Do not touch assets/log.json
        #[arg(long)]
        no_log: bool,
        #[arg(long, default_value_t = 6)]
        workers: usize,
        /// Survey only these repositories
        repos: Vec<String>,
    },
    /// Survey the repositories themselves and print a table, as scripts/fetch_repodata.py (does not write stats.json)
    Survey {
        /// Write the records (without history) to this file
        #[arg(long = "json")]
        json_out: Option<PathBuf>,
        #[arg(long, default_value_t = 6)]
        workers: usize,
        /// Repositories to survey (default: the repos in assets/stats.json)
        repos: Vec<String>,
    },
    /// The chart's gate, as scripts/check.py: exit 0 pass, 1 fail, 2 pass with warnings, 3 could not check
    Check {
        /// All three tiers
        #[arg(long)]
        ci: bool,
        /// --ci plus release-only checks
        #[arg(long)]
        release: bool,
        /// Local iteration: permit seeded data, print info
        #[arg(long)]
        dev: bool,
        /// Comma-separated sheet names and/or check names
        #[arg(long)]
        only: Option<String>,
        /// Comma-separated tiers to run (fast,render,perf)
        #[arg(long)]
        tier: Option<String>,
        /// Where the SVGs are (default from chart.toml: assets/v9)
        #[arg(long)]
        out_dir: Option<PathBuf>,
        /// Build report to check against (default assets/build-report.json)
        #[arg(long)]
        report: Option<PathBuf>,
        /// Append a Markdown summary here (default $GITHUB_STEP_SUMMARY)
        #[arg(long)]
        summary: Option<PathBuf>,
        #[arg(short, long)]
        quiet: bool,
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
        Cmd::Publish {
            dry_run,
            branch,
            remote,
            report,
            social,
            message,
        } => {
            let root = build_assets::abspath(&cli.root);
            let opts = bsr::publish::Opts {
                branch,
                remote,
                dry_run,
                report: report.unwrap_or_else(|| root.join("assets").join("build-report.json")),
                social: social.unwrap_or_else(|| root.join("social")),
                message,
            };
            match bsr::publish::publish(&root, &opts) {
                Ok(code) => ExitCode::from(code as u8),
                Err(e) => {
                    eprintln!("{}", e.render());
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Stats {
            mode,
            out,
            cache,
            no_log,
            workers,
            repos,
        } => {
            let root = build_assets::abspath(&cli.root);
            let opts = bsr::stats::run::Opts {
                mode,
                out: out.unwrap_or_else(|| root.join("assets").join("stats.json")),
                cache,
                write_log: !no_log,
                workers,
                repos,
                workdir: None,
            };
            match bsr::stats::run::main(&root, &opts) {
                Ok(_) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Survey {
            json_out,
            workers,
            repos,
        } => {
            let root = build_assets::abspath(&cli.root);
            let opts = bsr::stats::repodata::Opts {
                repos,
                json_out,
                workers,
            };
            match bsr::stats::repodata::main(&root, &opts) {
                Ok(_) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Check {
            ci,
            release,
            dev,
            only,
            tier,
            out_dir,
            report,
            summary,
            quiet,
        } => {
            let tiers = tier
                .as_deref()
                .filter(|t| !t.is_empty())
                .map(check::split_list);
            if tiers
                .as_ref()
                .is_some_and(|t| t.iter().any(|x| !check::TIERS.contains(&x.as_str())))
            {
                eprint!("{}", check::USAGE);
                eprintln!("check.py: error: tiers must be among ('fast', 'render', 'perf')");
                return ExitCode::from(2);
            }
            let summary = summary.or_else(|| {
                std::env::var_os("GITHUB_STEP_SUMMARY")
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
            });
            let root = build_assets::abspath(&cli.root);
            let opts = check::Opts {
                ci,
                release,
                dev,
                only: only
                    .as_deref()
                    .filter(|o| !o.is_empty())
                    .map(check::split_list),
                tiers,
                out_dir,
                report,
                quiet,
                summary,
            };
            let stdout = std::io::stdout();
            match check::run(&root, &opts, &mut stdout.lock()) {
                Ok(code) => ExitCode::from(code),
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Charts {
            names,
            sheets,
            editions,
            out,
            report,
            cfg,
            stats,
            no_sounding,
            heartbeat: _,
            no_heartbeat: _,
            list,
            quiet,
        } => {
            if list {
                let on_request: Vec<&str> = build_assets::ALL_SHEETS
                    .iter()
                    .filter(|n| !build_assets::SHEETS.contains(n))
                    .copied()
                    .collect();
                println!(
                    "sheets: {} · on request: {}",
                    build_assets::SHEETS.join(" "),
                    on_request.join(" ")
                );
                let eds: Vec<&str> = bsr::edition::EDITIONS.iter().map(|e| e.name).collect();
                println!("editions: {}", eds.join(" "));
                return ExitCode::SUCCESS;
            }
            let root = cli.root;
            let mut sheet_list = split(sheets.as_deref()).unwrap_or_default();
            sheet_list.extend(names);
            let args = build_assets::Args {
                editions: split(editions.as_deref()),
                no_sounding,
                sheets: if sheet_list.is_empty() {
                    None
                } else {
                    Some(sheet_list)
                },
                out: out.unwrap_or_else(|| root.join("assets").join("v9")),
                report: report.unwrap_or_else(|| root.join("assets").join("build-report.json")),
                cfg: cfg.unwrap_or_else(|| root.join("chart.toml")),
                stats: stats.unwrap_or_else(|| root.join("assets").join("stats.json")),
                quiet,
            };
            match build_assets::run(&root, &args) {
                Ok(0) => ExitCode::SUCCESS,
                Ok(_) => ExitCode::from(1),
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::from(1)
                }
            }
        }
        Cmd::Typeset {
            text,
            role,
            scale,
            edition,
            x,
            y,
            size,
            tracking,
            anchor,
            width,
        } => {
            let mut k = Typeset::new(&cli.root);
            k.begin_asset("typeset", "");
            let o = Opts {
                edition: edition.as_str(),
                scale: Some(scale.as_str()),
                size: size.map(num),
                tracking,
                anchor: Some(anchor.as_str()),
                ..Default::default()
            };
            if width {
                return match k.text_width(&text, &role, &o) {
                    Ok(w) => {
                        println!("{}", bsr::pyv::float_repr(w));
                        ExitCode::SUCCESS
                    }
                    Err(e) => {
                        eprintln!("error: {e}");
                        ExitCode::from(1)
                    }
                };
            }
            match k.text(&text, num(x), num(y), &role, &o) {
                Ok(run) => {
                    println!("<defs>{}</defs>", k.glyph_defs());
                    println!("{run}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::from(1)
                }
            }
        }
    }
}

/// A command-line number as Python would hold it: whole numbers as int.
fn num(v: f64) -> Num {
    if v == v.trunc() && v.abs() < 1e15 {
        Num::I(v as i64)
    } else {
        Num::F(v)
    }
}

/// `_split`: comma- or space-separated names.
fn split(s: Option<&str>) -> Option<Vec<String>> {
    let s = s?;
    let v: Vec<String> = s
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect();
    if s.is_empty() { None } else { Some(v) }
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
