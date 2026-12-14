"""Generate the goldens for tests/stats_tree.rs from scripts/data/tree.py.

Writes two files to tests/golden/stats/tree/:
  inputs.json    the fixture: small git repositories (path -> text, a few generated files), manifest texts for
                 deps_from, and chart.toml-like configs for lines_config. The Rust test reads the same file.
  expected.json  what the Python returns for them: lines_config, deps_from, and per (repository, name, config)
                 tree_facts, scan_head, lines_by_language and main_language; plus a directory that is no repository.

The repositories are built with git in a temporary directory (pinned dates, a fake identity, autocrlf off so a
Windows git keeps CRLF content as written); tree.py reads only blob contents and paths, so the commit ids do not
matter. Run from the worktree root:  python tests/golden/gen_stats_tree.py
"""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
OUT = os.path.join(HERE, "stats", "tree")
sys.path.insert(0, os.path.join(ROOT, "scripts"))

from data import tree  # noqa: E402

GIT_ENV = {
    "GIT_AUTHOR_NAME": "Test", "GIT_AUTHOR_EMAIL": "test@example.invalid", "GIT_AUTHOR_DATE": "2026-01-02T03:04:05+00:00",
    "GIT_COMMITTER_NAME": "Test", "GIT_COMMITTER_EMAIL": "test@example.invalid",
    "GIT_COMMITTER_DATE": "2026-01-02T03:04:05+00:00",
}
GITLINK = "1234567890abcdef1234567890abcdef12345678"

CARGO_ROOT = """[package]
name = "proj"
version = "0.1.0"

[dependencies]
serde = { version = "1", features = ["derive"] }
regex = "1"
"" = "1"

[dev-dependencies]
proptest = "1"

[target.'cfg(unix)'.dependencies]
libc = "0.2"
regex = "1"

[dependencies.tokio]
version = "1"
"""

CARGO_CRATE = """[package]
name = "a"
[dependencies]
anyhow = "1"
clap = "4"
"""

PYPROJECT = "[project]\nname = \"proj\"\ndependencies = [\n" + "".join(
    f'  "pkg{i:02d}>=1",\n' for i in range(30)) + '  "Requests[socks] ; python_version > \'3.8\'",\n]\n'

PACKAGE_JSON = '{"name": "web", "dependencies": {"react": "^18", "zod": "3"}, "devDependencies": {"vitest": "1"}}\n'

GO_MOD = """module example.invalid/proj

go 1.22

require (
\tgithub.com/spf13/cobra v1.8.0
\tgithub.com/foo/bar/v2 v2.0.1
\tgolang.org/x/sys v0.1.0 // indirect
)

require gopkg.in/yaml.v3 v3.0.1
"""

PACKAGE_SWIFT = """// swift-tools-version:5.9
import PackageDescription
let package = Package(
  name: "App",
  dependencies: [
    .package(url: "https://github.com/apple/swift-argument-parser.git", from: "1.0.0"),
    .package(name: "Local", path: "../Local"),
  ]
)
"""

RUST_MAIN = """fn main() {}

#[cfg(test)]
mod tests {
    #[test]
    fn a() {}
    #[tokio::test]
    async fn b() {}
    #[tokio::test(flavor = "multi_thread")]
    async fn c() {}
    #[rstest]
    fn d() {}
    \t#[ test ]
    fn e() {}
    #[testing]
    fn not_one() {}
    // #[test]
    fn nor_this() {}
}"""

PY_TESTS = """import pytest

def test_a():
    pass

async def test_b ():
    pass

  def test_(x):
    pass

def testx():
    pass

class T:
    def test_method(self):
        pass
"""

# path -> text, or {"repeat": text, "times": n} for a generated file. Every LANGUAGES extension appears.
PROJ = [
    ["src/main.rs", RUST_MAIN],
    ["src/lib.rs", "pub fn f() {}\n#[test]\nfn t() {}\n"],
    ["tests/integration.rs", "#[test]\nfn it() {}\n#[test]\nfn it2() {}\n"],
    ["crates/a/tests/deep.rs", "#[rstest]\nfn r() {}\n"],
    ["crates/a/src/lib.rs", "//! a\n"],
    ["app/test_api.py", PY_TESTS],
    ["app/thing_test.py", "def test_one():\n    pass\n"],
    ["app/helpers.py", "def test_not_collected():\n    pass\n"],
    ["app/win.py", "a = 1\r\nb = 2\r\n"],
    ["app/lone_cr.py", "a = 1\rb = 2\r"],
    ["app/.hidden.py", "x = 1\n"],
    ["app/.py", "not python\n"],
    ["go/server.go", "package main\n"],
    ["go/server_test.go", "package main\n\nfunc TestX(t *testing.T) {}\n"],
    ["web/app.ts", "export {}\n"],
    ["web/view.tsx", "export {}\n"],
    ["web/app.test.ts", "test('x', () => {})\n"],
    ["web/c.test.tsx", "test('x', () => {})\n"],
    ["web/d.test.js", "test('x', () => {})\n"],
    ["web/e.spec.ts", "it('x', () => {})\n"],
    ["web/f.spec.js", "it('not a test file', () => {})\n"],
    ["web/main.js", "1\n2\n3"],
    ["web/comp.jsx", "x\n"],
    ["web/mod.mjs", "x\n"],
    ["web/index.html", "<p>\n</p>\n"],
    ["web/site.css", "a{}\n"],
    ["web/site.scss", "a{}\nb{}\n"],
    ["ios/Foo.swift", "struct Foo {}\n"],
    ["ios/FooTests.swift", "import XCTest\n"],
    ["native/a.c", "int a;\n"],
    ["native/a.h", "int a;\n"],
    ["native/b.cc", "int b;\n"],
    ["native/b.cpp", "int b;\n"],
    ["native/b.hpp", "int b;\n"],
    ["native/bin.c", "MZ\u0000\u0001binary\n"],
    ["native/late_nul.c", {"repeat": "a", "times": 9000, "tail": "\u0000\n"}],
    ["native/exact.c", {"repeat": "a\n", "times": 262144}],
    ["native/huge.c", {"repeat": "x = 1;\n", "times": 90000}],
    ["scripts/run.sh", "#!/bin/sh\necho\n"],
    ["scripts/run.bash", "echo\n"],
    ["db/q.sql", "select 1;\n"],
    ["jvm/A.java", "class A {}\n"],
    ["jvm/B.kt", "class B\n"],
    ["misc/a.rb", "puts 1\n"],
    ["misc/empty.lua", ""],
    ["misc/a.m", "@end\n"],
    ["misc/s.metal", "x\n"],
    ["misc/s.glsl", "x\n"],
    ["misc/s.vert", "x\n"],
    ["misc/s.frag", "x\n"],
    ["misc/empty.zig", ""],
    ["misc/a.cs", "class A {}\n"],
    ["misc/a.php", "<?php\n"],
    ["misc/a.r", "x <- 1\n"],
    ["misc/Upper.R", "y <- 2\n"],
    ["misc/UPPER.PY", "z = 3\n"],
    ["misc/.bashrc", "alias x=y\n"],
    ["README.md", "# proj\n"],
    ["data.json", "{}\n"],
    ["node_modules/pkg/test_x.py", "def test_x():\n    pass\n"],
    ["vendor/lib.rs", "#[test]\nfn v() {}\n"],
    ["target/gen.rs", "fn g() {}\n"],
    ["build/x.c", "int x;\n"],
    ["dist/y.js", "y\n"],
    [".venv/z.py", "z\n"],
    ["venv/z.py", "z\n"],
    ["__pycache__/m.py", "m\n"],
    ["site-packages/s.py", "s\n"],
    ["third_party/t.cc", "t\n"],
    ["third_party/tests/x.rs", "#[test]\nfn t() {}\n"],
    ["src/engine/gen.c", "int gen;\nint gen2;\n"],
    ["src/engine/test_gen.py", "def test_gen():\n    pass\n"],
    ["src/engineer.c", "int e;\n"],
    [".github/workflows/ci.yml", "on: push\n"],
    [".github/workflows/release.yaml", "on: push\n"],
    [".github/workflows/notes.txt", "x\n"],
    [".github/workflows/sub/x.yml", "on: push\n"],
    ["Cargo.toml", CARGO_ROOT],
    ["crates/a/Cargo.toml", CARGO_CRATE],
    ["crates/a/deep/Cargo.toml", "[dependencies]\ndeep = \"1\"\n"],
    ["pyproject.toml", PYPROJECT],
    ["web/package.json", PACKAGE_JSON],
    ["go/go.mod", GO_MOD],
    ["ios/Package.swift", PACKAGE_SWIFT],
    ["requirements.txt", "flask\n"],
    ["bad/package.json", "{not json\n"],
]

REPOS = [
    {"dir": "proj", "files": PROJ, "gitlinks": ["deps/sub"]},
    {"dir": "docs", "files": [["README.md", "# docs\n"], ["data.json", "{}\n"], ["notes/a.txt", "x\n"]]},
    {"dir": "swiftish", "files": [["Sources/App.swift", "let a = 1\nlet b = 2\n"], ["tools/gen.py", "print(1)\n"],
                                  ["bin.rs", "\u0000\u0000"], ["Package.swift", PACKAGE_SWIFT]]},
    {"dir": "binonly", "files": [["blob.rs", "\u0000x\n"]]},
]

CONFIGS = {
    "none": None,
    "empty": {},
    "empty_lines": {"lines": {}},
    "empty_dirs": {"lines": {"exclude_dirs": []}},
    "custom": {"lines": {"exclude_dirs": ["app", "web"], "exclude": {"proj": ["/native/", "go"], "other": ["x"],
                                                                     "bad": "notalist", "none": []}}},
    "string_dirs": {"lines": {"exclude_dirs": "ab"}},
    # chart.toml's [lines] as of this commit (game_engine excludes src/engine)
    "chart": {"lines": {
        "exclude_dirs": ["node_modules", "vendor", "target", "build", "dist", ".venv", "venv", "__pycache__",
                         "site-packages", "third_party"],
        "exclude": {"game_engine": ["src/engine"]}}},
}

RUNS = [
    ["proj", "proj", "chart"], ["proj", "game_engine", "chart"], ["proj", "proj", "none"], ["proj", "proj", "custom"],
    ["proj", "proj", "empty_dirs"], ["docs", "docs", "chart"], ["swiftish", "swiftish", "chart"],
    ["binonly", "binonly", "none"],
]

DEPS = [
    ["Cargo.toml", CARGO_ROOT],
    ["Cargo.toml", CARGO_CRATE],
    ["Cargo.toml", "[dependencies]\na = \"1\"\n[target.x.dev-dependencies]\nb = \"1\"\n[target.y.dependencies]\nc = 1\n"],
    ["Cargo.toml", "dependencies = \"x\"\n"],
    ["Cargo.toml", "dependencies = 0\n[target.z.dependencies]\nq = 1\n"],
    ["Cargo.toml", "dependencies = [1]\n"],
    ["Cargo.toml", "target = [\"a\"]\n[dependencies]\nx = 1\n"],
    ["Cargo.toml", "[dependencies]\nx = 1\n[target]\nz = 1\n"],
    ["Cargo.toml", "[dependencies\nbroken"],
    ["Cargo.toml", "[dependencies]\nb = 1\na = 1\nb.version = 2\n"],
    ["Cargo.toml", "[dependencies]\r\nwin = \"1\"\r\n"],
    ["pyproject.toml", PYPROJECT],
    ["pyproject.toml", "[project]\ndependencies = [\"requests>=2\", \"  Django[x]\", \"-bad\", \"\\u3000spaced\", "
                       "\"numpy\", \"NUMPY\"]\n[tool.poetry.dependencies]\npython = \"^3.11\"\nClick = \"8\"\n"],
    ["pyproject.toml", "[project]\ndependencies = \"ab\"\n"],
    ["pyproject.toml", "[project.dependencies]\nx = 1\n"],
    ["pyproject.toml", "[project]\ndependencies = [1]\n"],
    ["pyproject.toml", "project = \"s\"\n"],
    ["pyproject.toml", "project = \"\"\n[tool.poetry.dependencies]\nA = 1\n"],
    ["pyproject.toml", "[tool.poetry]\ndependencies = [\"Aa\", \"python\", \"PYTHON\"]\n"],
    ["pyproject.toml", "[tool.poetry]\ndependencies = \"Py\"\n"],
    ["pyproject.toml", "[tool.poetry]\ndependencies = [1]\n"],
    ["pyproject.toml", "[project]\ndependencies = true\n"],
    ["pyproject.toml", "tool = 1\n"],
    ["pyproject.toml", "[tool]\npoetry = []\n[project]\ndependencies = [\"kept\"]\n"],
    ["package.json", PACKAGE_JSON],
    ["package.json", "{\"dependencies\": [\"a\"]}"],
    ["package.json", "[1, 2]"],
    ["package.json", "{not json"],
    ["package.json", "{\"dependencies\": null}"],
    ["package.json", "{\"dependencies\": {\"a\": 1, \"b\": 1, \"a\": 2, \"\": 3}}"],
    ["package.json", "{\"dependencies\": {}}"],
    ["go.mod", GO_MOD],
    ["go.mod", "require (\r\n\tg/h/ v1.0.0\r\n\t/ v1\r\n\tv2 v1.0.0\r\n\tnoversion\r\n\ta/b/v3x v3.0.0\r\n)\r\n"
               "replace a => b v1.0.0\nrequire z v1 // indirect\nrequire\tw/x v1.0.0\nrequire  y/z  v0.0.1\n"],
    ["go.mod", "require (\n\tk/l v1\n\trequire m/n v2\n)\nk2/l2 v1\n"],
    ["Package.swift", PACKAGE_SWIFT],
    ["Package.swift", ".package(url: \"https://x/y/\", from: \"1\")\n.package(name: \"N\", url: \"https://a/b.git\")\n"
                      ".package(path: \"../Local\")\n.package(\n  url:\n  \"https://h/multi.git.git\"\n)\n"
                      ".package(name:\"OnlyName\")\n.package(url: \"https://x/y\")"],
    ["requirements.txt", "flask\n"],
    ["setup.py", "x"],
]


def write_repo(base: str, spec: dict) -> str:
    d = os.path.join(base, spec["dir"])
    os.makedirs(d)
    env = dict(os.environ, **GIT_ENV)

    def git(*args: str) -> None:
        subprocess.run(["git", "-c", "core.autocrlf=false", "-c", "core.safecrlf=false", "-c", "commit.gpgsign=false",
                        *args], cwd=d, env=env, check=True, capture_output=True)

    git("init", "-q")
    for path, content in spec["files"]:
        if isinstance(content, dict):
            content = content["repeat"] * content["times"] + content.get("tail", "")
        full = os.path.join(d, *path.split("/"))
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "wb") as fh:
            fh.write(content.encode("utf-8"))
    git("add", "-A")
    for link in spec.get("gitlinks", []):
        git("update-index", "--add", "--cacheinfo", f"160000,{GITLINK},{link}")
    git("commit", "-q", "--no-verify", "-m", "fixture")
    return os.path.join(d, ".git")


def main() -> int:
    os.makedirs(OUT, exist_ok=True)
    inputs = {"repos": REPOS, "configs": CONFIGS, "runs": RUNS, "deps": DEPS}
    expected: dict = {
        "lines_config": {name: tree.lines_config(cfg) for name, cfg in CONFIGS.items()},
        "deps_from": [tree.deps_from(name, text) for name, text in DEPS],
        "runs": {},
    }
    with tempfile.TemporaryDirectory() as tmp:
        dirs = {spec["dir"]: write_repo(tmp, spec) for spec in REPOS}
        for d, repo, cfg_name in RUNS:
            cfg = tree.lines_config(CONFIGS[cfg_name]) if CONFIGS[cfg_name] is not None else None
            lines = tree.lines_by_language(dirs[d], repo, cfg)
            expected["runs"][f"{d}|{repo}|{cfg_name}"] = {
                "tree_facts": tree.tree_facts(dirs[d], repo, cfg),
                "scan_head": tree.scan_head(dirs[d], repo, cfg),
                "lines_by_language": lines,
                "main_language": tree.main_language(lines),
            }
        missing = os.path.join(tmp, "no-such-repo")
        expected["missing"] = {"tree_facts": tree.tree_facts(missing, "x"), "scan_head": tree.scan_head(missing, "x")}
    for name, obj in (("inputs.json", inputs), ("expected.json", expected)):
        with open(os.path.join(OUT, name), "w", encoding="utf-8", newline="\n") as fh:
            fh.write(json.dumps(obj, indent=2) + "\n")
    print(f"wrote {OUT}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
