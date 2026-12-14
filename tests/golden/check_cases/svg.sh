# SVG plug-in cases (xml, motion, flash, bounds). Sourced by check_parity.sh.
# Mutations edit the built sheets and the build report in place; helpers below run inside each case's root.

svgsub() { # svgsub <file> <old> <new>: replace the first <old>, which must be there
  MSYS_NO_PATHCONV=1 python3 - "$@" <<'EOF'
import sys
p, old, new = sys.argv[1:4]
s = open(p, encoding="utf-8", newline="").read()
if old not in s:
    sys.exit(f"svgsub: {old!r} not in {p}")
open(p, "w", encoding="utf-8", newline="").write(s.replace(old, new, 1))
EOF
}
repedit() { # repedit '<python on r, the build report>'
  python3 - "$1" <<'EOF'
import json, sys
p = "assets/build-report.json"
r = json.load(open(p, encoding="utf-8"))
t = r["sheets"]["hero-day"]["text"]
exec(sys.argv[1])
json.dump(r, open(p, "w", encoding="utf-8"), ensure_ascii=False)
EOF
}
export -f svgsub repedit

H=assets/v9/hero-day.svg
A='<animate id="hero-light-flash" attributeName="opacity" begin="0s" dur="30s" repeatCount="indefinite" calcMode="discrete" values="1;0" keyTimes="0;0.016667"/>'
F="--tier fast --dev --only"

for b in $BASES; do
  for p in xml motion flash bounds; do
    ccase "$p: base $b" "$b" ':' $F $p
  done
done

# ---- xml
ccase "xml: mismatched tag" head "svgsub $H '</radialGradient>' '</radialGradientx>'" $F xml
ccase "xml: truncated" head "python3 -c \"p='$H';s=open(p,encoding='utf-8').read();open(p,'w',encoding='utf-8').write(s[:5000])\"" $F xml
ccase "xml: invalid token" head "svgsub $H '<rect width=' '<rect & width='" $F xml
ccase "xml: unquoted attribute" head "svgsub $H 'width=\"1280\"' 'width=1280'" $F xml
ccase "xml: duplicate attribute" head "svgsub $H 'width=\"1280\"' 'width=\"1280\" width=\"1\"'" $F xml
ccase "xml: unbound prefix" head "svgsub $H '</svg>' '<use xlink:href=\"#hero-paper-wipe\"/></svg>'" $F xml
ccase "xml: undefined entity" head "svgsub $H '</svg>' '<g>&nbsp;</g></svg>'" $F xml
ccase "xml: junk after root" head "echo '<g/>' >> $H" $F xml
ccase "xml: declaration mid-file" head "svgsub $H '</svg>' '<?xml version=\"1.0\"?></svg>'" $F xml
ccase "xml: bad character reference" head "svgsub $H '</svg>' '<g>&#1;</g></svg>'" $F xml
ccase "xml: live text, script, style" head "svgsub $H '</svg>' '<text>hi</text><script>x</script><style>a{}</style><foreignObject/><image/></svg>'" $F xml
ccase "xml: ids" head "svgsub $H '</svg>' '<g id=\"other-x\"/><g id=\"hero-paper-wipe\"/><g id=\"hero-paper-wipe\"/></svg>'" $F xml
ccase "xml: hrefs and urls" head "svgsub $H '</svg>' '<use href=\"https://example.com/a-rather-long-path/to/some/where/else/entirely/x.svg#frag\"/><use href=\"#hero-nope\"/><rect fill=\"url(#hero-missing)\" stroke=\"url(#hero-paper-wipe)\"/><use href=\"\"/></svg>'" $F xml
ccase "xml: animation refs and keyTimes" head "svgsub $H '</svg>' '<g><animate attributeName=\"x\" begin=\"hero-ghost.end; 1x.begin; a.b.begin; hero-light-flash.repeat(2)\" end=\"hero-gone.begin\" values=\"0;1;0\" keyTimes=\"0;1\"/><set attributeName=\"x\" to=\"1\" repeatCount=\"indefinite\"/></g></svg>'" $F xml
ccase "xml: fade base" head "svgsub $H '</svg>' '<g><animate attributeName=\"opacity\" values=\" 0 ;1\" fill=\"freeze\" dur=\"1s\"/></g><g opacity=\"0\"><animate attributeName=\"opacity\" from=\"0.0\" to=\"1\" fill=\"freeze\" dur=\"1s\"/></g></svg>'" $F xml
ccase "xml: no viewBox" head "svgsub $H ' viewBox=\"0 0 1280 624\"' ''" $F xml
ccase "xml: root not svg" head "echo '<g xmlns=\"http://www.w3.org/2000/svg\"><text/></g>' > $H" $F xml
ccase "xml: viewBox vs report" head "svgsub $H 'viewBox=\"0 0 1280 624\"' 'viewBox=\"0 0 1281.7 624\"'" $F xml
ccase "xml: report sizes" head "repedit 'r[\"sheets\"][\"hero-day\"][\"w\"] = \"1280\"; r[\"sheets\"][\"hero-night\"][\"h\"] = 624.0; del r[\"sheets\"][\"hero-still-day\"][\"h\"]'" $F xml
ccase "xml: bad viewBox number" head "svgsub $H 'viewBox=\"0 0 1280 624\"' 'viewBox=\"0 0 12x0 624\"'" $F xml
ccase "xml: no report" head 'rm assets/build-report.json' $F xml

# ---- motion
ccase "motion: still with animation" head "svgsub assets/v9/hero-still-day.svg '</svg>' '<g>$A</g></svg>'" $F motion
ccase "motion: filter under animation" head "svgsub $H '</svg>' '<g filter=\"url(#hero-paper-wipe)\"><g filter=\"x\"/><animate attributeName=\"opacity\" values=\"0;1\" dur=\"1s\" fill=\"freeze\"/></g><g filter=\"y\"><g><set attributeName=\"opacity\" to=\"1\" begin=\"1s\"/></g></g></svg>'" $F motion
ccase "motion: syncbase" head "svgsub $H 'begin=\"0s\" dur=\"30s\"' 'begin=\"hero-x.end\" end=\"accessKey(a)\" dur=\"30s\"'" $F motion
ccase "motion: animateMotion and unreadable begin" head "svgsub $H '</svg>' '<g><animateMotion dur=\"1s\"/><animate attributeName=\"x\" begin=\"soon\"/><animate attributeName=\"x\" begin=\"\"/></g></svg>'" $F motion
ccase "motion: geometry loops" head "svgsub $H '</svg>' '<circle r=\"3\"><animate attributeName=\"r\" values=\"1;2\" dur=\"4s\" repeatCount=\"indefinite\"/><animate attributeName=\"cx\" dur=\"7s\" repeatCount=\"3\" calcMode=\"discrete\" values=\"1;2;2;3\"/></circle></svg>'" $F motion
ccase "motion: geometry one-shots" head "svgsub $H '</svg>' '<path><animate attributeName=\"stroke-dashoffset\" dur=\"5s\" fill=\"freeze\"/><animate attributeName=\"d\" dur=\"2s\"/><animate attributeName=\"stroke-dasharray\" begin=\"59.5s\" dur=\"2.25s\" fill=\"freeze\"/><animate attributeName=\"width\" begin=\"1min\" dur=\"500ms\" fill=\"freeze\"/></path></svg>'" $F motion
ccase "motion: loop period" head "svgsub $H 'dur=\"30s\"' 'dur=\"7s\"'" $F motion
ccase "motion: no loop period" head "svgsub $H ' dur=\"30s\"' ''" $F motion
ccase "motion: sets" head "svgsub $H '</svg>' '<g><set attributeName=\"opacity\" to=\"1\" begin=\"1.3s\"/><set attributeName=\"visibility\" to=\"visible\" begin=\"2s\"/></g><g opacity=\"0\"><set attributeName=\"opacity\" to=\"1\" begin=\"2.5s\"/></g><g class=\"a typed\"><set attributeName=\"opacity\" to=\"1\" begin=\"41.3s\"/></g></svg>'" $F motion
ccase "motion: opacity freeze-in" head "svgsub $H '</svg>' '<g opacity=\".5\"><animate attributeName=\"opacity\" values=\"0;1\" begin=\"0.25s\" dur=\"1s\" fill=\"freeze\"/></g></svg>'" $F motion
ccase "motion: discrete off grid" head "svgsub $H 'keyTimes=\"0;0.016667\"' 'keyTimes=\"0;0.31\"'" $F motion
ccase "motion: discrete without keyTimes" head "svgsub $H '</svg>' '<g class=\"typed\"><animate attributeName=\"opacity\" calcMode=\"discrete\" values=\"0;1;1;0;1\" begin=\"0.1s\" dur=\"1.3s\"/><animate attributeName=\"opacity\" calcMode=\"discrete\" values=\"0;1\" begin=\"44.1s\" dur=\"1.3s\"/></g></svg>'" $F motion
ccase "motion: bad keyTimes" head "svgsub $H 'keyTimes=\"0;0.016667\"' 'keyTimes=\"0;zero\"'" $F motion
ccase "motion: budget" head "svgsub $H '</svg>' '<g><animate attributeName=\"opacity\" begin=\"0.5s\" dur=\"1s\" repeatCount=\"indefinite\" calcMode=\"discrete\" values=\"1;0;1\" keyTimes=\"0;0.5;1\"/><animate attributeName=\"opacity\" begin=\"-0.5s\" dur=\"96s\" repeatCount=\"indefinite\" calcMode=\"discrete\" values=\"1;0\" keyTimes=\"0;0.5\"/></g></svg>'" $F motion
ccase "motion: continuous loop" head "svgsub $H 'calcMode=\"discrete\" values=\"1;0\"' 'values=\"1;0\"'" $F motion
ccase "motion: transform loop" head "svgsub $H '</svg>' '<g><animateTransform attributeName=\"transform\" type=\"rotate\" dur=\"4s\" repeatCount=\"indefinite\" calcMode=\"discrete\" values=\"0;90\"/></g></svg>'" $F motion
ccase "motion: phone hero and frozen sheets" head "cp $H assets/v9/soundings-day.svg; cp $H assets/v9/footer-phone-day.svg; cp $H assets/v9/log-day.svg" $F motion
ccase "motion: report violations" head "repedit 'r[\"sheets\"][\"hero-day\"][\"motion\"][\"violations\"] = [\"late cue\", 3]; r[\"sheets\"][\"hero-night\"][\"motion\"][\"class\"] = \"ambient\"'" $F motion
ccase "motion: report top-level motion" head "repedit 'r[\"motion\"] = {\"footer\": {\"class\": \"ambient\", \"violations\": \"ab\"}, \"hero\": None, \"log\": {\"class\": \"ambient\"}}'" $F motion
ccase "motion: parse error" head "svgsub $H '</defs>' '</def>'" $F motion
ccase "motion: no report" head 'rm assets/build-report.json' $F motion
ccase "motion: broken report" head 'echo "{" > assets/build-report.json' $F motion
ccase "motion: --only a missing sheet" head ':' --tier fast --dev --only motion,nosuch
ccase "motion: --out-dir" head 'mv assets/v9 assets/elsewhere' $F motion --out-dir assets/elsewhere

# ---- flash
ccase "flash: strobe" head "svgsub $H 'dur=\"30s\" repeatCount=\"indefinite\" calcMode=\"discrete\" values=\"1;0\"' 'dur=\"1s\" repeatCount=\"indefinite\" calcMode=\"discrete\" values=\"1;0;1;0;1;0;1;0\"'" $F flash
ccase "flash: period" head "svgsub $H 'dur=\"30s\"' 'dur=\"7.5s\"'" $F flash
ccase "flash: ms and min" head "svgsub $H 'dur=\"30s\"' 'dur=\"0.5min\"'; svgsub assets/v9/hero-night.svg 'dur=\"30s\"' 'dur=\"1000ms\"'" $F flash
ccase "flash: bad dur" head "svgsub $H 'dur=\"30s\"' 'dur=\"1.2.3s\"'" $F flash
ccase "flash: big circle" head "svgsub $H '</svg>' '<circle r=\"200\"><animate attributeName=\"opacity\" dur=\"4s\" repeatCount=\"indefinite\" values=\"1;0\"/></circle><rect width=\"300\" height=\"100\"><animate attributeName=\"opacity\" dur=\"4s\" repeatCount=\"indefinite\" values=\"1;0\"/></rect><rect width=\"30\"><animate attributeName=\"opacity\" dur=\"4s\" repeatCount=\"indefinite\" values=\"1;0\"/></rect></svg>'" $F flash
ccase "flash: no viewBox" head "svgsub $H ' viewBox=\"0 0 1280 624\"' ''; svgsub $H 'dur=\"30s\"' 'dur=\"3s\"'" $F flash
ccase "flash: light character" head "repedit 't[0][\"s\"] = \"light Fl R4s and Oc(2) G 10s, Q 1s\"; t[1][\"s\"] = \"light Fl R4s and Oc(2) G 10s, Q 1s\"'" $F flash
ccase "flash: no report" head 'rm assets/build-report.json' $F flash

# ---- bounds
ccase "bounds: no manifest" head "repedit 'r[\"sheets\"][\"hero-day\"][\"text\"] = []'" $F bounds
ccase "bounds: off the sheet" head "repedit 't[0][\"x0\"] = -50; t[1][\"y1\"] = 700.4; t[2][\"x1\"] = 1281.5'" $F bounds
ccase "bounds: breaks excuse" head "repedit 't[0][\"x0\"] = -50; t[0][\"s\"] = \"Weekly\"'" $F bounds
ccase "bounds: collisions" head "repedit 't[1].update({k: t[0][k] for k in (\"x0\", \"x1\", \"y\", \"y0\", \"y1\")})'" $F bounds
ccase "bounds: many collisions" head "repedit '[u.update({k: t[0][k] for k in (\"x0\", \"x1\", \"y\", \"y0\", \"y1\")}) for u in t[1:8]]'" $F bounds
ccase "bounds: texture runs" head "repedit '[u.update(semantic=False, tier=\"texture\") for u in t[0:9]]; [u.update({k: t[0][k] + 3 * i for k in (\"x0\", \"x1\")}) for i, u in enumerate(t[1:9])]'" $F bounds
ccase "bounds: exclusions" head "repedit 'e = r[\"sheets\"][\"hero-day\"]; e[\"exclusions\"] = [{\"x\": 300, \"y\": 50, \"w\": 400, \"h\": 40, \"name\": \"zzz\"}, {\"x\": 300, \"y\": 50, \"w\": 400, \"h\": 40}, {\"x\": 300, \"y\": 50, \"w\": 400, \"h\": 40, \"name\": \"TEXT_USE\"}, {\"x\": 1}]; t[1][\"within\"] = [0, 0, 1280, 624]; t[2][\"within\"] = [1, 2]'" $F bounds
ccase "bounds: rotated runs" head "repedit 'del t[0][\"y0\"]; t[0][\"rot\"] = 90; del t[1][\"y0\"]; del t[1][\"y1\"]; t[1][\"rot\"] = -30.5; t[1][\"x0\"] = 1270'" $F bounds
ccase "bounds: unreadable runs" head "repedit 't[0][\"x0\"] = \"abc\"; del t[1][\"y\"]; t[2] = [1, 2]; t[3][\"x1\"] = None; t[4][\"semantic\"] = None; t[4][\"role\"] = None'" $F bounds
ccase "bounds: bad size" head "repedit 't[0][\"size\"] = \"big\"'" $F bounds
ccase "bounds: no width" head "repedit 'r[\"sheets\"][\"hero-day\"][\"w\"] = None; t[0][\"x0\"] = -50'" $F bounds
ccase "bounds: no report" head 'rm assets/build-report.json' $F bounds
