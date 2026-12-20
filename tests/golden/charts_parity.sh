#!/bin/bash
# Run the Python chart build (scripts/build_assets.py) and `bsr charts` on the same inputs and compare
# every file each run leaves in the root, stdout, stderr and the exit status.
#
# usage: bash tests/golden/charts_parity.sh <path to bsr binary> [scratch dir]
#
# Input sets: the committed fixture, and the assets/stats.json + assets/log.json of every commit that changed
# assets/stats.json; each built with the default options and with --no-sounding. The fixture is also built with
# MOTION=off, with SOURCE_DATE_EPOCH, and with an edition subset. Each case runs in a scratch copy of the
# repository (chart.toml, scripts/, assets/) so the committed files are never touched.
# Python on Windows writes text mode (CRLF) and its console encoding (cp1252); the Python side runs with
# PYTHONIOENCODING=utf-8 (as on Linux) and CRs are stripped from both sides before comparing.
set -u
BSR=${1:?usage: charts_parity.sh <bsr binary> [scratch dir]}
REPO=$(git rev-parse --show-toplevel)
SCR=${2:-${TMPDIR:-/tmp}/bsr-charts-parity}
PY=${PYTHON:-python3}
rm -rf "$SCR"; mkdir -p "$SCR"
fail=0; n=0

# snapshot <root> <dest>: every file under the root except scripts/, CRs stripped, plus a listing.
snapshot() {
  mkdir -p "$2"
  (cd "$1" && find . -type f ! -path './scripts/*' | sort) > "$2/.files"
  while read -r f; do mkdir -p "$2/$(dirname "$f")"; tr -d '\r' < "$1/$f" > "$2/$f"; done < "$2/.files"
}

# run_case <label> <stats-from: fixture|commit> [env assignments...] -- [build args...]
run_case() {
  local label=$1 src=$2; shift 2
  local envs=() args=()
  while [ $# -gt 0 ] && [ "$1" != "--" ]; do envs+=("$1"); shift; done
  [ $# -gt 0 ] && shift; args=("$@")
  n=$((n + 1)); local d="$SCR/case$n"
  local base="$d/base"; mkdir -p "$base/assets" "$base/tests/fixtures"
  cp "$REPO/chart.toml" "$base/"
  cp -r "$REPO/scripts" "$base/scripts"; rm -rf "$base/scripts/__pycache__" "$base/scripts"/*/__pycache__
  cp "$REPO/tests/fixtures/stats.json" "$base/tests/fixtures/"
  if [ "$src" = fixture ]; then
    args=(--stats tests/fixtures/stats.json "${args[@]}")
  else
    git -C "$REPO" show "$src:assets/stats.json" > "$base/assets/stats.json"
    git -C "$REPO" show "$src:assets/log.json" > "$base/assets/log.json" 2>/dev/null || rm -f "$base/assets/log.json"
  fi
  cp -r "$base" "$d/py"; cp -r "$base" "$d/rs"
  # Same absolute root for both runs, so any absolute path printed is the same: build in $d/run, then move.
  mv "$d/py" "$d/run"
  (cd "$d/run" && env -u SOURCE_DATE_EPOCH -u MOTION PYTHONDONTWRITEBYTECODE=1 PYTHONIOENCODING=utf-8 "${envs[@]}" \
     "$PY" scripts/build_assets.py "${args[@]}" > "$d/py.out" 2> "$d/py.err"); local pe=$?
  rm -rf "$d/run/scripts"/__pycache__ "$d/run/scripts"/*/__pycache__
  mv "$d/run" "$d/py"; mv "$d/rs" "$d/run"
  (cd "$d/run" && env -u SOURCE_DATE_EPOCH -u MOTION "${envs[@]}" \
     "$BSR" --root . charts "${args[@]}" > "$d/rs.out" 2> "$d/rs.err"); local re=$?
  mv "$d/run" "$d/rs"
  snapshot "$d/py" "$d/py.snap"; snapshot "$d/rs" "$d/rs.snap"
  for s in out err; do tr -d '\r' < "$d/py.$s" > "$d/py.snap/.$s"; tr -d '\r' < "$d/rs.$s" > "$d/rs.snap/.$s"; done
  local nfiles; nfiles=$(grep -c . "$d/py.snap/.files")
  if [ $pe = $re ] && diff -r "$d/py.snap" "$d/rs.snap" > "$d/diff.txt"; then
    echo "SAME  $label: exit $pe, $nfiles files, stdout+stderr"
  else
    echo "DIFF  $label: exit py=$pe rs=$re (see $d/diff.txt)"; head -20 "$d/diff.txt"; fail=1
  fi
}

run_case "fixture"                   fixture -- --heartbeat
run_case "fixture --no-sounding"     fixture -- --no-sounding --heartbeat
run_case "fixture MOTION=off"        fixture MOTION=off -- --heartbeat
run_case "fixture SOURCE_DATE_EPOCH" fixture SOURCE_DATE_EPOCH=1765000000 -- --heartbeat
run_case "fixture day,phone-night"   fixture -- --editions day,phone-night
for c in $(git -C "$REPO" log --format=%h -- assets/stats.json); do
  run_case "stats+log of $c"               "$c" -- --heartbeat
  run_case "stats+log of $c --no-sounding" "$c" -- --no-sounding --heartbeat
done
echo "$n cases"
exit $fail
