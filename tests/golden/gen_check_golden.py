"""Generate the gate golden for tests/check_parity.rs from the original Python check.py.

Lays out a scratch root from the committed fixtures (chart.toml, scripts/, tests/fixtures/README.md, stats.json and
log.json as README.md and assets/), builds the hero with the Python build, runs
`check.py --tier fast --dev --only <plug-ins>` there and writes its exit code and stdout to tests/golden/check/fast.txt.
`data` and `expiry` are left out: they judge against today's date. Text inputs are copied with LF (as on Linux);
the per-plug-in timings become "N ms" and path separators "/", and the Rust test normalises its output the same way.

usage: python3 tests/golden/gen_check_golden.py
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
OUT = os.path.join(HERE, "check", "fast.txt")
PLUGINS = "alt,bounds,contrast,flash,legend,log,motion,position,readme,size,strings,type,xml"


def copy_lf(src: str, dst: str) -> None:
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    with open(src, "rb") as fh:
        data = fh.read().replace(b"\r\n", b"\n")
    with open(dst, "wb") as fh:
        fh.write(data)


def normalise(text: str) -> str:
    text = text.replace("\r\n", "\n").replace("\\", "/")
    return re.sub(r"(?m)^(-- .* finding\(s\)) +\d+ ms$", r"\1 N ms", text)


def main() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        copy_lf(os.path.join(ROOT, "chart.toml"), os.path.join(tmp, "chart.toml"))
        fx = os.path.join(ROOT, "tests", "fixtures")
        copy_lf(os.path.join(fx, "README.md"), os.path.join(tmp, "README.md"))
        copy_lf(os.path.join(fx, "stats.json"), os.path.join(tmp, "assets", "stats.json"))
        copy_lf(os.path.join(fx, "log.json"), os.path.join(tmp, "assets", "log.json"))
        shutil.copytree(os.path.join(ROOT, "scripts"), os.path.join(tmp, "scripts"),
                        ignore=shutil.ignore_patterns("__pycache__"))
        env = dict(os.environ, PYTHONDONTWRITEBYTECODE="1", PYTHONIOENCODING="utf-8")
        for k in ("SOURCE_DATE_EPOCH", "MOTION", "GITHUB_STEP_SUMMARY"):
            env.pop(k, None)
        r = subprocess.run([sys.executable, "scripts/build_assets.py", "--heartbeat", "-q"], cwd=tmp, env=env)
        if r.returncode:
            return r.returncode
        r = subprocess.run([sys.executable, "scripts/check.py", "--tier", "fast", "--dev", "--only", PLUGINS],
                           cwd=tmp, env=env, capture_output=True, text=True, encoding="utf-8")
        os.makedirs(os.path.dirname(OUT), exist_ok=True)
        with open(OUT, "w", encoding="utf-8", newline="\n") as fh:
            fh.write(f"exit {r.returncode}\n" + normalise(r.stdout))
    print(f"wrote {OUT}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
