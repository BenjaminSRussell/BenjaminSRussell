# Porting scripts/ to Rust (`bsr`)

The `bsr` crate replaces the Python the weekly job (`.github/workflows/profile.yml`) runs, one step at a time,
with byte-identical output on the same inputs. The Python stays in the repository and its unittest suite keeps
passing; the workflow switches to the Rust subcommand once the owner merges the port.

| Workflow step | Python | Rust | Parity |
|---|---|---|---|
| README render | `scripts/render_readme.py` | `bsr readme` | `tests/readme_parity.rs` |
| Chart build (the hero, 8 editions, `assets/build-report.json`) | `scripts/build_assets.py --heartbeat` | `bsr charts --heartbeat` | `tests/charts_parity.rs` |
| Same, cache-failed run | `scripts/build_assets.py --no-sounding --heartbeat` | `bsr charts --no-sounding --heartbeat` | same code path |
| Gate (`fast`, `render`, `perf` tiers) | `scripts/check.py --tier fast,render` | `bsr check --tier fast,render` | `tests/golden/check_parity.sh` |
| Typeset (text to outlines, inside the chart build) | `scripts/typeset.py` (fontTools, read-only) | `bsr::typeset` + `bsr::font`; `bsr typeset` for one line | through the chart goldens |

The workflow would call, from the repository root:

```sh
bsr charts --heartbeat                 # was: python3 scripts/build_assets.py --heartbeat
bsr charts --no-sounding --heartbeat   # was: python3 scripts/build_assets.py --no-sounding --heartbeat
```

`bsr charts` takes the same options as `build_assets.py` (`names...`, `--sheets`, `--editions`, `--out`,
`--report`, `--cfg`, `--stats`, `--no-sounding`, `--heartbeat`/`--no-heartbeat`, `--list`, `-q`), honours
`MOTION=off`, `[motion] enabled = false` and `SOURCE_DATE_EPOCH`, prints the same lines, and exits 1 on any problem.

## How parity was checked

`tests/golden/gen_charts_golden.py` runs the Python build on `tests/fixtures/stats.json` and writes the goldens to
`tests/golden/charts/`; `cargo test` checks every SVG (by Python's own sha256 and by text) and the report byte for byte.
The test and the generator copy the fixture and chart.toml with LF line ends, as the workflow's Linux checkout
has them: a Windows checkout (core.autocrlf) carries CRLF, which changes the stats' sha256 the sheets print. The
goldens made this way by Python on Windows and on Linux are byte-identical. The report's two path fields (`svg`, `stats`) come from `os.path.relpath`, which uses the OS separator; Rust does the
same, and the goldens store them with `/` so the test runs on any OS.

`tests/golden/charts_parity.sh <bsr binary>` runs Python and Rust side by side on 15 input sets: the fixture
(default, `--no-sounding`, `MOTION=off`, `SOURCE_DATE_EPOCH`, an edition subset) and, for each of the five commits
that changed `assets/stats.json` (`a05af3a`, `d253286`, `e9b111a`, `0af497e`, `4dae0ad`), that commit's stats and log,
with and without `--no-sounding`. Every file left in the root, stdout, stderr and the exit status are compared. The only
normalisation: Python on Windows writes text mode (CRLF) and prints in the console code page, so the Python side runs
with `PYTHONIOENCODING=utf-8` (as on Linux) and CRs are stripped before comparing. On Linux (the workflow) Python writes
LF, as Rust does everywhere.

Implementation notes that matter for identity:

- `random.Random(str)` (MT19937 seeded through SHA-512), `gauss`, and `uniform` are reproduced exactly (`pyrand.rs`).
- Python's int/float distinction in the report (`400` vs `400.0`), `round()` half-even, `repr(float)` and
  `json.dump(indent=1, ensure_ascii=False)` are reproduced (`pyfmt.rs`, `pyjson.rs`).
- Python 3.12+ `sum()` of floats is Neumaier-compensated (`pyfmt::pysum`); a naive sum differs in the last bits of
  the report's run widths. The workflow runs Python 3.13; Python 3.11 or older would not match.
- Paths in the report and the `wrote` lines follow `pathutil.display_path` (absolute when on another drive).
- The gzip size uses zlib level 9 through `flate2`'s zlib backend, as CPython's `gzip` does.
- Fonts are read directly from `scripts/fonts/*.ttf` (cmap, hmtx, post names, GPOS pair kerning, GSUB ligatures,
  glyf outlines drawn as fontTools' glyf pen + SVGPathPen would).

## The gate (`bsr check`)

`bsr check` takes `check.py`'s options (`--ci`, `--release`, `--dev`, `--only`, `--tier`, `--out-dir`, `--report`,
`--summary` (default `$GITHUB_STEP_SUMMARY`), `-q`), runs the same plug-ins in the same order, prints the same lines
and the same verdict, appends the same Markdown summary and exits with the same code (0 pass, 1 fail, 2 warnings,
3 could not check). The per-plug-in timings in the `-- tier name n finding(s)  N ms` lines are the only output that
differs. The render and perf tiers still drive Playwright through `scripts/render.mjs` and `scripts/perf_check.js`
(Node), exactly as `frames.py` and `perf.py` do; only their judging moved to Rust.

`tests/golden/check_parity.sh <bsr binary>` builds a base per input set (HEAD and the stats, log and README of every
commit that changed `assets/stats.json`, each with its hero built) and runs Python and Rust on mutated copies that
drive each plug-in through its findings; cases live in `tests/golden/check_cases/*.sh`. The render and perf cases
replace the two Node tools with stubs that emit known rows, so every judging path runs without a browser.

## What stays in Python, and why

- **Font subsetting** (`scripts/fonts/subset.sh`, `pyftsubset`). A developer tool, not a workflow step: it is run by
  hand when the type changes, and its output (the committed `.ttf` files) is an input to both builds. A byte-identical
  re-implementation of fontTools' subsetter (table compilation, glyph ordering, checksums) is a large job for no
  workflow gain, so it stays on Python.
- **The five on-request sheets** (`soundings`, `approaches`, `log`, `instruments`, `footer`). The workflow builds only
  the hero (`SHEETS = ["hero"]`); the others are built by hand with `--sheets`. `bsr charts --sheets <name>` reports
  them as not ported and points to the Python command. The typeset functions only they use (`runs`, `sounding`,
  `text_on_path`) and the timeline's boat/opening motion are not ported for the same reason.
- **The rest of `scripts/`** (stats fetch, checks, publish, the Node renderers) is outside this step.
