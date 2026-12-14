"""Generate the offline goldens for tests/stats_net.rs from the original Python modules
(scripts/data/github.py, pypi.py, releases.py).

Writes tests/golden/stats/net/cases.json (every case's inputs: recorded-style GraphQL, REST and PyPI
responses, commits, hand notices) and tests/golden/stats/net/<case>.json (the Python output, as
`json.dumps(out, indent=2, ensure_ascii=False) + "\\n"`). The network is never touched: `gql`, `_rest`,
`urllib.request.urlopen` and the clock are monkeypatched. Identities and addresses are fake.

usage: python tests/golden/gen_stats_net.py
"""
import copy
import datetime as dt
import io
import json
import os
import sys
import types
import urllib.error
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
OUT = os.path.join(HERE, "stats", "net")
sys.path.insert(0, os.path.join(ROOT, "scripts"))

from data import github, pypi, releases  # noqa: E402
from data.survey import Commit  # noqa: E402

AT = "@"  # fake addresses, assembled so the source holds none whole
NOREPLY = "123+fakeuser" + AT + "users.noreply.github.com"
OTHER = "someone" + AT + "example.invalid"
FAKE_ID = {"login": "FakeUser", "names": ["Fake Person", "F. Person"],
           "emails": ["fake.person" + AT + "example.invalid"], "bots": ["Claude"]}

QUERIES = {github.QUERY_USER: "user", github.QUERY_YEAR: "year", github.QUERY_WINDOW: "window"}


def node(name, stars, langs, **kw):
    n = {"name": name, "stargazerCount": stars, "isArchived": kw.get("archived", False),
         "pushedAt": kw.get("pushed", "2026-11-30T10:11:12Z"), "createdAt": kw.get("created", "2023-04-05T06:07:08Z"),
         "defaultBranchRef": kw.get("branch", {"name": "main"}),
         "primaryLanguage": kw.get("primary", {"name": "Rust"}),
         "languages": {"edges": [{"size": s, "node": {"name": l}} for l, s in langs]}}
    for k in kw.get("drop", ()):
        n.pop(k)
    return n


USER_FULL = {"user": {
    "createdAt": "2024-02-29T23:59:59Z",
    "followers": {"totalCount": 42},
    "repositories": {"totalCount": 4, "nodes": [
        node("alpha", 7, [("Rust", 90000), ("Python", 30000), ("Shell", 1234)]),
        node("beta", 0, [], branch=None, primary=None, pushed=None, drop=("createdAt",)),
        node("gamma", 3, [("Python", 5000), ("TypeScript", 777), ("HTML", 4321), ("CSS", 99), ("Go", 3)],
             archived=True, branch={"name": "trunk"}, created=None),
        node("delta", 1, [("Rust", 1), ("Nix", 10)], branch={"name": None}, primary={"name": None}),
    ]}}}


def window_resp(by_repo, weeks):
    return {"user": {"contributionsCollection": {
        "totalCommitContributions": 321, "totalIssueContributions": 4, "totalPullRequestContributions": 12,
        "totalPullRequestReviewContributions": 2, "restrictedContributionsCount": 55,
        "contributionCalendar": {"totalContributions": 399, "weeks": weeks},
        "commitContributionsByRepository": by_repo}}}


WEEKS = [
    {"contributionDays": [{"contributionCount": 1, "date": "2025-12-07"}, {"contributionCount": 4, "date": "2025-12-08"}]},
    {"contributionDays": []},
    {"contributionDays": [{"contributionCount": 0, "date": "2025-12-14"}]},
]
BY_REPO = [
    {"repository": {"name": "alpha", "owner": {"login": "FakeUser"}, "isPrivate": False}, "contributions": {"totalCount": 100}},
    {"repository": {"name": "secret", "owner": {"login": "FakeUser"}, "isPrivate": True}, "contributions": {"totalCount": 9}},
    {"repository": {"name": "theirs", "owner": {"login": "SomeoneElse"}, "isPrivate": False}, "contributions": {"totalCount": 5}},
    {"repository": {"name": "orphan", "owner": None}, "contributions": {"totalCount": 2}},
    {"repository": {"name": "beta", "owner": {"login": "FakeUser"}}, "contributions": {"totalCount": "3"}},
]


def year_resp(n):
    return {"user": {"contributionsCollection": {"totalCommitContributions": n}}}


def run_fetch(c):
    calls = []
    fixed = dt.datetime.fromisoformat(c["now"].replace("Z", "+00:00"))

    class FakeDT(dt.datetime):
        @classmethod
        def now(cls, tz=None):
            return fixed

    def gql(token, query, variables):
        kind = QUERIES[query]
        calls.append([kind, variables])
        if kind == "user":
            return copy.deepcopy(c["user"])
        if kind == "year":
            y = variables["from"][:4]
            if c["years"].get(y) is None:
                raise RuntimeError("year failed")
            return year_resp(c["years"][y])
        return copy.deepcopy(c["window_resp"])

    saved = github.dt
    github.dt = types.SimpleNamespace(datetime=FakeDT, timezone=dt.timezone, timedelta=dt.timedelta, date=dt.date)
    try:
        window = tuple(dt.date.fromisoformat(d) for d in c["window"]) if c["window"] else None
        try:
            out = {"result": github.fetch(c["token"], c["login"], window, gql=gql)}
        except Exception:
            out = {"raised": True}
    finally:
        github.dt = saved
    out["calls"] = calls
    return out


class FakeResp(io.BytesIO):
    pass


def patched_urlopen(c, seen):
    def urlopen(req, timeout=None):
        seen["url"] = req.full_url
        seen["headers"] = [[k.lower(), v] for k, v in req.headers.items()]
        if req.data is not None:
            seen["body"] = req.data.decode()
        seen["timeout"] = timeout
        if c.get("http_error"):
            raise urllib.error.HTTPError(req.full_url, c["http_error"], "Error", {}, None)
        if c.get("url_error"):
            raise urllib.error.URLError("unreachable")
        return FakeResp(c["body"].encode())
    return urlopen


def with_urlopen(c, fn):
    seen = {}
    saved = urllib.request.urlopen
    urllib.request.urlopen = patched_urlopen(c, seen)
    try:
        try:
            out = {"result": fn()}
        except Exception:
            out = {"raised": True}
    finally:
        urllib.request.urlopen = saved
    out["request"] = seen
    return out


def with_rest(responses, fn):
    calls = []

    def fake_rest(path, token=None, timeout=20):
        calls.append([path, token])
        return copy.deepcopy(responses.get(path))

    saved = github._rest
    github._rest = fake_rest
    try:
        out = {"result": fn()}
    finally:
        github._rest = saved
    out["calls"] = calls
    return out


def commits(c):
    return [Commit(x["sha"], dt.datetime.fromisoformat(x["when"]), x["name"], x["email"], x["subject"])
            for x in c.get("commits", [])]


def run(c):
    k = c["kind"]
    if k == "fetch":
        return run_fetch(c)
    if k == "gql_http":
        return with_urlopen(c, lambda: github.gql(c["token"], getattr(github, c["query"]), c["variables"]))
    if k == "rest_http":
        return with_urlopen(c, lambda: github._rest(c["path"], c["token"]))
    if k == "edition_http":
        return with_urlopen(c, lambda: pypi.edition(c["project"]))
    if k == "languages_from_meta":
        return {"result": github.languages_from_meta(c["meta"], c["top"])}
    if k == "rest":
        a = c["args"]
        fns = {
            "repo": lambda: github.rest_repo(a["owner"], a["repo"], a["token"]),
            "languages": lambda: github.rest_languages(a["owner"], a["repo"], a["token"]),
            "releases": lambda: github.rest_releases(a["owner"], a["repo"], a["token"]),
            "runs": lambda: github.rest_runs(a["owner"], a["repo"], a["token"], a["branch"], a["n"]),
            "meta": lambda: github.rest_meta(a["owner"], a["repos"], a["token"]),
        }
        return with_rest(c["responses"], fns[c["fn"]])
    if k == "pypi_parse":
        try:
            return {"result": pypi.parse(copy.deepcopy(c["doc"]), c["project"])}
        except Exception:
            return {"raised": True}
    if k == "wheel_tag":
        return {"result": [pypi.wheel_tag(f) for f in c["filenames"]]}
    if k == "from_releases":
        return with_rest(c["responses"], lambda: releases.from_releases(c["owner"], c["repo"], c["token"]))
    if k == "from_pypi":
        return {"result": releases.from_pypi(c["repo"], c["ed"])}
    if k == "from_commits":
        return {"result": releases.from_commits(c["repo"], commits(c), c["identity"], c["owner"])}
    if k == "hand_notice":
        return {"result": [releases.hand_notice(n) for n in c["hand"]]}
    if k == "notices":
        return with_rest(c["responses"], lambda: releases.notices(
            c["flagship"], c["ed"], commits(c), c["hand"], c["token"], c["owner"], c["profile_repo"],
            c["identity"], c["cached"]))
    raise ValueError(k)


def cases():
    out = []
    full = {"kind": "fetch", "token": "t0ken", "login": "FakeUser", "now": "2026-12-13T08:09:10Z",
            "user": USER_FULL, "years": {"2024": 10, "2025": 200, "2026": 300},
            "window_resp": window_resp(BY_REPO, WEEKS)}
    out.append({**full, "name": "fetch_window", "window": ["2025-12-15", "2026-12-13"]})
    out.append({**full, "name": "fetch_default_window", "window": None,
                "window_resp": window_resp(None, WEEKS[:1]), "now": "2026-01-02T23:30:00Z",
                "years": {"2024": 1, "2025": 2, "2026": 3}})
    out.append({**full, "name": "fetch_year_fails", "window": None, "years": {"2024": 1}})
    nofollow = copy.deepcopy(USER_FULL)
    del nofollow["user"]["followers"]
    out.append({**full, "name": "fetch_missing_followers", "window": None, "user": nofollow})
    nolang = copy.deepcopy(USER_FULL)
    for n in nolang["user"]["repositories"]["nodes"]:
        n["languages"]["edges"] = []
    out.append({**full, "name": "fetch_no_languages", "window": ["2026-01-01", "2026-06-30"], "user": nolang})

    vars_ = {"login": "FakeUser", "from": "2026-01-01T00:00:00Z", "to": "2026-12-31T23:59:59Z", "note": "café ✓"}
    out.append({"name": "gql_ok", "kind": "gql_http", "token": "t0ken", "query": "QUERY_YEAR", "variables": vars_,
                "body": json.dumps({"data": {"user": {"contributionsCollection": {"totalCommitContributions": 5}}}})})
    out.append({"name": "gql_errors", "kind": "gql_http", "token": "t0ken", "query": "QUERY_USER",
                "variables": {"login": "FakeUser"}, "body": json.dumps({"data": None, "errors": [{"message": "bad"}]})})
    out.append({"name": "gql_http_error", "kind": "gql_http", "token": "t0ken", "query": "QUERY_USER",
                "variables": {"login": "FakeUser"}, "http_error": 502})
    out.append({"name": "gql_no_data", "kind": "gql_http", "token": "t0ken", "query": "QUERY_WINDOW",
                "variables": {"login": "FakeUser"}, "body": "{}"})

    out.append({"name": "rest_http_ok", "kind": "rest_http", "path": "/repos/FakeUser/alpha", "token": None,
                "body": json.dumps({"name": "alpha", "n": 1.5})})
    out.append({"name": "rest_http_token", "kind": "rest_http", "path": "repos/FakeUser/alpha/languages",
                "token": "t0ken", "body": json.dumps({"Rust": 10})})
    out.append({"name": "rest_http_404", "kind": "rest_http", "path": "repos/FakeUser/nope", "token": None,
                "http_error": 404})
    out.append({"name": "rest_http_down", "kind": "rest_http", "path": "repos/FakeUser/nope", "token": None,
                "url_error": True})
    out.append({"name": "rest_http_bad_json", "kind": "rest_http", "path": "repos/FakeUser/x", "token": None,
                "body": "<html>rate limited</html>"})

    out.append({"name": "languages_top3", "kind": "languages_from_meta", "top": 3, "meta": {
        "a": {"languages": {"Rust": 3, "Python": 3, "C": 1, "Go": 1}}, "b": {"languages": None},
        "c": {"languages": {"C": 2, "Zig": 1}}, "d": {}}})
    out.append({"name": "languages_empty", "kind": "languages_from_meta", "top": 5, "meta": {"a": {"languages": {}}}})

    repo_full = {"name": "alpha", "stargazers_count": 7, "archived": False, "pushed_at": "2026-11-30T10:11:12Z",
                 "created_at": "2023-04-05T06:07:08Z", "language": "Rust", "fork": False, "default_branch": "main"}
    repo_sparse = {"name": "beta", "pushed_at": None, "archived": 1, "default_branch": "", "fork": None}
    responses = {
        "repos/FakeUser/alpha": repo_full,
        "repos/FakeUser/alpha/languages": {"Rust": 90000, "Python": 30000},
        "repos/FakeUser/beta": repo_sparse,
        "repos/FakeUser/beta/languages": {"message": "API rate limit exceeded"},
        "repos/FakeUser/gamma": {"message": "Not Found"},
        "repos/FakeUser/delta": [1, 2],
        "repos/FakeUser/eps": {"name": "eps", "stargazers_count": None},
        "repos/FakeUser/eps/languages": {},
        "repos/FakeUser/alpha/releases?per_page=100": [{"tag_name": "v1"}],
        "repos/FakeUser/beta/releases?per_page=100": {"message": "Not Found"},
        "repos/FakeUser/alpha/actions/runs?branch=main&event=push&status=completed&per_page=5": {"workflow_runs": [
            {"name": "CI", "conclusion": "success", "updated_at": "2026-12-12T01:02:03Z", "html_url": "https://example.invalid/r/1"},
            {"conclusion": "failure"}, {"conclusion": None}]},
        "repos/FakeUser/beta/actions/runs?branch=trunk&event=push&status=completed&per_page=2": {"workflow_runs": [
            {"name": "Build", "created_at": "2026-10-01T00:00:00Z"}]},
        "repos/FakeUser/gamma/actions/runs?branch=main&event=push&status=completed&per_page=5": {"workflow_runs": []},
    }
    for fn, args, name in [
        ("repo", {"repo": "alpha"}, "rest_repo_full"), ("repo", {"repo": "beta"}, "rest_repo_sparse"),
        ("repo", {"repo": "gamma"}, "rest_repo_not_found"), ("repo", {"repo": "delta"}, "rest_repo_list"),
        ("repo", {"repo": "zeta"}, "rest_repo_none"),
        ("languages", {"repo": "alpha"}, "rest_languages_ok"), ("languages", {"repo": "beta"}, "rest_languages_message"),
        ("languages", {"repo": "zeta"}, "rest_languages_none"),
        ("releases", {"repo": "alpha"}, "rest_releases_ok"), ("releases", {"repo": "beta"}, "rest_releases_dict"),
        ("runs", {"repo": "alpha", "branch": "main", "n": 5}, "rest_runs_ok"),
        ("runs", {"repo": "beta", "branch": "trunk", "n": 2}, "rest_runs_created"),
        ("runs", {"repo": "gamma", "branch": "main", "n": 5}, "rest_runs_empty"),
        ("runs", {"repo": "zeta", "branch": "main", "n": 5}, "rest_runs_none"),
        ("meta", {"repos": ["alpha", "beta", "gamma", "delta", "eps", "zeta"]}, "rest_meta"),
    ]:
        out.append({"name": name, "kind": "rest", "fn": fn, "responses": responses,
                    "args": {"owner": "FakeUser", "token": "t0ken" if "ok" in name else None, **args}})

    doc = {"info": {"version": "0.2.0", "classifiers": [
        "License :: OSI Approved :: MIT License", "Development Status :: 4 - Beta", "Programming Language :: Rust"]},
        "releases": {
            "0.1.0": [{"filename": "fakepkg-0.1.0.tar.gz", "upload_time": "2026-03-01T10:00:00", "yanked": False}],
            "0.0.1": [{"filename": "fakepkg-0.0.1.tar.gz", "upload_time": "2025-12-31T23:59:59", "yanked": True}],
            "0.0.0": [],
            "0.2.0": [
                {"filename": "fakepkg-0.2.0-cp313-cp313-manylinux_2_17_x86_64.manylinux2014_x86_64.whl",
                 "upload_time": "2026-06-02T08:00:00"},
                {"filename": "fakepkg-0.2.0-cp312-abi3-macosx_11_0_arm64.whl", "upload_time": "2026-06-01T09:30:00",
                 "yanked": True},
                {"filename": "fakepkg-0.2.0-py3-none-any.whl", "upload_time": None},
                {"filename": "fakepkg-0.2.0.tar.gz", "upload_time": "2026-06-01T09:00:00"},
                {"filename": "fakepkg-0.2.0-1-cp311-cp311-win_amd64.whl", "upload_time": "2026-06-03T00:00:00"},
            ],
            "0.1.5": [{"filename": "fakepkg-0.1.5-py3-none-any.whl", "upload_time": "2026-03-01T09:00:00"}],
        }}
    out.append({"name": "pypi_parse_full", "kind": "pypi_parse", "project": "fakepkg", "doc": doc})
    odd = copy.deepcopy(doc)
    odd["info"]["version"] = "9.9.9"
    odd["info"]["classifiers"] = ["Development Status :: 8 - Something New  ", "Development Status :: 5 - Production/Stable"]
    out.append({"name": "pypi_parse_unreleased_version", "kind": "pypi_parse", "project": "fakepkg", "doc": odd})
    odd2 = copy.deepcopy(doc)
    odd2["info"]["classifiers"] = ["Development Status :: 9 - Odd Thing"]
    odd2["info"]["version"] = "0.0.0"
    out.append({"name": "pypi_parse_odd_status", "kind": "pypi_parse", "project": "fakepkg", "doc": odd2})
    nocls = {"info": {"version": "1.0", "classifiers": None}, "releases": {"1.0": None}}
    out.append({"name": "pypi_parse_nulls", "kind": "pypi_parse", "project": "fakepkg", "doc": nocls})
    out.append({"name": "pypi_parse_no_info", "kind": "pypi_parse", "project": "fakepkg", "doc": {"releases": {}}})
    out.append({"name": "wheel_tags", "kind": "wheel_tag", "filenames": [
        "rustmapper-0.1.3-cp313-cp313-macosx_11_0_arm64.whl", "a-1-py3-none-any.whl", "a-1-2-py3-none-any.whl",
        "short-1-any.whl", "not-a-wheel.tar.gz", "x.whl", ""]})
    out.append({"name": "edition_ok", "kind": "edition_http", "project": "fakepkg", "body": json.dumps(doc)})
    out.append({"name": "edition_http_error", "kind": "edition_http", "project": "fakepkg", "http_error": 404})
    out.append({"name": "edition_down", "kind": "edition_http", "project": "fakepkg", "url_error": True})
    out.append({"name": "edition_bad_schema", "kind": "edition_http", "project": "fakepkg", "body": "{\"info\": {}}"})

    rel = [
        {"tag_name": "v0.3.0", "name": "  Third  ", "published_at": "2026-07-01T12:00:00Z", "html_url": "https://example.invalid/v3"},
        {"tag_name": "v0.4.0-draft", "draft": True, "published_at": "2026-08-01T00:00:00Z"},
        {"tag_name": "v0.2.0", "name": None, "published_at": None, "created_at": "2026-06-01T00:00:00Z"},
        {"tag_name": None, "name": "untagged"},
        {"tag_name": "v0.1.0", "name": "", "published_at": "2026-03-01T00:00:00Z", "html_url": None},
    ]
    rel_resp = {"repos/FakeUser/flag/releases?per_page=100": rel,
                "repos/FakeUser/empty/releases?per_page=100": []}
    out.append({"name": "from_releases_ok", "kind": "from_releases", "responses": rel_resp, "owner": "FakeUser",
                "repo": "flag", "token": "t0ken"})
    out.append({"name": "from_releases_down", "kind": "from_releases", "responses": rel_resp, "owner": "FakeUser",
                "repo": "down", "token": None})
    ed = pypi.parse(copy.deepcopy(doc), "fakepkg")
    out.append({"name": "from_pypi_ok", "kind": "from_pypi", "repo": "flag", "ed": ed})
    out.append({"name": "from_pypi_none", "kind": "from_pypi", "repo": "flag", "ed": None})
    out.append({"name": "from_pypi_no_uploads", "kind": "from_pypi", "repo": "flag", "ed": {**ed, "uploads": []}})

    cms = [
        {"sha": "a" * 40, "when": "2026-03-02T02:00:00+00:00", "name": "Fake Person", "email": OTHER,
         "subject": "Notice:  later string, earlier instant? no: later"},
        {"sha": "b" * 40, "when": "2026-03-01T23:00:00-05:00", "name": "Nobody", "email": FAKE_ID["emails"][0],
         "subject": "Notice: by address, evening local"},
        {"sha": "c" * 40, "when": "2026-03-01T20:00:00-05:00", "name": "Stranger", "email": OTHER,
         "subject": "Notice: by someone else"},
        {"sha": "d" * 40, "when": "2026-02-01T10:00:00+09:30", "name": "x", "email": NOREPLY,
         "subject": "Notice:noreplyé "},
        {"sha": "e" * 40, "when": "2026-01-01T00:00:00Z", "name": "Fake Person", "email": OTHER,
         "subject": "Not a notice: fix"},
        {"sha": "f" * 40, "when": "2026-03-02T02:00:00+00:00", "name": "F. Person", "email": OTHER,
         "subject": "Notice: same instant as the first"},
        {"sha": "1234567", "when": "2026-04-01T00:00:00+14:00", "name": "Ben Russell", "email": OTHER,
         "subject": "Notice: a default-identity name"},
    ]
    out.append({"name": "from_commits_fake_identity", "kind": "from_commits", "repo": "FakeUser", "commits": cms,
                "identity": FAKE_ID, "owner": "FakeUser"})
    out.append({"name": "from_commits_default_identity", "kind": "from_commits", "repo": "Prof", "commits": cms,
                "identity": None, "owner": "FakeOwner"})

    hand = [
        {"n": 3, "date": "2026-05", "title": "Light moved", "body": "The light at the point moved.", "cite": "NtM 1/26"},
        {"tag": "X1", "repo": "flag", "title": "With tag", "url": "https://example.invalid/x", "body": ""},
        {"n": 0, "title": "zero"},
        {"n": None, "title": "no n"},
        {"tag": 7, "date": None},
        {},
    ]
    out.append({"name": "hand_notices", "kind": "hand_notice", "hand": hand})

    base = {"kind": "notices", "ed": ed, "commits": cms, "hand": hand + ["not a dict", {"tag": "X1", "repo": "flag"}],
            "token": None, "owner": "FakeUser", "profile_repo": "FakeUser", "identity": FAKE_ID, "cached": None}
    cached = [{"repo": "flag", "tag": "v0.0.9", "date": "2025-01-01", "title": "old", "url": "", "source": "release"},
              {"repo": "flag", "tag": "c0ffee0", "date": "2025-01-02", "title": "c", "url": "", "source": "commit"},
              {"repo": "flag", "tag": "v0.0.8", "date": None, "title": "p", "url": "", "source": "pypi"}]
    out.append({**base, "name": "notices_releases", "flagship": "flag", "responses": rel_resp, "token": "t0ken"})
    out.append({**base, "name": "notices_no_releases", "flagship": "empty", "responses": rel_resp})
    out.append({**base, "name": "notices_down_cached", "flagship": "down", "responses": rel_resp, "cached": cached})
    out.append({**base, "name": "notices_down_no_cache", "flagship": "down", "responses": rel_resp,
                "cached": cached[1:2]})
    out.append({**base, "name": "notices_down_no_pypi", "flagship": "down", "responses": rel_resp, "ed": None,
                "hand": [], "identity": None})
    return out


def main() -> None:
    os.makedirs(OUT, exist_ok=True)
    for f in os.listdir(OUT):
        if f.endswith(".json"):
            os.remove(os.path.join(OUT, f))
    cs = cases()
    with open(os.path.join(OUT, "cases.json"), "w", encoding="utf-8", newline="\n") as fh:
        fh.write(json.dumps(cs, indent=2, ensure_ascii=False) + "\n")
    for c in cs:
        res = run(copy.deepcopy(c))
        with open(os.path.join(OUT, c["name"] + ".json"), "w", encoding="utf-8", newline="\n") as fh:
            fh.write(json.dumps(res, indent=2, ensure_ascii=False) + "\n")
    print(f"wrote {len(cs)} cases to {os.path.relpath(OUT, ROOT)}")


if __name__ == "__main__":
    main()
