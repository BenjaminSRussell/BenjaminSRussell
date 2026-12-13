# render (frames) and perf tiers. Playwright is replaced by stub scripts, so each judgement path of
# frames.py / perf.py runs on known rows; the real tools are covered by "default tiers" / "--ci" in core.sh.
# fake_render <row js: (t) => ({...})> <silhouette stdout js string> [frames exit code]
fake_render() {
  cat > scripts/render.mjs <<JS
import fs from 'node:fs';
const a = process.argv.slice(2);
if (a[0] === 'frames') {
  const ts = a[3].split(',').map(Number);
  const row = $1;
  const rows = ts.map(t => Object.assign({t}, row(t)));
  if (${3:-0}) { process.stderr.write('frames argv: ' + a.slice(3, 4).join(' ') + ' ' + a.length + '\n'); process.exit(${3:-0}); }
  fs.writeFileSync(a[a.indexOf('--json') + 1], JSON.stringify(process.env.FAKE_DICT ? {frames: rows} : rows));
} else if (a[0] === 'silhouette') {
  process.stderr.write('silhouette of ' + (a.length - 3) + ' stills\n');
  process.stdout.write($2);
}
JS
}
fake_perf() { # fake_perf <rows js: (files, extra) => [...]>
  cat > scripts/perf_check.js <<JS
const a = process.argv.slice(2);
const files = a.filter(x => !x.startsWith('--'));
const extra = a.filter(x => x.startsWith('--'));
process.stdout.write('perf run\n' + JSON.stringify(($1)(files, extra)) + '\n');
JS
}
export -f fake_render fake_perf
SIL_OK="'noise\n' + JSON.stringify({pairs: [{a: 'hero-still-day', b: 'x', l1: 0.4, pass: true}], minL1: 0.4})"
SIL_BAD="JSON.stringify({pairs: [{a: 'hero-still-day', b: 'other-still-day', l1: 0.125, pass: false}, {a: 'p', b: 'q', l1: 1, pass: 0}], minL1: 0.125})"
two_stills='cp assets/v9/hero-still-day.svg assets/v9/other-still-day.svg; cp assets/v9/hero-day.svg assets/v9/other-day.svg'

ccase "frames: clean" head "fake_render '(t) => ({coverage: 1, changedFrac: 0})' \"$SIL_OK\"; $two_stills" --tier render --dev
ccase "frames: low coverage + ramp" head "fake_render '(t) => ({coverage: t < 4 ? 0.65 : 0.9, changedFrac: 0.001})' \"$SIL_BAD\"; $two_stills" --tier render --dev
ccase "frames: changed outside windows" head "fake_render '(t) => ({coverage: 0.99, changedFrac: 0.05})' \"$SIL_OK\"" --tier render --dev
ccase "frames: ledger + footer" head "fake_render '(t) => ({coverage: 0.97, blankLedger: t > 30, emptiedCellFrac: 0.237, inkFrac: 0.001})' \"$SIL_OK\"; for e in day still-day; do cp assets/v9/hero-\$e.svg assets/v9/footer-\$e.svg; done" --tier render --dev
ccase "frames: dict rows, null coverage" head "fake_render '(t) => (t > 50 ? {coverage: null} : {coverage: 0.96})' \"$SIL_OK\"; export FAKE_DICT=1" --tier render --dev
ccase "frames: render fails (argv)" head "fake_render '(t) => ({})' \"$SIL_OK\" 1" --tier render --dev
ccase "frames: opening_end_s" head "fake_render '(t) => ({coverage: 0.5})' \"$SIL_OK\" 1; python3 -c \"import json;p='assets/build-report.json';r=json.load(open(p,encoding='utf-8'));r['sheets']['hero-day'].setdefault('motion',{})['opening_end_s']=23.9;open(p,'w',encoding='utf-8').write(json.dumps(r))\"" --tier render --dev
ccase "frames: frozen day" head "fake_render '(t) => ({coverage: 1})' \"$SIL_OK\" 1; cp assets/v9/hero-still-day.svg assets/v9/hero-day.svg" --tier render --dev
ccase "frames: no still" head "fake_render '(t) => ({coverage: 1})' \"$SIL_OK\"; rm assets/v9/hero-still-day.svg" --tier render --dev
ccase "frames: animated still" head "fake_render '(t) => ({coverage: 1})' \"$SIL_OK\"; cp assets/v9/hero-day.svg assets/v9/hero-still-day.svg" --tier render --dev
ccase "frames: silhouette garbage" head "fake_render '(t) => ({coverage: 1})' \"'no json here'\"; $two_stills" --tier render --dev
ccase "frames: tool missing" head 'rm scripts/render.mjs' --tier render --dev
ccase "frames: skipped after fast fail" head "fake_render '(t) => ({coverage: 1})' \"$SIL_OK\"; sed -i 's/role_line = .*/role_line = \"2001-01\"/' chart.toml; sed -i 's/^text = \"\"/text = \"⟨x⟩\"/' chart.toml" --tier fast,render

ccase "perf: clean" head "fake_perf '(f, x) => f.map(p => ({file: p, pass: true, repaintsPerS: 0, msPerFrame: 1.5, cpuPct: 2}))'" --tier perf --dev
ccase "perf: clean no dev" head "fake_perf '(f, x) => f.map(p => ({file: p, pass: true, repaintsPerS: 0, msPerFrame: 1.5, cpuPct: 2}))'" --tier perf
ccase "perf: budget + moving" head "fake_perf '(f, x) => f.map(p => ({file: p, verdict: {pass: false, reasons: [\"repaints 3/s > 1/s\", 2]}, repaintsPerS: 3.25, msPerFrame: 40, cpuPct: 99.5}))'" --tier perf --dev
ccase "perf: row pass null" head "fake_perf '(f, x) => f.map(p => ({file: p, pass: null, reasons: [\"why\"]}))'" --tier perf --release
ccase "perf: garbage" head "fake_perf '(f, x) => \"x\"'; sed -i 's/JSON.stringify/String/' scripts/perf_check.js" --tier perf --dev
ccase "perf: tool missing" head 'rm scripts/perf_check.js' --tier perf --dev
