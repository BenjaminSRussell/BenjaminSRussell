"""Generate the chart goldens for tests/charts_parity.rs from the original Python build.

Copies chart.toml, scripts/ and tests/fixtures/stats.json into a scratch root, runs
`python3 scripts/build_assets.py --heartbeat --stats tests/fixtures/stats.json [sheets]` there (so the run never
touches the committed assets/), and writes every SVG plus build-report.json to one folder per build:

    tests/golden/charts/        the default build (the hero, every edition)
    tests/golden/charts_blank/  `_blank`, every edition
    tests/golden/charts_instruments/  `instruments`, every edition
    tests/golden/charts_approaches/  `approaches`, every edition

The report's two path fields ("svg", "stats") use the OS separator in Python (os.path.relpath); they are
written with "/" so the goldens are the same on every OS, and the Rust test normalises its own the same way.

usage: python3 tests/golden/gen_charts_golden.py [folder ...]   (default: every folder)
"""
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))

# (golden folder, extra build arguments)
BUILDS = [
    ("charts", []),
    ("charts_blank", ["_blank"]),
    ("charts_instruments", ["instruments"]),
    ("charts_approaches", ["approaches"]),
]


def copy_lf(src: str, dst: str) -> None:
    """Copy a text input with LF line ends, as the workflow's Linux checkout has it (a Windows checkout may
    carry CRLF, which would change the stats' sha256 that the sheets and the report print)."""
    with open(src, "rb") as fh:
        data = fh.read().replace(b"\r\n", b"\n")
    with open(dst, "wb") as fh:
        fh.write(data)


def build(folder: str, extra: list[str]) -> int:
    out = os.path.join(HERE, folder)
    with tempfile.TemporaryDirectory() as tmp:
        copy_lf(os.path.join(ROOT, "chart.toml"), os.path.join(tmp, "chart.toml"))
        shutil.copytree(os.path.join(ROOT, "scripts"), os.path.join(tmp, "scripts"),
                        ignore=shutil.ignore_patterns("__pycache__"))
        os.makedirs(os.path.join(tmp, "tests", "fixtures"))
        copy_lf(os.path.join(ROOT, "tests", "fixtures", "stats.json"), os.path.join(tmp, "tests", "fixtures", "stats.json"))
        env = dict(os.environ, PYTHONDONTWRITEBYTECODE="1")
        env.pop("SOURCE_DATE_EPOCH", None)
        env.pop("MOTION", None)
        r = subprocess.run([sys.executable, "scripts/build_assets.py", "--heartbeat", "--stats",
                            os.path.join("tests", "fixtures", "stats.json"), *extra], cwd=tmp, env=env)
        if r.returncode:
            return r.returncode
        if os.path.isdir(out):
            shutil.rmtree(out)
        os.makedirs(out)
        v9 = os.path.join(tmp, "assets", "v9")
        for name in sorted(os.listdir(v9)):
            shutil.copy(os.path.join(v9, name), out)
        with open(os.path.join(tmp, "assets", "build-report.json"), "rb") as fh:
            report = fh.read().replace(b"\r\n", b"\n")   # Python writes text mode: CRLF on Windows
        lines = []
        for line in report.split(b"\n"):
            s = line.lstrip()
            if s.startswith(b'"svg": ') or s.startswith(b'"stats": '):
                line = line.replace(b"\\\\", b"/")
            lines.append(line)
        with open(os.path.join(out, "build-report.json"), "wb") as fh:
            fh.write(b"\n".join(lines))
    print(f"wrote {out}")
    return 0


def main() -> int:
    only = sys.argv[1:]
    unknown = [f for f in only if f not in {folder for folder, _ in BUILDS}]
    if unknown:
        print(f"unknown golden folders: {', '.join(unknown)}", file=sys.stderr)
        return 2
    for folder, extra in BUILDS:
        if only and folder not in only:
            continue
        rc = build(folder, extra)
        if rc:
            return rc
    return 0


if __name__ == "__main__":
    sys.exit(main())
