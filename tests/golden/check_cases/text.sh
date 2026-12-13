# Text and asset plug-in cases: alt, contrast, expiry, legend, position, readme, size, strings, type.
# Sourced by check_parity.sh. Each label starts with the plug-in name; each runs that plug-in alone with --dev.
export MSYS2_ARG_CONV_EXCL='*'

# sub <file> <old> <new>: literal replace of every <old> (which must occur); "\n" in either means a newline.
sub() {
  python3 -c "import sys
p, o, n = (a.replace('\\\\n', '\n') for a in sys.argv[1:4])
s = open(p, encoding='utf-8', newline='').read()
if '\r\n' in s:
    o, n = o.replace('\n', '\r\n'), n.replace('\n', '\r\n')
assert o in s, repr(o)
open(p, 'w', encoding='utf-8', newline='').write(s.replace(o, n))" "$1" "$2" "$3"
}
# rep <python statements on r>: edit assets/build-report.json.
rep() {
  python3 -c "import json
p = 'assets/build-report.json'
r = json.load(open(p, encoding='utf-8'))
$1
json.dump(r, open(p, 'w', encoding='utf-8'), ensure_ascii=False, indent=1)"
}
# app <file> <python string expression>: append the evaluated text.
app() { python3 -c "open('$1', 'a', encoding='utf-8', newline='').write($2)"; }

t() { # t <plugin> <label> <base> <mutation>
  ccase "$1: $2" "$3" "$4" --tier fast --only "$1" --dev
}

for p in alt contrast expiry legend position readme size strings type; do
  for b in $BASES; do t "$p" "$b as is" "$b" ':'; done
done

# ------------------------------------------------------------------ alt
t alt "long alt" head 'sub README.md "alt=\"Ben" "alt=\"one two three four five six seven eight nine ten eleven twelve Ben"'
t alt "The alt" head 'sub README.md "alt=\"Ben" "alt=\"the Ben"'
t alt "long last sentence" head 'sub README.md "The rest share one row.\"" "The rest share one row and then a few more words go here.\""'
t alt "poem mismatch (toml)" head 'sub chart.toml "  \"The rest share one row.\"," "  \"Something else.\","'
t alt "poem short list" head 'sub chart.toml "  \"Every week sounded.\",\n" ""'
t alt "poem as string" head 'sub chart.toml "alt_poem = [" "alt_poem = \"The rest share one row.\"\nold_poem = ["'
t alt "no poem" head 'sub chart.toml "alt_poem = [" "old_poem = ["'
m_empty_alt() {
  python3 -c "import re
s = open('README.md', encoding='utf-8').read()
open('README.md', 'w', encoding='utf-8').write(re.sub(r'alt=\"[^\"]*\"', 'alt=\"\"', s))"
}
t alt "empty alt" head m_empty_alt
t alt "extra img" head 'sub README.md "<a name=\"also\"></a>" "<img alt=\"Extra one. Two words here!\"><a name=\"also\"></a>"'
t alt "unicode alt" head 'sub README.md "alt=\"Ben Russell" "alt=\"Thé Bén Rüssell ⟨x⟩ “quoted” — dash ‘s"'
t alt "multi-line alt" head 'sub README.md "Apr 2026. The rest" "Apr 2026.\n   The rest"'
t alt "no README" head 'rm README.md'
t alt "no sentence stop" head 'sub README.md "share one row.\"" "share one row\""'

# ------------------------------------------------------------------ contrast
t contrast "dark light on night" head 'rep "r[\"sheets\"][\"hero-night\"][\"lights\"][0][\"color\"] = \"#101010\""'
t contrast "short hex and no id" head 'rep "r[\"sheets\"][\"hero-night\"][\"lights\"] = [{\"color\": \"#000\"}, {\"id\": \"x\"}, {\"id\": \"y\", \"color\": \"#FFFFFF\"}]"'
t contrast "dark light on day" head 'rep "r[\"sheets\"][\"hero-day\"][\"lights\"][0][\"color\"] = \"#101010\""'
t contrast "light on missing sheet" head 'rep "r[\"sheets\"][\"soundings-night\"] = {\"lights\": [{\"id\": \"z\", \"color\": \"#000000\"}]}"'
t contrast "no text fills" head 'sed -i "s/#BBC5D1/#123456/g; s/#98A7BF/#123456/g; s/#8894A6/#123456/g" assets/v9/hero-night.svg; rep "r[\"sheets\"][\"hero-night\"][\"lights\"][0][\"color\"] = \"#202020\""'
t contrast "lowercase fills" head 'sed -i "s/#BBC5D1/#bbc5d1/g" assets/v9/hero-night.svg; rep "r[\"sheets\"][\"hero-night\"][\"lights\"][0][\"color\"] = \"#9aa5b0\""'

# ------------------------------------------------------------------ expiry
t expiry "passed month" head 'sub chart.toml "role_line = \"2027-06\"" "role_line = \"2020-01\""'
t expiry "passed day" head 'sub chart.toml "role_line = \"2027-06\"" "role_line = \"2026-12-01\""'
t expiry "future day" head 'sub chart.toml "role_line = \"2027-06\"" "role_line = \"2099-12-31\""'
t expiry "month 00 and 13" head 'sub chart.toml "role_line = \"2027-06\"" "role_line = \"2026-00\"\nunit_chart = \"2025-13\""'
t expiry "bad formats" head 'sub chart.toml "role_line = \"2027-06\"" "role_line = \"2026-6\"\nunit_chart = \"June 2026\"\nunit_hero = \"2026-02-30\"\nfooter_line = \" 2020-02 \""'
t expiry "unknown key" head 'sub chart.toml "role_line = \"2027-06\"" "role_line = \"2027-06\"\nnosuch = \"2020-01\""'
t expiry "toml date" head 'sub chart.toml "role_line = \"2027-06\"" "role_line = 2020-01-15\nunit_chart = 2099-01-15"'
t expiry "toml datetime and int" head 'sub chart.toml "role_line = \"2027-06\"" "role_line = 2020-01-15T10:30:00\nunit_chart = 202001\nunit_hero = 1.5"'
t expiry "review names review" head 'sub chart.toml "role_line = \"2027-06\"" "review = \"2020-01\""'
t expiry "quote in copy" head 'sub chart.toml "role_line = \"2027-06\"" "footer_line = \"2020-01\""'

# ------------------------------------------------------------------ legend
legend_svg() { # legend_svg <name> <body>
  printf '<svg xmlns="http://www.w3.org/2000/svg">%s</svg>\n' "$2" > "assets/v9/$1.svg"
}
m_legend_ok() {
  legend_svg approaches-day '<defs/><g id="ap-legend"><use href="#ap-sym-buoy"/><use href="#ap-sym-light"/></g>
<path d="M0 0"/><use href="#ap-sym-buoy"/><use href="#ap-sym-wreck"/><use href="#ap-sym-sloop"/><text>measured · proposed</text>'
}
m_legend_fallback() {
  legend_svg approaches-day '<text>legend</text><use href="#ap-sym-buoy"/><use href="#ap-sym-rock"/>'
}
m_legend_none() { legend_svg approaches-day '<use href="#ap-sym-buoy"/>'; }
m_legend_report() {
  m_legend_ok
  legend_svg footer-day '<use href="#ft-sym-rock"/><use href="#ft-sym-buoy"/>'
  rep 'r["sheets"]["approaches-day"] = {"legend": ["buoy", "light", "cairn"], "symbols_used": ["buoy", "zeta"], "text": [{"s": "Upright: Measured"}, {"s": None}, {"s": "PROPOSED channel"}]}'
}
m_legend_report_same() {
  m_legend_ok
  rep 'r["sheets"]["approaches-day"] = {"symbols_used": ["sloop", "wreck", "light", "buoy"], "text": [{"s": "nothing"}]}'
  sed -i 's/measured · proposed/none/' assets/v9/approaches-day.svg
}
t legend "approaches drawn" head m_legend_ok
t legend "legend fallback" head m_legend_fallback
t legend "no legend" head m_legend_none
t legend "report legend" head m_legend_report
t legend "report symbols agree" head m_legend_report_same
t legend "hero as approaches" head 'cp assets/v9/hero-day.svg assets/v9/approaches-day.svg'
t legend "--only approaches" head 'm_legend_ok'

# ------------------------------------------------------------------ position
t position "text, empty block" head 'sub chart.toml "[position]\n# \"\" omits the slot everywhere (check.py warns); any ⟨ ⟩ placeholder fails the build.\ntext = \"\"" "[position]\ntext = \"Builds   crawlers.\""'
t position "text matches" head 'sub chart.toml "[position]\n# \"\" omits the slot everywhere (check.py warns); any ⟨ ⟩ placeholder fails the build.\ntext = \"\"" "[position]\ntext = \"Builds crawlers.\""; sub README.md "<!-- position:end -->" "· <b>Builds</b>\n crawlers. <!-- c -->\n<!-- position:end -->"'
t position "placeholder" head 'sub chart.toml "text = \"\"\n\n[contact]" "text = \"⟨one line⟩\"\n\n[contact]"'
t position "unset" head 'sub chart.toml "text = \"\"\n\n[contact]" "\n[contact]"'
t position "blank" head 'sub chart.toml "text = \"\"\n\n[contact]" "text = \"  \"\n\n[contact]"'
t position "contact placeholder" head 'sub chart.toml "linkedin = \"\"" "linkedin = \"⟨url⟩\"\nother = 3"'
t position "POSITION comment" head 'sub README.md "<a name=\"top\"></a>" "<a name=\"top\"></a>\n<!-- POSITION: write me -->"'
t position "README placeholder" head 'sub README.md "**Ben Russell builds**" "<!-- ⟨ in a comment ⟩ -->\n**Ben ⟩ Russell ⟨ builds**"'
t position "no block" head 'sub chart.toml "text = \"\"\n\n[contact]" "text = \"Line.\"\n\n[contact]"; sub README.md "<!-- position:end -->" ""'
t position "stale block" head 'sub README.md "<!-- position:end -->" "<i>Old line</i>\n<!-- position:end -->"'
t position "no README" head 'rm README.md'

# ------------------------------------------------------------------ readme
t readme "no end marker" head 'sub README.md "<!-- picture:hero:end -->" ""'
t readme "two start markers" head 'sub README.md "<a name=\"top\"></a>" "<a name=\"top\"></a>\n<!-- picture:hero:start -->"'
t readme "two pictures" head 'sub README.md "</picture>\n<!-- picture:hero:end -->" "</picture><picture></picture>\n<!-- picture:hero:end -->"'
t readme "no hero-day ref" head 'sub README.md "v9/hero-day.svg" "v9/hero-x.svg"'
t readme "extra sheet block" head 'sub README.md "<a name=\"also\"></a>" "<!-- picture:soundings:start -->\n<picture><img src=\"a/soundings-day.svg\" alt=\"Tide. Ok.\"></picture>\n<!-- picture:soundings:end -->\n<a name=\"also\"></a>"'
t readme "folded block" head 'sub README.md "<summary>" "<!-- picture:log:start --><picture></picture>\n<!-- picture:log:end -->\n<summary>"'
t readme "details imbalance" head 'sub README.md "<a name=\"also\"></a>" "</details>\n<details><details>\n<a name=\"also\"></a>"'
t readme "license gone" head 'sub README.md "**License**" "**Licence**"'
t readme "no license files" head 'rm LICENSE-ASSETS.md; sub README.md "**License**" "**Licence**"'
t readme "stale facts" head 'sub README.md "192 tests" "191 tests"'
t readme "no stats" head 'rm assets/stats.json'
t readme "no chart.toml" head 'rm chart.toml'
t readme "no README" head 'rm README.md'
t readme "CRLF README" head 'sed -i "s/$/\r/" README.md'

# ------------------------------------------------------------------ size
m_big() { pad_svg 330000; }
m_page() { pad_svg 700000; }
pad_svg() {
  python3 -c "import random
random.seed(1)
pad = ''.join(random.choice('0123456789abcdef') for _ in range($1))
s = open('assets/v9/hero-day.svg', encoding='utf-8').read()
s = s.replace('</svg>', '<!--' + pad + '-->' + '<g/>' * 3100 + '</svg>')
open('assets/v9/hero-day.svg', 'w', encoding='utf-8', newline='').write(s)"
}
m_phone() {
  python3 -c "s = open('assets/v9/hero-phone-day.svg', encoding='utf-8').read()
s = s.replace('</svg>', '<!--' + ' ' * 130000 + '-->' + '</svg>')
open('assets/v9/hero-phone-day.svg', 'w', encoding='utf-8', newline='').write(s)"
}
t size "edited svg" head 'app assets/v9/hero-night.svg "\"<!-- x -->\""'
t size "big svg" head m_big
t size "page set over budget" head m_page
t size "big phone" head m_phone
t size "float bytes" head 'rep "r[\"sheets\"][\"hero-day\"][\"bytes\"] = float(r[\"sheets\"][\"hero-day\"][\"bytes\"]); r[\"sheets\"][\"hero-night\"][\"bytes\"] = None; del r[\"sheets\"][\"hero-still-day\"][\"sha256\"]"'
t size "missing entry" head 'rep "del r[\"sheets\"][\"hero-phone-day\"]"'
t size "orphan" head 'rm assets/v9/hero-night.svg; rep "r[\"sheets\"][\"soundings-day\"] = {}"'
t size "no svgs" head 'rm -rf assets/v9'
t size "stats edited" head 'app assets/stats.json "\" \""'
t size "no stats_sha" head 'rep "del r[\"stats_sha\"]"; app assets/stats.json "\" \""'
t size "no report" head 'rm assets/build-report.json'
t size "empty report" head 'echo "{}" > assets/build-report.json'
ccase "size: --only hero" head ':' --tier fast --only size,hero --dev

# ------------------------------------------------------------------ strings
t strings "README phrases" head 'sub README.md "**Ben Russell builds**" "TODO: fix. appending _FIXME xlorem ſTODO Lorem v7 v7.1 av7 (v7) Oct 2024 <!-- n:x -->Oct 2024<!-- /n --> <!-- POSITION -->\n**Ben Russell builds**"'
t strings "marker exempt" head 'sub README.md "<!-- picture:hero:start -->" "<!-- picture:hero:start TODO -->"'
t strings "svg phrase" head 'sub assets/v9/hero-day.svg "</svg>" "<!-- Here be dragons -->\n<!-- WORKS AT NIGHT --></svg>"'
t strings "kelvin" head 'sub assets/v9/hero-night.svg "</svg>" "<!-- worKs at night --></svg>"'
t strings "report manifest" head 'rep "e = r[\"sheets\"][\"hero-day\"]; e[\"text\"][0][\"s\"] = \"PENDING\"; e[\"text\"].append(\"junk\"); e[\"text\"].append({\"t\": 1}); e[\"alt\"] = \"Fair winds, sailor\"; r[\"sheets\"][\"hero-night\"][\"alt\"] = None"'
t strings "unmeasured" head 'rep "e = r[\"sheets\"][\"hero-day\"]; e[\"text\"][0][\"truth\"] = \"illustrative\"; e[\"text\"][1][\"truth\"] = 5; e[\"text\"][2][\"truth\"] = \"measured\"; r[\"sheets\"][\"soundings-day\"] = {\"text\": [{\"s\": \"q\", \"truth\": \"computed\"}]}"'
t strings "toml phrase" head 'app chart.toml "\"# FIXME later\\n\""'
t strings "no README, no toml" head 'rm README.md chart.toml'

# ------------------------------------------------------------------ type
t type "off scale" head 'rep "r[\"sheets\"][\"hero-day\"][\"text\"][0][\"size\"] = 17.5"'
t type "glyph budget" head 'rep "r[\"sheets\"][\"hero-day\"][\"glyph_defs\"] = 999; r[\"sheets\"][\"hero-night\"][\"glyph_defs\"] = 160.5"'
t type "caps, tracking, box" head 'rep "x = r[\"sheets\"][\"hero-night\"][\"text\"]; x[0][\"role\"] = \"label-caps\"; x[1][\"role\"] = \"label-caps\"; x[2][\"tracked_spaces\"] = 2; x[3][\"within\"] = [0, 0, 10, 10]"'
t type "176 off hero" head 'rep "r[\"sheets\"][\"approaches-day\"] = {\"text\": [{\"s\": \"BIG\", \"size\": 176, \"font\": \"serif\", \"role\": \"display\"}, {\"s\": \"x\", \"size\": 11, \"font\": \"serif\", \"role\": \"texture\", \"semantic\": False}], \"glyph_defs\": 261}"'
t type "phone scale" head 'rep "r[\"sheets\"][\"hero-phone-day\"][\"text\"][0][\"size\"] = 16"'
t type "no sheets" head 'rep "del r[\"sheets\"]"'
t type "null sheets" head 'rep "r[\"sheets\"] = None"'
t type "no report" head 'rm assets/build-report.json'
