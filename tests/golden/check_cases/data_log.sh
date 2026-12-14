# data and log plug-in cases (checks/data.py, checks/log.py, data/model.py, data/logsim.py check_log).
# Sourced by check_parity.sh. ST / LG run Python statements on `d`, the parsed assets/stats.json / log.json.
ST() { python3 -c "import json, datetime; p='assets/stats.json'; d=json.load(open(p, encoding='utf-8')); $1
json.dump(d, open(p, 'w', encoding='utf-8'), ensure_ascii=False)"; }
LG() { python3 -c "import json; p='assets/log.json'; d=json.load(open(p, encoding='utf-8')); $1
json.dump(d, open(p, 'w', encoding='utf-8'), ensure_ascii=False)"; }
D='--tier fast --only data --dev'
L='--tier fast --only log --dev'

for b in $BASES; do
  ccase "data: $b" "$b" ':' $D
  ccase "log: $b" "$b" ':' $L
done

# ---- data: model.validate invariants and the schema
ccase "data: schema 1" head "ST 'd[\"schema\"]=1'" $D
ccase "data: schema 2.0 and float hours" head "ST 'd[\"schema\"]=2.0; r=d[\"repos\"][0]; r[\"hours\"][0]+=0.5'" $D
ccase "data: seeded keys" head "ST 'd[\"repos\"][0][\"seeded\"]=True; d[\"tide\"][\"seeded\"]=1'" $D
ccase "data: provenance mode" head "ST 'd[\"provenance\"][\"mode\"]=\"bogus\"'" $D
ccase "data: provenance cache-failed" head "ST 'd[\"provenance\"][\"mode\"]=\"cache-failed\"'" $D
ccase "data: provenance missing" head "ST 'del d[\"provenance\"]'" $D
ccase "data: taken garbage" head "ST 'd[\"taken\"]=\"garbage\"'" $D
ccase "data: taken number" head "ST 'd[\"taken\"]=20261213'" $D
ccase "data: taken future" head "ST 'd[\"taken\"]=str(datetime.date.today()+datetime.timedelta(days=5))'" $D
ccase "data: taken today" head "ST 'd[\"taken\"]=str(datetime.date.today())'" $D
ccase "data: taken compact and week" head "ST 'd[\"taken\"]=datetime.date.today().strftime(\"%G-W%V-%u\")'" $D
ccase "data: taken compact" head "ST 'd[\"taken\"]=datetime.date.today().strftime(\"%Y%m%d\")'" $D
ccase "data: repos not a list" head "ST 'd[\"repos\"]={}'" $D
ccase "data: repo lengths and sums" head "ST 'r=d[\"repos\"][0]; r[\"hours\"]=r[\"hours\"][:20]; r[\"weekdays\"][0]+=3; r[\"days\"]=r[\"days\"][:2]'" $D
ccase "data: repo others merges coauthored" head "ST 'r=d[\"repos\"][1]; r[\"all_hands\"]+=1; r[\"merges\"]=r[\"commits\"]+1; r[\"coauthored\"]={\"count\": 1, \"share\": 0.5, \"agent\": 2}'" $D
ccase "data: repo months weeks" head "ST 'r=d[\"repos\"][0]; r[\"months\"]={\"2026-01\": 100000}; r[\"weeks\"]=r[\"weeks\"][:51]+[10**6]'" $D
ccase "data: repo weeks short" head "ST 'r=d[\"repos\"][2]; r[\"weeks\"]=[]'" $D
ccase "data: repo name dup and null" head "ST 'd[\"repos\"][1][\"name\"]=d[\"repos\"][0][\"name\"]; d[\"repos\"][2][\"name\"]=None'" $D
ccase "data: repo no name" head "ST 'del d[\"repos\"][2][\"name\"]'" $D
ccase "data: totals" head "ST 'd[\"commits\"]+=1; d[\"all_hands\"]-=1; d[\"merges\"]=-1; d[\"hours\"][3]+=1; d[\"weekdays\"]=[0]'" $D
ccase "data: agent and coauthored totals" head "ST 'd[\"agent_authored\"][\"total\"]=d[\"agent_authored\"].get(\"total\",0)+7; d[\"coauthored_total\"][\"count\"]+=2'" $D
ccase "data: weeks" head "ST 'd[\"weeks\"][0][\"n\"]+=5; d[\"weeks\"][1][\"sweep\"]=10**6; d[\"weeks\"]=d[\"weeks\"][:51]'" $D
ccase "data: tide hw n" head "ST 'd[\"tide\"][\"hw\"][\"n\"]=-3'" $D
ccase "data: repo_count low" head "ST 'd[\"repo_count\"]=1'" $D
ccase "data: repo_count high" head "ST 'd[\"repo_count\"]=500'" $D
ccase "data: hours_basis" head "ST 'd[\"hours_basis\"]=\"utc\"'" $D
ccase "data: claims measured without sha" head "ST 'd[\"claims\"][\"workers\"]={\"value\": 1, \"measured\": True, \"source\": \"x\", \"sha\": None}'" $D
ccase "data: claims not a dict" head "ST 'd[\"claims\"]=[1]'" $D
ccase "data: schema types" head "ST 'd[\"login\"]=5; d[\"run_id\"]=\"\"; d[\"updated_at\"]=\"2026-12-13\"; d[\"extra\"]=[]; del d[\"sources\"]; d[\"followers\"]=-1; d[\"languages\"][0][\"share\"]=1.5'" $D
ccase "data: schema anyOf" head "ST 'd[\"account_since\"]=\"2020\"; d[\"variation\"][\"basis_days\"]=[1]; d[\"variation\"][\"hour\"]=30'" $D
ccase "data: pattern with newline" head "ST 'd[\"taken\"]=d[\"taken\"]+\"\\n\"; d[\"updated_at\"]=d[\"updated_at\"]+\"\\n\"'" $D
ccase "data: hours strings crash" head "ST 'd[\"repos\"][0][\"hours\"][0]=\"x\"'" $D
ccase "data: stats is a list" head "echo '[1, 2]' > assets/stats.json" $D
ccase "data: stats is null" head "echo 'null' > assets/stats.json" $D
# ---- data: the findings after validate
ccase "data: calendar none" head "ST 'd[\"calendar_check\"][\"disagreement\"]=None'" $D
ccase "data: calendar small, no calendar" head "ST 'd[\"calendar_check\"][\"disagreement\"]=0.05; d[\"calendar\"]=None'" $D
ccase "data: calendar no span, int" head "ST 'cc=d[\"calendar_check\"]; cc.pop(\"from\", None); cc[\"disagreement\"]=1'" $D
ccase "data: calendar half" head "ST 'd[\"calendar_check\"][\"disagreement\"]=0.125'" $D
ccase "data: calendar absent" head "ST 'd.pop(\"calendar_check\", None)'" $D
ccase "data: calendar missing clone" head "ST 'del d[\"calendar_check\"][\"clone\"]'" $D
ccase "data: stale and unsurveyed" head "ST 'd[\"repos\"][0][\"stale\"]=True; d[\"repos\"][1][\"stale\"]=True; d[\"repos\"][1][\"stale_since\"]=\"2026-01-01\"; d[\"unsurveyed\"]=[{\"name\": \"x\", \"reason\": \"private\"}, {\"name\": \"y\", \"reason\": \"empty\"}]'" $D
ccase "data: unsurveyed bad" head "ST 'd[\"unsurveyed\"]=[{\"name\": \"x\"}]'" $D
ccase "data: edition missing" head "ST 'd[\"edition\"]=None'" $D
ccase "data: edition stale" head "ST 'd[\"edition\"][\"stale\"]=True'" $D
ccase "data: notices empty" head "ST 'd[\"notices\"]=[]'" $D
ccase "data: tide no cause" head "ST 'd[\"tide\"][\"hw\"][\"cause\"]=None'" $D
ccase "data: tide empty" head "ST 'd[\"tide\"]={}'" $D
ccase "data: variation" head "ST 'v=d[\"variation\"]; v[\"annual_change\"]=1; v[\"basis_days\"]=[100, 40]'" $D
ccase "data: variation min basis" head "ST 'v=d[\"variation\"]; v[\"annual_change\"]=-2; v[\"basis_days\"]=[100, 70]; v[\"min_basis_days\"]=80'" $D
ccase "data: clones not live" head "ST 'd[\"provenance\"][\"instruments\"][\"clones\"]=\"cache\"'" $D
ccase "data: older base edits" 4dae0ad "ST 'd[\"notices\"]=[]; d[\"edition\"]=None'" $D
# ---- data: unreadable stats.json
ccase "data: stats missing" head 'rm assets/stats.json' $D
ccase "data: stats empty" head ': > assets/stats.json' $D
ccase "data: stats truncated" head 'head -c 300 assets/stats.json > s && mv s assets/stats.json' $D
ccase "data: stats trailing comma" head 'printf "{\"a\": [1, 2,]}" > assets/stats.json' $D
ccase "data: stats extra data" head 'printf "{}\r\n{}" > assets/stats.json' $D
ccase "data: stats bad escape" head 'printf "{\"a\": \"x\\\\qy\"}" > assets/stats.json' $D
ccase "data: stats single quotes" head "printf \"{'a': 1}\" > assets/stats.json" $D
ccase "data: stats missing colon" head 'printf "{\n  \"a\" 1}" > assets/stats.json' $D
ccase "data: stats BOM" head 'printf "\xef\xbb\xbf{}" > assets/stats.json' $D
ccase "data: stats bad utf-8" head 'printf "{\"a\": \"\xff\"}" > assets/stats.json' $D
ccase "data: stats is a directory" head 'rm assets/stats.json && mkdir assets/stats.json' $D

# ---- log: logsim.check_log, the schema, stats consistency
ccase "log: schema 3, version" head "LG 'd[\"schema\"]=3; d[\"version\"]=\"0.0.1\"'" $L
ccase "log: source bogus" head "LG 'd[\"source\"]=\"bogus\"'" $L
ccase "log: computed measured" head "LG 'd[\"measured\"]=True'" $L
ccase "log: session unmeasured" head "LG 'd[\"source\"]=\"session\"'" $L
ccase "log: cores zero" head "LG 'd[\"machine\"][\"cores\"]=0'" $L
ccase "log: cores float" head "LG 'd[\"machine\"][\"cores\"]=8.0'" $L
ccase "log: cores true" head "LG 'd[\"machine\"][\"cores\"]=True'" $L
ccase "log: cores null" head "LG 'd[\"machine\"][\"cores\"]=None'" $L
ccase "log: hosts zero" head "LG 'd[\"hosts\"]=0'" $L
ccase "log: hosts negative" head "LG 'd[\"hosts\"]=-2'" $L
ccase "log: hosts bad" head "LG 'd[\"hosts\"]=\"abc\"'" $L
ccase "log: too many entries" head "LG 'd[\"entries\"]=d[\"entries\"]+d[\"entries\"][:2]'" $L
ccase "log: entry rules" head "LG 'e=d[\"entries\"]; e[0][\"kind\"]=\"shout\"; e[1][\"text\"]=\"see EXAMPLE.com\"; e[2][\"log\"]=5; e[3].pop(\"kind\")'" $L
ccase "log: target example.com" head "LG 'd[\"target\"]=\"http://Example.Com/\"'" $L
ccase "log: rate too high" head "LG 'd[\"profile\"][\"rate_rps\"]=5'" $L
ccase "log: in_flight" head "LG 'd[\"profile\"][\"permits\"]=1.5; d[\"profile\"][\"p95_fetch_ms\"]=1000'" $L
ccase "log: p95 and ratios" head "LG 'd[\"profile\"].update(p95_fetch_ms=250, timeout_ratio=0.02, failed_ratio=0.001, wal_fsync_p95_ms=3)'" $L
ccase "log: rate zero" head "LG 'd[\"profile\"][\"rate_rps\"]=0'" $L
ccase "log: urls negative" head "LG 'd[\"profile\"][\"urls_total\"]=-5'" $L
ccase "log: urls zero" head "LG 'd[\"profile\"][\"urls_total\"]=0'" $L
ccase "log: bad relative time" head "LG 'd[\"entries\"][8][\"time\"]=\"+xm\"'" $L
ccase "log: bad start" head "LG 'd[\"start\"]=\"ab12\"'" $L
ccase "log: no start" head "LG 'd.pop(\"start\")'" $L
ccase "log: text not a string" head "LG 'd[\"entries\"][1][\"text\"]=5'" $L
ccase "log: ratio string" head "LG 'd[\"profile\"][\"timeout_ratio\"]=\"abc\"'" $L
ccase "log: measured session" head "LG 'd.update(measured=True, source=\"session\"); e=d[\"entries\"]; e[4][\"log\"]=100; e[4][\"speed\"]=1.5; e[5][\"log\"]=50; e[6][\"log\"]=100000; e[6][\"speed\"]=9'" $L
ccase "log: measured session floats" head "LG 'd.update(measured=True, source=\"cc-index\"); e=d[\"entries\"]; e[4][\"log\"]=2.5; e[5][\"log\"]=4000.5; e[5][\"speed\"]=2'" $L
ccase "log: profile missing keys" head "LG 'd[\"profile\"]={\"rate_rps\": 1.0}'" $L
ccase "log: shards mismatch" head "LG 'd[\"profile\"][\"shards\"]=4'" $L
ccase "log: stats edition gone" head "ST 'd[\"edition\"]=None; d[\"claims\"][\"shards\"][\"measured\"]=False'" $L
ccase "log: stats shards match" head "ST 'd[\"claims\"][\"shards\"][\"value\"]=8'" $L
ccase "log: stats missing" head 'rm assets/stats.json' $L
ccase "log: stats is a list" head "echo '[1]' > assets/stats.json" $L
ccase "log: stats broken" head 'echo "{" > assets/stats.json' $L
ccase "log: log missing" head 'rm assets/log.json' $L
ccase "log: log broken" head 'printf "{\"schema\": 2,\n \"x\": tru}" > assets/log.json' $L
ccase "log: log is a list" head "echo '[]' > assets/log.json" $L
ccase "log: log path from chart.toml" head 'sed -i "s#^path = \"assets/log.json\"#path = \"assets/other.json\"#" chart.toml' $L
ccase "log: log path moved" head 'mv assets/log.json assets/other.json && sed -i "s#^path = \"assets/log.json\"#path = \"assets/other.json\"#" chart.toml' $L
