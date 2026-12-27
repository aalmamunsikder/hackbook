#!/usr/bin/env python3
"""Tests of tools/drivers.py: python3 app/tests/test_drivers.py. Every answer here is made up, and nothing uses the internet."""
import gzip, io, json, os, sys, unittest
from contextlib import redirect_stdout
from datetime import datetime, timezone
from pathlib import Path
from unittest import mock

APP = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(APP / "tools"))
import drivers  # noqa: E402
from drivers import API, CHANGED, FINE, GONE, UNKNOWN, WITHHELD  # noqa: E402

SUM, OTHER, COMMIT = "a" * 64, "b" * 64, "c" * 40
STORE = "https://release-assets.githubusercontent.com/some/file?key=1"
NOW = datetime(2027, 1, 2, 5, 23, tzinfo=timezone.utc)


def download(name, source, url, size=1000):
    return {"id": name, "displayName": name.title(), "version": "1.0", "from": source}, {"id": name, "urls": [url], "size": size, "sha256": SUM}


def release(tag, published="2026-01-01T00:00:00Z", prerelease=False, draft=False, **asset):
    return {"tag_name": tag, "published_at": published, "prerelease": prerelease, "draft": draft, "assets": [{"name": "x.zip", "size": 1000, "digest": f"sha256:{SUM}", **asset}]}


class GitHub:
    """Answers from a table: an address leads to a status, or to what a page says. A list is used up one by one."""

    def __init__(self):
        self.pages, self.asked, self.written = {}, [], []
        self.item, self.known = download("driver", {"kind": "release", "repo": "a/b", "tag": "v1.0", "asset": "x.zip"}, "https://github.com/a/b/releases/download/v1.0/x.zip")
        self.address = self.known["urls"][0]
        self.tag, self.list = f"{API}/repos/a/b/releases/tags/v1.0", f"{API}/repos/a/b/releases?per_page=30"
        self.pages = {self.address: 302, STORE: 1000, self.tag: release("v1.0"), self.list: [release("v1.0")]}

    def send(self, method, url, headers, body=None):
        self.asked.append((method, url, headers))
        if method in ("POST", "PATCH"):
            self.written.append((method, url, json.loads(body)))
            return 200, {}, b"{}"
        page = self.pages.get(url, 404)
        if isinstance(page, tuple):
            page = page[min(sum(one[1] == url for one in self.asked), len(page)) - 1]
        if isinstance(page, Exception):
            raise page
        if method == "HEAD" and isinstance(page, int) and page >= 1000:
            return 200, {"content-length": str(page)}, b""
        if isinstance(page, int):
            return page, {"location": STORE} if page == 302 else {}, b""
        return 200, {"content-encoding": "gzip"}, gzip.compress(json.dumps(page).encode())

    def look(self, *more):
        self.slept = []
        both = [(self.item, self.known), *more]
        self.items, self.all = [one[0] for one in both], {one[1]["id"]: one[1] for one in both}
        self.results = drivers.look_at_all(self.items, self.all, "secret", self.send, self.slept.append)
        return self.results["driver"]

    def report(self):
        return drivers.report(self.items, self.all, self.results, NOW)


class Drivers(unittest.TestCase):
    def setUp(self):
        self.github = GitHub()

    def test_all_fine(self):
        found = self.github.look()
        self.assertEqual((found["state"], found["sum"], found["newer"], self.github.slept), (FINE, True, "", [0]))
        text = self.github.report()
        self.assertIn("## All fine\n\n1 downloads are there and have the right size. For 1 of them GitHub has a checksum", text)
        for title in ("Gone", "Changed", "Newer", "Could not look"):
            self.assertNotIn(f"## {title}", text)

    def test_only_the_api_gets_the_token(self):
        self.github.look()
        for _, url, headers in self.github.asked:
            self.assertEqual("Authorization" in headers, url.startswith(API + "/"), url)
        self.assertTrue(all(method == "HEAD" for method, url, _ in self.github.asked if not url.startswith(API)))

    def test_gone(self):
        for listed, words in ((404, "The whole release is no longer there."), (451, "whole release"), (release("v1.0", name="other.zip"), "no longer in it")):
            self.github = GitHub()
            self.github.pages.update({self.github.address: 404, self.github.tag: listed})
            found = self.github.look()
            self.assertEqual(found["state"], GONE)
            self.assertIn(words, found["why"])
            self.assertEqual(self.github.slept, [0, 60, 300])
        self.assertIn("## Gone", self.github.report())
        self.assertIn("**Driver 1.0** (`driver`): The release is there", self.github.report())
        self.assertNotIn("fine", self.github.report())

    def test_changed(self):
        self.github.pages[STORE] = 1001
        self.assertEqual(self.github.look()["state"], CHANGED)
        self.assertIn("It has 1,001 bytes now. The app expects 1,000.", self.github.report())
        self.github = GitHub()
        self.github.pages[self.github.tag] = release("v1.0", digest=f"sha256:{OTHER}")
        self.assertEqual(self.github.look()["state"], CHANGED)
        self.assertIn("the same size, but another checksum", self.github.report())

    def test_without_a_checksum_the_report_says_so(self):
        self.github.pages[self.github.tag] = release("v1.0", digest=None)
        self.assertEqual((self.github.look()["state"], self.github.results["driver"]["sum"]), (FINE, False))
        self.assertIn("For 0 of them GitHub has a checksum, and it is the right one. For the other 1, only the size", self.github.report())

    def test_a_fault_for_a_moment_is_no_alarm(self):
        for page in ((404, 302), (drivers.Fault("no answer"), 302), (502, 302), (404, 404, 302)):
            self.github = GitHub()
            self.github.pages[self.github.address] = page
            self.assertEqual(self.github.look()["state"], FINE, page)

    def test_could_not_look_is_not_gone(self):
        nothing = drivers.Fault("no answer")
        for address, listed in ((nothing, nothing), (500, 500), (404, 500), (302, 404), ((404, 500, 404), 404), (404, {"assets": [{}]}), (404, [1])):
            self.github = GitHub()
            self.github.pages.update({self.github.address: address, self.github.tag: listed})
            self.assertEqual(self.github.look()["state"], UNKNOWN, (address, listed))
            self.assertIn("## Could not look", self.github.report())
            self.assertNotIn("## Gone", self.github.report())

    def test_listed_but_not_handed_out_is_trouble(self):
        self.github.pages[self.github.address] = 404
        self.assertEqual((self.github.look()["state"], self.github.slept), (WITHHELD, [0, 60, 300]))
        self.assertIn("## Not handed out", self.github.report())
        self.assertEqual(drivers.named(self.github.report()), {"driver"})
        for address in ((404, 404, 500), (404, 500, 404)):
            self.github = GitHub()
            self.github.pages[self.github.address] = address
            self.assertEqual(self.github.look()["state"], UNKNOWN, address)

    def test_the_app_would_not_follow_to_another_place(self):
        with mock.patch(f"{__name__}.STORE", "https://github.com.example.org/x"):
            self.assertEqual(self.github.look()["state"], UNKNOWN)
        self.assertFalse(any("example.org" in url for _, url, _ in self.github.asked))

    def test_a_pause_that_github_wants_is_kept(self):
        def send(method, url, headers, body=None):
            self.github.asked.append(url)
            return (403, {"x-ratelimit-remaining": "0"}, b"") if url.startswith(API) else (200, {"content-length": "1000"}, b"")
        web = drivers.Web(send, "")
        for _ in range(3):
            self.assertEqual(drivers.look(web, self.github.item, self.github.known)["state"], UNKNOWN)
        self.assertEqual(sum(url.startswith(API) for url in self.github.asked), 1)

    def test_a_dead_connection_ends_soon(self):
        asked = []
        def send(method, url, *_):
            asked.append(url)
            raise drivers.Fault("no answer")
        both = [download(f"d{at}", {**self.github.item["from"], "tag": f"v{at}"}, f"https://github.com/{at}") for at in range(99)]
        found = drivers.look_at_all([one[0] for one in both], {one[1]["id"]: one[1] for one in both}, "", send, lambda _: None)
        self.assertEqual({one["state"] for one in found.values()}, {UNKNOWN})
        self.assertEqual(len(asked), 3 * drivers.FAULTS_IN_A_ROW)

    def test_newer(self):
        late = "2026-06-05T00:00:00Z"
        for tag, more, newer in (("v1.1", {}, True), ("v1.0-2", {}, True), ("v1.1-beta", {"prerelease": True}, False), ("v1.1", {"draft": True}, False), ("v0.9.9", {}, False)):
            self.github = GitHub()
            self.github.pages[self.github.list] = [release(tag, late, **more), release("v1.0")]
            found = self.github.look()
            self.assertEqual((found["state"], bool(found["newer"])), (FINE, newer), tag)
        self.github.pages[self.github.list] = [release("v1.1", late)]
        self.github.look()
        self.assertIn("## Newer\n", self.github.report())
        self.assertIn("**Driver 1.0** (`driver`): `v1.1` from 5 June 2026. [Releases](https://github.com/a/b/releases)", self.github.report())
        # Someone who has a beta wants to know about the next one, and about the finished version.
        self.github.pages[self.github.tag] = release("v1.0", prerelease=True)
        self.github.pages[self.github.list] = [release("v1.1-beta", late, prerelease=True)]
        self.assertTrue(self.github.look()["newer"])

    def test_downloads_of_one_release_share_a_line(self):
        self.github.pages[self.github.list] = [release("v1.1", "2026-06-05T00:00:00Z")]
        self.github.look(({**self.github.item, "id": "second"}, {**self.github.known, "id": "second"}))
        self.assertIn("(`driver`), **Driver 1.0** (`second`): `v1.1`", self.github.report())
        with mock.patch.dict(drivers.KEPT, {"second": "Chosen."}):
            self.assertIn("## Newer, but the older one was chosen", self.github.report())

    def test_a_file_at_a_commit(self):
        folder = f"{API}/repos/a/b/contents/some%20kexts"
        name = "K-v1.4.1-RELEASE.zip"
        one = lambda name, sha: {"name": name, "type": "file", "sha": sha, "size": 1000}
        item, known = download("driver", {"kind": "commit", "repo": "a/b", "commit": COMMIT, "path": f"some kexts/{name}"}, "https://raw.githubusercontent.com/a/b/x")
        for now, words in (([one(name, "1")], ""), ([one(name, "2")], "has changed the file"), ([one("L-v2.zip", "1")], "taken the file out"), (404, "taken the file out"), ([one(name, "1"), one("K-v1.10.0-RELEASE.zip", "3"), one("K-v1.2-RELEASE.zip", "3")], "`K-v1.10.0-RELEASE.zip`")):
            self.github.item, self.github.known = item, known
            self.github.pages = {known["urls"][0]: 1000, f"{folder}?ref={COMMIT}": [one(name, "1")], folder: now}
            found = self.github.look()
            self.assertEqual((found["state"], found["asked"]), (FINE, True))
            self.assertIn(words, found["newer"])
            self.assertEqual(bool(words), bool(found["newer"]))
        self.github.pages = {}
        self.assertEqual(self.github.look()["state"], GONE)

    def test_a_build_of_dortania(self):
        build = lambda sha, built: {"commit": {"sha": sha}, "date_built": built}
        self.github.item, self.github.known = download("driver", {"kind": "dortania", "product": "P", "commit": COMMIT, "asset": "x.zip"}, self.github.address)
        self.github.pages[f"{API}/repos/dortania/build-repo/releases/tags/P-ccccccc"] = release("P-ccccccc")
        self.github.pages[drivers.BUILDS] = {"P": {"versions": [build(COMMIT, "2026-03-01"), build("d" * 40, "2026-02-01")]}}
        self.assertEqual((self.github.look()["state"], self.github.results["driver"]["newer"]), (FINE, ""))
        self.github.pages[drivers.BUILDS]["P"]["versions"].append(build("e" * 40, "2026-04-01"))
        self.assertIn("a build from 1 April 2026, `eeeeeee`", self.github.look()["newer"])

    def test_text_of_a_stranger_can_do_nothing(self):
        self.github.pages[self.github.list] = [release("v9 `@someone` [a](http://x.com)\n::error::<b>#1 $(id)", "2026-06-05T00:00:00Z")]
        self.github.look()
        line = next(line for line in self.github.report().splitlines() if line.startswith("- "))
        for bad in ("@", "[a]", "::", "<", "#1", "$("):
            self.assertNotIn(bad, line)
        self.assertEqual(line.count("`"), 4)

    def test_one_issue(self):
        page = f"{API}/repos/me/app/issues?state=all&creator=github-actions%5Bbot%5D&per_page=100"
        issue = lambda number, state, title=drivers.TITLE, **more: {"number": number, "state": state, "title": title, **more}
        rows = lambda title, *ids: f"Report\n\n## {title}\n\n" + "".join(f"- **Driver 1.0** (`{one}`): Why.\n" for one in ids)
        calm, bad = "Report\n\n" + rows("Newer", "a") + rows("Could not look", "b"), rows("Gone", "a")
        self.assertEqual((drivers.named(calm), drivers.named(bad), drivers.named(rows("Changed", "a", "b").replace("\n", "\r\n"))), (set(), {"a"}, {"a", "b"}))
        for issues, text, written in (
            ([], calm, []),
            ([], bad, [("POST", "")]),
            ([issue(1, "open", "Something else"), issue(2, "open", pull_request={})], bad, [("POST", "")]),
            ([issue(5, "open", body=bad)], calm, [("PATCH", "/5")]),
            ([issue(5, "open", body=bad)], bad, [("PATCH", "/5")]),
            # Somebody has to hear about another one, once.
            ([issue(5, "open", body=bad)], rows("Not handed out", "a", "b"), [("POST", "/5/comments"), ("PATCH", "/5")]),
            ([issue(5, "open", body=None)], bad, [("POST", "/5/comments"), ("PATCH", "/5")]),
            ([issue(6, "closed", body=bad), issue(5, "open", body=bad)], bad, [("PATCH", "/5")]),
            ([issue(5, "closed", body=bad)], calm, []),
            ([issue(5, "closed", body=bad)], bad, [("PATCH", "/5")]),
        ):
            self.github.pages, self.github.written = {page: issues}, []
            # The sending of issues unpacks nothing.
            send = lambda method, url, headers, body=None: (200, {}, json.dumps(issues).encode()) if method == "GET" and url == page else self.github.send(method, url, headers, body)
            drivers.keep_issue("me/app", "secret", text, send)
            self.assertEqual([(method, url.partition("/issues")[2]) for method, url, _ in self.github.written], written)
            for method, url, body in self.github.written:
                if url.endswith("/comments"):
                    self.assertRegex(body["body"], "^New since the last look: `[ab]`\\. ")
                    continue
                self.assertTrue(body["body"].startswith("Report"))
                self.assertEqual(body.get("title"), drivers.TITLE if method == "POST" else None)
                self.assertNotEqual(body.get("state"), "closed")

    def run_main(self, state, *words, issue=None, unknown=0):
        """The whole program with the real list, and the same made-up result for every download."""
        out = io.StringIO()
        result = {"state": state, "why": "Why.", "sum": True, "newer": "", "asked": True}
        everything = lambda items, known, token: {item["id"]: {**result, "state": UNKNOWN} if at < unknown else result for at, item in enumerate(items)}
        with mock.patch.object(drivers, "look_at_all", everything), mock.patch.object(drivers, "keep_issue", issue or mock.Mock(return_value="")) as keep, \
                mock.patch.object(sys, "argv", ["drivers.py", *words]), mock.patch.dict(os.environ, {"GH_TOKEN": "secret", "GITHUB_REPOSITORY": "me/app", "GITHUB_STEP_SUMMARY": ""}), redirect_stdout(out):
            try:
                drivers.main()
                code = 0
            except SystemExit as end:
                code = end.code
        return code, keep.call_args, out.getvalue()

    def test_the_whole_program(self):
        code, issue, out = self.run_main(FINE)
        self.assertEqual((code, issue), (0, None))
        self.assertIn("## All fine", out)
        self.assertEqual([bool(drivers.named(self.run_main(state, "--issue")[1].args[2])) for state in (FINE, GONE, WITHHELD, CHANGED)], [False, True, True, True])
        code, issue, _ = self.run_main(UNKNOWN, "--issue")
        self.assertTrue(code)
        self.assertIsNone(issue)
        # A few that could not be looked at are nothing. If they are many, the run fails and the issue stays.
        for unknown, fails in ((drivers.UNKNOWN_AT_MOST, False), (drivers.UNKNOWN_AT_MOST + 1, True)):
            code, issue, _ = self.run_main(FINE, "--issue", unknown=unknown)
            self.assertEqual((bool(code), issue is None), (fails, fails))
        broken = mock.Mock(side_effect=drivers.Fault("no answer"))
        self.assertEqual([self.run_main(state, "--issue", issue=broken)[0] for state in (FINE, GONE)], [0, 1])

    def test_the_real_list_can_be_read(self):
        read = lambda name: json.loads((drivers.LISTS / name).read_text(encoding="utf-8"))
        items, known = read("sources.json")["downloads"], {one["id"]: one for one in read("catalogue.json")["components"]}
        ids = {item["id"] for item in items}
        self.assertLessEqual(set(drivers.KEPT), ids)
        for item in items:
            self.assertIn(item["from"]["kind"], ("release", "commit", "dortania"))
            if item.get("state") == "notMeasured":
                continue
            # Only the first address is looked at.
            address, = known[item["id"]]["urls"]
            release = drivers.release_of(item["from"])
            place = "https://github.com/{}/releases/download/{}/{}".format(*release) if release else "https://raw.githubusercontent.com/{repo}/{commit}/{path}".format(**item["from"])
            self.assertEqual(address, place)


if __name__ == "__main__":
    unittest.main()
