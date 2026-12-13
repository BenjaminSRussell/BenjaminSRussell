#!/bin/bash
# Run the Python gate (scripts/check.py) and `bsr check` on the same artefacts and compare stdout, stderr,
# the exit status and the Markdown summary. The per-plug-in timings ("  12 ms") are the only normalisation,
# besides Windows' CRLF and console code page on the Python side.
#
# usage: bash tests/golden/check_parity.sh <bsr binary> [scratch dir] [case-name filter (grep -E)]
#
# Bases: the repository at HEAD, and the stats/log/README of every commit that changed assets/stats.json; each
# base has its hero built (by bsr charts, byte-identical to build_assets.py). Cases come from
# tests/golden/check_cases/*.sh: each calls `ccase <label> <base> '<mutation shell, run in the root>' [check args]`.
set -u
BSR=${1:?usage: check_parity.sh <bsr binary> [scratch dir] [filter]}
BSR=$(cd "$(dirname "$BSR")" && pwd)/$(basename "$BSR")
REPO=$(git rev-parse --show-toplevel)
SCR=${2:-${TMPDIR:-/tmp}/bsr-check-parity}
FILTER=${3:-}
PY=${PYTHON:-python3}
rm -rf "$SCR"; mkdir -p "$SCR/bases"
fail=0; n=0; same=0

make_base() { # make_base <name> <commit or "">
  local b="$SCR/bases/$1"; mkdir -p "$b"
  git -C "$REPO" archive HEAD | tar -x -C "$b"
  if [ -n "$2" ]; then
    for f in assets/stats.json assets/log.json README.md; do
      git -C "$REPO" show "$2:$f" > "$b/$f" 2>/dev/null || true
    done
  fi
  (cd "$b" && "$BSR" --root . charts --heartbeat -q) || echo "base $1: chart build exit $?"
}

norm() { tr -d '\r' < "$1" | sed -E 's/^(-- .* finding\(s\)) +[0-9]+ ms$/\1 N ms/'; }

ccase() { # ccase <label> <base> <mutation> [check args...]
  local label=$1 base=$2 mut=$3; shift 3
  if [ -n "$FILTER" ] && ! echo "$label" | grep -qE "$FILTER"; then return; fi
  n=$((n + 1)); local d="$SCR/c$n"; mkdir -p "$d"
  cp -r "$SCR/bases/$base" "$d/run"
  (cd "$d/run" && eval "$mut") || { echo "SETUP-FAIL $label"; fail=1; return; }
  cp -r "$d/run" "$d/rs"
  (cd "$d/run" && env -u GITHUB_STEP_SUMMARY PYTHONDONTWRITEBYTECODE=1 PYTHONIOENCODING=utf-8 \
     "$PY" scripts/check.py --summary "$d/py.sum" "$@" > "$d/py.out" 2> "$d/py.err"); local pe=$?
  mv "$d/run" "$d/py"; mv "$d/rs" "$d/run"
  (cd "$d/run" && env -u GITHUB_STEP_SUMMARY "$BSR" --root . check --summary "$d/rs.sum" "$@" \
     > "$d/rs.out" 2> "$d/rs.err"); local re=$?
  mv "$d/run" "$d/rs"
  local ok=1
  [ $pe = $re ] || ok=0
  for s in out err sum; do
    [ -f "$d/py.$s" ] || : > "$d/py.$s"; [ -f "$d/rs.$s" ] || : > "$d/rs.$s"
    diff <(norm "$d/py.$s") <(norm "$d/rs.$s") > "$d/diff.$s" || ok=0
  done
  if [ $ok = 1 ]; then
    same=$((same + 1)); echo "SAME  $label: exit $pe, $(grep -c . "$d/py.out") lines"
  else
    fail=1; echo "DIFF  $label: exit py=$pe rs=$re ($d)"
    cat "$d/diff.out" "$d/diff.err" "$d/diff.sum" | head -20
  fi
}

make_base head ""
for c in $(git -C "$REPO" log --format=%h -- assets/stats.json | tail -n +2); do make_base "$c" "$c"; done
BASES=$(ls "$SCR/bases")
export -f norm

for f in "$REPO"/tests/golden/check_cases/*.sh; do
  # shellcheck source=/dev/null
  . "$f"
done
echo "$same of $n cases SAME"
exit $fail
