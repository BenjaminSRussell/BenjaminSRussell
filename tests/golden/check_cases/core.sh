# Core runner cases (check.py itself): tiers, --only, flags, missing artefacts. Sourced by check_parity.sh.
for b in $BASES; do
  ccase "core: $b fast --dev" "$b" ':' --tier fast --dev
  ccase "core: $b fast" "$b" ':' --tier fast
done
ccase "core: default tiers" head ':'
ccase "core: --ci" head ':' --ci
ccase "core: -q" head ':' -q --tier fast
ccase "core: bad tier" head ':' --tier fast,bogus
ccase "core: --only hero" head ':' --only hero --tier fast --dev
ccase "core: --only xml,size" head ':' --only xml,size --tier fast --dev
ccase "core: --only nosuch sheet" head ':' --only nosuch --tier fast --dev
ccase "core: no SVGs" head 'rm -rf assets/v9' --tier fast --dev
ccase "core: no report" head 'rm assets/build-report.json' --tier fast --dev
ccase "core: broken report" head 'echo "{" > assets/build-report.json' --tier fast --dev
ccase "core: no stats" head 'rm assets/stats.json' --tier fast --dev
ccase "core: no log" head 'rm assets/log.json' --tier fast --dev
ccase "core: no README" head 'rm README.md' --tier fast --dev
ccase "core: no chart.toml" head 'rm chart.toml' --tier fast --dev
ccase "core: --out-dir" head 'mv assets/v9 assets/elsewhere' --tier fast --dev --out-dir assets/elsewhere
ccase "core: --report" head 'mv assets/build-report.json r.json' --tier fast --dev --report r.json
