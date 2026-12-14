#!/bin/bash
# Run scripts/publish_chart.py and `bsr publish` on the same scratch repository and compare stdout, stderr, the exit
# status and, for real pushes, the commit the local bare remote ends up with. Commit dates are pinned
# (GIT_AUTHOR_DATE / GIT_COMMITTER_DATE) so both sides must produce the same tree and commit ids.
#
# usage: bash tests/golden/publish_parity.sh <bsr binary> [scratch dir]
set -u
BSR=${1:?usage: publish_parity.sh <bsr binary> [scratch dir]}
BSR=$(cd "$(dirname "$BSR")" && pwd)/$(basename "$BSR")
REPO=$(git rev-parse --show-toplevel)
SCR=${2:-${TMPDIR:-/tmp}/bsr-publish-parity}
PY=${PYTHON:-python3}
rm -rf "$SCR"; mkdir -p "$SCR/base"
fail=0; n=0; same=0
export GIT_AUTHOR_DATE="2026-12-13T12:00:00Z" GIT_COMMITTER_DATE="2026-12-13T12:00:00Z"

git -C "$REPO" archive HEAD | tar -x -C "$SCR/base"
(cd "$SCR/base" && "$BSR" --root . charts --heartbeat -q && git init -q -b main . && git add -A \
  && git -c user.name=t -c user.email=t@t commit -q -m base) || { echo "base setup failed"; exit 1; }

pcase() { # pcase <label> <mutation> [publish args...]
  local label=$1 mut=$2; shift 2
  n=$((n + 1)); local d="$SCR/c$n"; mkdir -p "$d"
  cp -r "$SCR/base" "$d/run"
  git init -q --bare "$d/remote.git"
  (cd "$d/run" && git remote add origin "$d/remote.git" && eval "$mut") || { echo "SETUP-FAIL $label"; fail=1; return; }
  cp -r "$d/run" "$d/rs"; cp -r "$d/remote.git" "$d/remote-rs.git"
  (cd "$d/run" && PYTHONDONTWRITEBYTECODE=1 PYTHONIOENCODING=utf-8 "$PY" scripts/publish_chart.py "$@" \
     > "$d/py.out" 2> "$d/py.err"); local pe=$?
  local py_ref; py_ref=$(git -C "$d/remote.git" rev-parse -q --verify refs/heads/chart 2>/dev/null || echo none)
  local py_local; py_local=$(git -C "$d/run" rev-parse -q --verify refs/heads/chart 2>/dev/null || echo none)
  mv "$d/run" "$d/py"; mv "$d/rs" "$d/run"; mv "$d/remote.git" "$d/remote-py.git"; mv "$d/remote-rs.git" "$d/remote.git"
  (cd "$d/run" && "$BSR" --root . publish "$@" > "$d/rs.out" 2> "$d/rs.err"); local re=$?
  local rs_ref; rs_ref=$(git -C "$d/remote.git" rev-parse -q --verify refs/heads/chart 2>/dev/null || echo none)
  local rs_local; rs_local=$(git -C "$d/run" rev-parse -q --verify refs/heads/chart 2>/dev/null || echo none)
  local ok=1
  [ $pe = $re ] && [ "$py_ref" = "$rs_ref" ] && [ "$py_local" = "$rs_local" ] || ok=0
  if [[ "$label" == *"(crash)" ]]; then   # Python's traceback: compare its last line only
    tail -n 1 "$d/py.err" > "$d/py.err1"; mv "$d/py.err1" "$d/py.err"
    tail -n 1 "$d/rs.err" > "$d/rs.err1"; mv "$d/rs.err1" "$d/rs.err"
  fi
  for s in out err; do
    diff <(tr -d '\r' < "$d/py.$s" | grep -v '^To \|^ + \|^ \* \[new branch\]') \
         <(tr -d '\r' < "$d/rs.$s" | grep -v '^To \|^ + \|^ \* \[new branch\]') > "$d/diff.$s" || ok=0
  done
  if [ $ok = 1 ]; then
    same=$((same + 1)); echo "SAME  $label: exit $pe, remote chart=${py_ref:0:12}"
  else
    fail=1; echo "DIFF  $label: exit py=$pe rs=$re, remote py=${py_ref:0:12} rs=${rs_ref:0:12} ($d)"
    cat "$d/diff.out" "$d/diff.err" | head -20
  fi
}

pcase "dry run" ':' --dry-run
pcase "push" ':'
pcase "push twice (force over an older chart)" 'git -c user.name=t -c user.email=t@t commit -q --allow-empty -m x; git branch chart HEAD; git push -q origin chart'
pcase "social PNGs" 'mkdir social && printf png1 > social/b.png && printf png2 > social/A.PNG && printf txt > social/c.txt' --dry-run
pcase "message" ':' --dry-run -m "custom message"
pcase "other branch" ':' --branch preview
pcase "push to a missing remote" ':' --remote nowhere
pcase "no report" 'rm assets/build-report.json' --dry-run
pcase "broken report" 'echo "{" > assets/build-report.json' --dry-run
pcase "report is a list (crash)" 'echo "[]" > assets/build-report.json' --dry-run
pcase "problems" 'python3 -c "import json;p=\"assets/build-report.json\";r=json.load(open(p,encoding=\"utf-8\"));r[\"problems\"]=[\"a\",\"b\"];open(p,\"w\",encoding=\"utf-8\").write(json.dumps(r))"' --dry-run
pcase "sheet without svg" 'python3 -c "import json;p=\"assets/build-report.json\";r=json.load(open(p,encoding=\"utf-8\"));r[\"sheets\"][\"hero-day\"][\"svg\"]=\"\";open(p,\"w\",encoding=\"utf-8\").write(json.dumps(r))"' --dry-run
pcase "svg missing on disk" 'rm assets/v9/hero-night.svg' --dry-run
pcase "no sheets" 'python3 -c "import json;p=\"assets/build-report.json\";r=json.load(open(p,encoding=\"utf-8\"));r[\"sheets\"]={};open(p,\"w\",encoding=\"utf-8\").write(json.dumps(r))"' --dry-run
pcase "absolute svg path" 'python3 -c "import json,os;p=\"assets/build-report.json\";r=json.load(open(p,encoding=\"utf-8\"));r[\"sheets\"][\"hero-day\"][\"svg\"]=os.path.abspath(\"assets/v9/hero-day.svg\");open(p,\"w\",encoding=\"utf-8\").write(json.dumps(r))"' --dry-run
pcase "no built date" 'python3 -c "import json;p=\"assets/build-report.json\";r=json.load(open(p,encoding=\"utf-8\"));del r[\"built\"];open(p,\"w\",encoding=\"utf-8\").write(json.dumps(r))"' --dry-run
pcase "report elsewhere" 'cp assets/build-report.json r.json' --dry-run --report r.json
pcase "social elsewhere" 'mkdir pics && printf x > pics/z.png' --dry-run --social pics
echo "$same of $n cases SAME"
exit $fail
