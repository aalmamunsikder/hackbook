#!/usr/bin/env python3
"""Looks once a day if the downloads of the app are still there, still the same, and still the newest:

  python3 app/tools/drivers.py            prints the report and changes nothing
  python3 app/tools/drivers.py --issue    also keeps one issue in GITHUB_REPOSITORY up to date

The list is engine/fetch/catalogue/sources.json. The sizes and checksums are those of catalogue.json beside it, which is what
the app compares with. No driver is downloaded: GitHub is only asked for sizes and checksums. That takes more questions than
GitHub allows without a token in an hour, so there has to be one in GH_TOKEN. Only api.github.com ever gets it.

"Gone", "Not handed out" and "Changed" are only said if three looks within six minutes had the same answer. Everything else that went wrong is
"could not look". If that is so for many downloads, the run ends with an error, because then the report is worth little. Run by .github/workflows/drivers.yml."""
import argparse, gzip, http.client, json, os, re, sys, time, urllib.error, urllib.request
from collections import Counter
from datetime import datetime, timezone
from pathlib import Path
from urllib.parse import quote, urljoin, urlsplit

LISTS = Path(__file__).resolve().parent.parent / "engine/fetch/catalogue"
TITLE = "Daily check of the driver downloads"
API = "https://api.github.com"
DORTANIA = "dortania/build-repo"
BUILDS = f"https://raw.githubusercontent.com/{DORTANIA}/builds/config.json"
PAUSES = (60, 300)
FAULTS_IN_A_ROW = 10
LONGEST = 64 * 1024 * 1024
UNKNOWN_AT_MOST = 10
FINE, GONE, WITHHELD, CHANGED, UNKNOWN = "fine", "gone", "withheld", "changed", "unknown"
# A person has to do something about these.
TROUBLE = {GONE: "Gone", WITHHELD: "Not handed out", CHANGED: "Changed"}
LICENCE = "Its licence changed on 10 October 2026 and now forbids any use with AI. Read the licence before anything else."
# Older versions that were chosen. The reasons are in sources.json and in engine/fetch/CATALOGUE.md.
KEPT = {
    "nootedred": LICENCE,
    "forgedinvariant": LICENCE,
    "realtekrtl8111": "Its author tells people with AMD processors to stay on 2.4.2.",
    "realtekrtl8111-high-sierra": "The last version for macOS High Sierra.",
    "hfspluslegacy": "The project has another file under this name since August 2025.",
}


class Fault(Exception):
    """Nobody can say anything about the file. Never the same as gone."""


class Stay(urllib.request.HTTPRedirectHandler):
    """Every step to another address is checked first."""

    def redirect_request(self, *_):
        return None


OPENER = urllib.request.build_opener(Stay)


def send(method, url, headers, body=None):
    """One question: the status, the headers in lower case, and the text of the answer."""
    try:
        try:
            reply = OPENER.open(urllib.request.Request(url, body, headers, method=method), timeout=30)
        except urllib.error.HTTPError as answer:
            reply = answer
        with reply:
            text = b"" if method == "HEAD" else reply.read(LONGEST)
            return reply.status, {name.lower(): value for name, value in reply.headers.items()}, text
    except (OSError, http.client.HTTPException) as why:
        raise Fault(f"no answer from {urlsplit(url).hostname} ({type(why).__name__})") from None


class Web:
    """Asks GitHub, each question once. A new one is made for every look."""

    def __init__(self, send, token):
        self.send, self.token, self.answers, self.row, self.limited = send, token, {}, 0, False

    def ask(self, method, url):
        """The status, the headers and the text. The status is 200, or None if there is nothing at this address."""
        if (method, url) not in self.answers:
            if self.row >= FAULTS_IN_A_ROW:
                raise Fault("too many questions in a row had no answer")
            try:
                self.answers[method, url] = self.follow(method, url)
                self.row = 0
            except Fault:
                self.row += 1
                raise
        return self.answers[method, url]

    def follow(self, method, url):
        for _ in range(6):
            api = url.startswith(API + "/")
            if api and self.limited:
                raise Fault("GitHub wants a pause")
            headers = {"User-Agent": "driver-check/1.0", "Accept-Encoding": "gzip" if method == "GET" else "identity"}
            if api:
                headers["Accept"] = "application/vnd.github+json"
                if self.token:
                    headers["Authorization"] = f"Bearer {self.token}"
            status, given, text = self.send(method, url, headers)
            if status == 200:
                return status, given, text
            # 451: taken down after a complaint.
            if status in (404, 410, 451):
                return None, given, b""
            if api and status in (403, 429) and (given.get("x-ratelimit-remaining") == "0" or "retry-after" in given):
                self.limited = True
                raise Fault("GitHub wants a pause")
            if status not in (301, 302, 303, 307, 308):
                raise Fault(f"{urlsplit(url).hostname} answered with {status}")
            url = urljoin(url, given.get("location", ""))
            at = urlsplit(url)
            # The same places as in the app: may_redirect in engine/fetch/src/address.rs.
            if at.scheme != "https" or not (at.netloc == "api.github.com" if api else at.netloc == "github.com" or at.netloc.endswith(".githubusercontent.com")):
                raise Fault("GitHub leads to a place that the app doesn't accept")
        raise Fault("GitHub leads from one address to the next")

    def size(self, url):
        """If the file is there, and its size if the server tells it."""
        status, given, _ = self.ask("HEAD", url)
        length = given.get("content-length", "")
        return status is not None, int(length) if length.isdigit() else None

    def json(self, url):
        """The answer, or None if there is nothing."""
        status, given, text = self.ask("GET", url)
        if status is None:
            return None
        try:
            return json.loads(gzip.decompress(text) if given.get("content-encoding") == "gzip" else text)
        except (ValueError, OSError, EOFError):
            raise Fault("GitHub's answer can't be read") from None

    def folder(self, repo, path, commit=None):
        """The files beside this one, by name. Without a commit: as the project is today."""
        found = self.json(f"{API}/repos/{repo}/contents/{quote(path.rpartition('/')[0])}" + (f"?ref={commit}" if commit else ""))
        return {one["name"]: one for one in found or [] if one["type"] == "file"}


def number(text):
    """The first number with dots in a name: "v2.3.0-beta.4" is 2.3.0."""
    found = re.search(r"\d+(?:\.\d+)*", text)
    return tuple(map(int, found[0].split("."))) if found else ()


def shown(text):
    """A name that a stranger chose. Between these signs GitHub makes no link of it and calls nobody."""
    return "`" + (re.sub(r"[^A-Za-z0-9 ._+/-]", "?", str(text))[:60].strip() or "?") + "`"


def release_of(source):
    """Repository, tag and file, or None for a file at a commit."""
    if source["kind"] == "dortania":
        return DORTANIA, f"{source['product']}-{source['commit'][:7]}", source["asset"]
    return (source["repo"], source["tag"], source["asset"]) if source["kind"] == "release" else None


def look_at_file(web, source, known):
    """The state, the reason, and if there was a checksum to compare."""
    there, size = web.size(known["urls"][0])
    release, digest = release_of(source), None
    if release:
        repo, tag, name = release
        found = web.json(f"{API}/repos/{repo}/releases/tags/{quote(tag)}")
        listed = next((one for one in (found or {}).get("assets", []) if one["name"] == name), None)
        digest = (listed or {}).get("digest")
        gone = "The release is there, but this file is no longer in it." if found else "The whole release is no longer there."
    else:
        listed = web.folder(source["repo"], source["path"], source["commit"]).get(source["path"].rpartition("/")[2])
        gone = "The file is no longer at its address."
    if there and not listed:
        raise Fault("GitHub hands out the file but doesn't list it")
    if listed and not there:
        return WITHHELD, "GitHub still lists the file, but there is nothing at its address.", False
    if not there:
        return GONE, gone, False
    size = listed["size"] if size is None else size
    if size != known["size"]:
        return CHANGED, f"It has {size:,} bytes now. The app expects {known['size']:,}.", False
    # Files from before June 2025 have none. A file that takes their place gets one.
    if digest and digest.startswith("sha256:"):
        if digest != f"sha256:{known['sha256']}":
            return CHANGED, "It has the same size, but another checksum.", True
        return FINE, "", True
    return FINE, "", False


def look_for_newer(web, source):
    """What is newer, in words, or nothing."""
    if source["kind"] == "release":
        ours = web.json(f"{API}/repos/{source['repo']}/releases/tags/{quote(source['tag'])}")
        if not ours:
            return ""
        found = web.json(f"{API}/repos/{source['repo']}/releases?per_page=30") or []
        newer = [one for one in found if not one["draft"] and one["published_at"] > ours["published_at"] and one["tag_name"] != source["tag"]
                 and (ours["prerelease"] or not one["prerelease"]) and number(one["tag_name"]) >= number(source["tag"])]
        best = max(newer, key=lambda one: (number(one["tag_name"]), one["published_at"]), default=None)
        return f"{shown(best['tag_name'])} from {day(best['published_at'])}. [Releases](https://github.com/{source['repo']}/releases)" if best else ""
    if source["kind"] == "dortania":
        builds = (web.json(BUILDS) or {})[source["product"]]["versions"]
        best = max(builds, key=lambda one: one["date_built"])
        ours = next((one["date_built"] for one in builds if one["commit"]["sha"] == source["commit"]), "")
        return f"a build from {day(best['date_built'])}, {shown(best['commit']['sha'][:7])}. [Builds](https://github.com/{DORTANIA}/releases)" if best["date_built"] > ours else ""
    repo, path = source["repo"], source["path"]
    name = path.rpartition("/")[2]
    then, now = web.folder(repo, path, source["commit"]), web.folder(repo, path)
    page = f"[Project](https://github.com/{repo})"
    # Some projects write the version into the name: "AMFIPass-v1.4.1-RELEASE.zip".
    plain = lambda text: re.sub(r"-v\d+(\.\d+)*", "-v", text)
    later = [one for one in now if plain(one) == plain(name) and number(one.partition("-v")[2]) > number(name.partition("-v")[2])] if "-v" in name else []
    if later:
        return f"{shown(max(later, key=lambda one: number(one.partition('-v')[2])))}. {page}"
    if name not in then:
        return ""
    if name not in now:
        return f"the project has taken the file out of its newest state. {page}"
    return "" if now[name]["sha"] == then[name]["sha"] else f"the project has changed the file. {page}"


def day(text):
    at = datetime.fromisoformat(text[:10])
    return f"{at.day} {at:%B %Y}"


def look(web, item, known):
    """Everything about one download."""
    found = {"state": UNKNOWN, "why": "", "sum": False, "newer": "", "asked": False}
    strange = (KeyError, TypeError, ValueError, AttributeError)
    try:
        found["state"], found["why"], found["sum"] = look_at_file(web, item["from"], known)
    except (Fault, *strange) as why:
        found["why"] = f"{why}." if isinstance(why, Fault) else "GitHub's answer has another form than before."
    try:
        found["newer"], found["asked"] = look_for_newer(web, item["from"]), True
    except (Fault, *strange):
        pass
    return found


def look_at_all(items, known, token, send=send, sleep=time.sleep):
    """Looks again at everything that is not fine. A fault for a moment is gone by then."""
    results = {}
    for pause in (0, *PAUSES):
        again = [item for item in items if item["id"] not in results or results[item["id"]]["state"] != FINE or not results[item["id"]]["asked"]]
        if not again:
            break
        sleep(pause)
        web = Web(send, token)
        for item in again:
            new, old = look(web, item, known[item["id"]]), results.get(item["id"])
            if old and new["state"] != old["state"] and new["state"] in TROUBLE:
                new.update(state=UNKNOWN, why="The answers were not the same each time.")
            results[item["id"]] = new
    return results


def report(items, known, results, now):
    count = Counter(one["state"] for one in results.values())
    newer = [item for item in items if results[item["id"]]["newer"]]
    unasked = sum(not one["asked"] for one in results.values())
    calm = count[FINE] == len(items)
    lines = [f"Hackbook gets these files from GitHub while it makes the startup files for a PC. This is what a look at all {len(items)} of them found on {now.day} {now:%B %Y at %H:%M} UTC.", ""]

    def part(title, words, rows):
        if rows:
            lines.extend([f"## {title}", "", words, "", *rows, ""])

    def rows(state):
        return [f"- **{item['displayName']} {item['version']}** (`{item['id']}`): {results[item['id']]['why']} [Address]({quote(known[item['id']]['urls'][0], safe=':/')})"
                for item in items if results[item["id"]]["state"] == state]

    part(TROUBLE[GONE], "A PC that needs one of these files can't get its startup files until the list has another source.", rows(GONE))
    part(TROUBLE[WITHHELD], "The app can't download these files, although their release still names them. Look at the address by hand, and find another source if it stays like this.", rows(WITHHELD))
    part(TROUBLE[CHANGED], "The app refuses these files, because they are not the ones that were looked at. Find out why they changed before the list takes them.", rows(CHANGED))
    # Several downloads can be from one release.
    groups = {}
    for item in newer:
        groups.setdefault((results[item["id"]]["newer"], KEPT.get(item["id"], "")), []).append(f"**{item['displayName']} {item['version']}** (`{item['id']}`)")
    rows_of = lambda kept: [f"- {', '.join(names)}: {what}" + (f" {why}" if why else "") for (what, why), names in groups.items() if bool(why) == kept]
    part("Newer", "Nothing is broken. The app stays with its version until a person has read what changed and tried it.", rows_of(False))
    part("Newer, but the older one was chosen", "Nothing to do, unless the reason is no longer true.", rows_of(True))
    part("Could not look", "This says nothing about the files. The next check looks again.", rows(UNKNOWN))
    if count[FINE]:
        sums = sum(one["sum"] for one in results.values() if one["state"] == FINE)
        lines += ["## All fine" if calm else "## The others are fine", "",
                  f"{count[FINE]} downloads are there and have the right size. For {sums} of them GitHub has a checksum, and it is the right one. For the other {count[FINE] - sums}, only the size was compared."]
    if unasked:
        lines += ["", f"For {unasked} downloads it could not be found out if there is a newer version."]
    return "\n".join(lines).strip() + "\n"


def named(text):
    """The downloads that a report names as trouble."""
    parts = re.split(r"^## (.+)$", text.replace("\r", ""), flags=re.M)
    return {found for title, rows in zip(parts[1::2], parts[2::2]) if title.strip() in TROUBLE.values() for found in re.findall(r"^- \*\*.*?\*\* \(`([^`]+)`\):", rows, flags=re.M)}


def keep_issue(repo, token, text, send=send):
    """Opens the one issue only for trouble, and never closes it. Says what it did."""
    def ask(method, path, **body):
        headers = {"User-Agent": "driver-check/1.0", "Accept": "application/vnd.github+json", "Authorization": f"Bearer {token}"}
        status, _, answer = send(method, f"{API}/repos/{repo}/issues{path}", headers, json.dumps(body).encode() if body else None)
        if status not in (200, 201):
            raise Fault(f"api.github.com answered with {status}")
        return json.loads(answer)

    trouble = named(text)
    # Only those of the workflow itself: anybody can open an issue with this title.
    found = [one for one in ask("GET", "?state=all&creator=github-actions%5Bbot%5D&per_page=100") if one["title"] == TITLE and "pull_request" not in one]
    issue = next((one for one in found if one["state"] == "open"), found[0] if found else None)
    text += "\n---\nThis text is written anew every day, and a comment says so if another download gets into trouble. The check never closes this issue. If it is closed while something is in trouble, the next check opens it again.\n"
    if issue and issue["state"] == "open":
        # GitHub tells nobody about a changed text, but it does about a comment.
        if new := sorted(trouble - named(issue.get("body") or "")):
            ask("POST", f"/{int(issue['number'])}/comments", body=f"New since the last look: {', '.join(f'`{one}`' for one in new)}. The text at the top has the details.")
        ask("PATCH", f"/{int(issue['number'])}", body=text)
        return "The open issue has the new report."
    if not trouble:
        return "Nothing is in trouble, so no issue was opened."
    if issue:
        ask("PATCH", f"/{int(issue['number'])}", body=text, state="open")
        return "The issue is open again."
    ask("POST", "", title=TITLE, body=text)
    return "A new issue was opened."


def main():
    words = argparse.ArgumentParser(description="Looks if the downloads of the app are still there, the same and the newest.")
    words.add_argument("--issue", action="store_true", help="keep the issue in GITHUB_REPOSITORY up to date")
    options = words.parse_args()
    token, repo = os.environ.get("GH_TOKEN", ""), os.environ.get("GITHUB_REPOSITORY", "")
    if options.issue and not (token and repo):
        sys.exit("For --issue, GH_TOKEN and GITHUB_REPOSITORY are needed.")
    items = [one for one in json.loads((LISTS / "sources.json").read_text(encoding="utf-8"))["downloads"] if one.get("state") != "notMeasured"]
    known = {one["id"]: one for one in json.loads((LISTS / "catalogue.json").read_text(encoding="utf-8"))["components"]}
    missing = [item["id"] for item in items if item["id"] not in known]
    if missing:
        sys.exit(f"catalogue.json is older than sources.json. It has no {', '.join(missing)}.")
    results = look_at_all(items, known, token)
    text = report(items, known, results, datetime.now(timezone.utc))
    print(text)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
            summary.write(text)
    unknown = sum(one["state"] == UNKNOWN for one in results.values())
    if unknown > min(UNKNOWN_AT_MOST, len(items) - 1):
        sys.exit(f"{unknown} of {len(items)} downloads could not be looked at. The issue stays as it was.")
    if options.issue:
        try:
            print(keep_issue(repo, token, text))
        except Fault as why:
            print(f"The issue could not be written: {why}.")
            sys.exit(1 if named(text) else 0)


if __name__ == "__main__":
    main()
