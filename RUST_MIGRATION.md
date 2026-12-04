# Rust migration plan

This repository builds the profile README: a weekly SVG hero, the written page, and the figures
inside it. The build is Python 3 with a small Node toolchain. This document records where Rust
fits, what has been ported, and what stays where it is.

## Current stack

- **Python 3** (`scripts/`, about 18k lines including tests): stats collection (`data/`), SVG
  drawing (`chartlib/`, `sheets/`), typography (`typeset.py`, `fonts/`), the checks (`checks/`),
  and the README renderer (`render_readme.py`, 648 lines).
- **Node / ESM** (`scripts/render.mjs`, `scripts/social.mjs`, `scripts/perf_check.js`): rendering and
  performance checks.
- **Configuration**: `chart.toml` (every printed string and the build knobs), `assets/stats.json`
  (measured data, written by `build_stats.py`), `assets/log.json`.
- **CI**: three GitHub Actions workflows (`perf.yml`, `profile.yml`, `links.yml`). Tests run with
  `python3 -m unittest discover -s tests`.

## What converts, and why

Rust suits the parts that are pure, deterministic and run on every build: text transforms over
`README.md` and the stats model. Those parts are small, have clear inputs and outputs, and benefit
from a type-checked model.

| Piece | Python today | Plan | Status |
| --- | --- | --- | --- |
| Inline figure filling (`<!-- n:key -->`) | `render_readme.py` | Rust | **Ported** (`rust/`) |
| Block marker filling (`<!-- name:start -->`) | `render_readme.py` | Rust | **Engine ported**; block content still Python |
| Number, date, and "k" formatting | `render_readme.py` | Rust | **Ported**, tested against Python behaviour |
| Stats model validation (`build_stats.py`, `data/model.py`) | Python | Rust (phase 3) | Planned |
| SVG chart drawing (`chartlib/`, `sheets/`) | Python | Stays for now | See below |

## What stays, and why

- **SVG drawing and typesetting** (`chartlib/`, `sheets/`, `typeset.py`, `svgkit.py`). The code is
  coupled to Python font metrics via `fonttools`, and the visual regression checks in `checks/` run
  against the Python output. Porting it would mean re-validating every sheet by eye. That is a
  separate project and is not started.
- **Data collection** (`data/github.py`, `pypi.py`, `releases.py`). These are I/O bound, depend on
  the GitHub GraphQL and REST APIs, and are only a few hundred lines of glue. Rust gains little.
- **Node rendering and the social card** (`render.mjs`, `social.mjs`). They depend on a headless
  browser and the JavaScript canvas stack. Leave them alone.
- **Tests.** The Python `unittest` suite stays the reference oracle while the Rust port is in
  progress. The Rust integration test checks the committed `README.md` byte for byte.

## Crate choices

The crate is `rust/` (package `readme-render`), with two dependencies:

- `regex`: marker and key matching, with the same `(?s)` and lazy-match semantics that
  `render_readme.py` relies on.
- `serde_json`: reads `assets/stats.json`.

No date crate is used. Calendar validation is a small local implementation, because the README only
needs validity checks and the English month abbreviations. `chart.toml` is not read yet; that needs
`toml` and is part of phase 2.

## Phased plan

1. **Done.** Inline figures, the marker engine, and the formatters, with a CLI (`--check`, `--stdout`,
   `--stats`, `--readme`). Output matches `scripts/render_readme.py --stdout` byte for byte on the
   committed README and on a modified stats file, for the inline figures it covers.
2. **Next.** Port the block fillers that depend only on `stats.json` and `chart.toml`: `position`,
   `contact`, `notices`, `survey`, `license`. Add a `toml` dependency for `chart.toml`.
3. **Then.** Port `facts:<repo>` and the `picture:*` migration. Port the stats model validation in
   `build_stats.py` so the Rust side can reject a malformed `stats.json`.
4. **Later, optional.** Decide whether the SVG pipeline moves. This is a larger decision and needs
   the visual checks in `checks/` to be the acceptance bar.

Each phase ends with the same test: the Rust output equals the Python output for the committed
README, and the Python test suite stays green.

## How to build and test

```sh
cd rust
cargo build
cargo test          # unit tests and tests/readme_matches_python.rs
cargo fmt --check
cargo clippy --all-targets

# Compare with the Python renderer (run from the repository root)
cargo run --manifest-path rust/Cargo.toml -- --check   # exit 1 when inline figures are stale
python3 scripts/render_readme.py --check
```

The Python suite is unchanged: `python3 -m unittest discover -s tests`.

## Risks

- **Silent divergence.** Two renderers that must agree can drift. The integration test and the
  side-by-side diff are the guard. Remove the Python block filler only after phase 2 has the same
  byte-for-byte result.
- **Unported blocks.** `--check` on the Rust binary only checks inline figures. It reports the
  blocks it leaves as written, so it cannot yet catch a stale picture, survey or facts line. Run the
  Python `--check` as well until phase 3 lands.
- **Format edge cases.** Python's `round` is banker's rounding and `int()` truncates. The Rust port
  mirrors both (`round_ties_even`, truncation). Invalid dates are skipped in `fmt_days` where Python
  raises. This only matters for malformed input, not for the committed data.
- **Two sources of config.** `chart.toml` still feeds the Python renderer only. The Rust figures
  omit `login`, `release`, `name` and `notices_n` until phase 2.
