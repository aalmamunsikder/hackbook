#!/usr/bin/env python3
"""A table of the PCs that people have told about, for the maintainer. Uses no network itself:

  gh issue list --label "real pc" --state all --limit 1000 --json number,body | python3 app/tools/reports.py > table.md

Starts that failed stand in the same table, and there are only counts below it, never a percentage: people who had luck
write more often than others. A card that does not follow the form is not in the table. It is named on the error output with
the reason, to be looked at by hand. The form is .github/ISSUE_TEMPLATE/real-pc.yml, filled in by app/core/src/card.rs."""
import json, re, sys

HOW_FAR = ("macOS is installed and runs", "The installer started", "It stopped while text was running", "The start menu came, but no further", "The start menu did not come")
RELEASES = {"High Sierra": "10.13", "Mojave": "10.14", "Catalina": "10.15", "Big Sur": "11", "Monterey": "12", "Ventura": "13", "Sonoma": "14", "Sequoia": "15", "Tahoe": "26"}
PARTS = ("Picture", "Sound", "Wi-Fi and Bluetooth", "Internet", "USB sockets", "Sleep", "Apple Account", "Start without the stick")
MUST = ("Maker and model", "Processor", "Graphics", "macOS", "How far it came")
LISTS = ("Works", "Needs a look", "Does not work", "Not tried or not sure")
MAY = LISTS + ("Last on the screen", "Tried so far", "Hackbook")
# What a person can write as long as they like. It is never copied.
FREE = ("Did you change something by hand?", "Answer of hackbook-cli read-start-logs")
LONGEST = 300
PRIVATE = (
    (r"(?:[0-9a-f]{2}[:-]){5}[0-9a-f]{2}", "a network address"),
    (r"[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}", "the number of a drive or a PC"),
    (r"\b(?-i:(?=[A-Z0-9]*[0-9])(?=[A-Z0-9]*[A-Z])[A-Z0-9]{11,})\b", "what looks like a serial number"),
    (r"[/\\](?:users|home)[/\\]", "a folder of a person"),
    (r"\w@\w+\.\w", "an address for mail"),
)


class Wrong(Exception):
    pass


def fields(body):
    """The answers in the text that GitHub makes of a form: a heading, an empty line, and the answer."""
    found, name = {}, None
    known = {*MUST, *MAY, *FREE}
    for line in body.replace("\r\n", "\n").split("\n"):
        heading = line[4:].strip() if line.startswith("### ") else None
        # What was typed into a long field can have headings too.
        if heading and (heading in known or name not in FREE):
            if heading not in known:
                raise Wrong(f"the form has no field {heading[:40]!r}")
            if heading in found:
                raise Wrong(f"{heading!r} is there twice")
            name, found[heading] = heading, []
        elif name:
            found[name].append(line)
        elif line.strip():
            raise Wrong("it does not follow the form")
    texts = {name: "\n".join(lines).strip() for name, lines in found.items() if name not in FREE}
    return {name: "" if text == "_No response_" else text for name, text in texts.items()}


def macos(text):
    """"Sequoia 15.8.4". The name and the number have to belong together."""
    match = re.fullmatch(r"(?:macOS )?([A-Z][a-z]+(?: [A-Z][a-z]+)?)(?: (\d+(?:\.\d+){0,2}))?", text)
    if not match or match[1] not in RELEASES:
        raise Wrong(f"{text[:40]!r} is no macOS that Hackbook makes files for")
    first = RELEASES[match[1]]
    if match[2] and match[2] != first and not match[2].startswith(first + "."):
        raise Wrong(f"{match[1]} is not {match[2]}")
    return f"{match[1]} {match[2] or first}"


def parts(name, text):
    """The parts in a list. After a colon there can be a few words about one of them."""
    known = {part.lower(): part for part in PARTS}
    found = [part.strip() for part in re.split(r"; ", text)] if ":" in text else [part.strip() for part in text.split(",")]
    result = {}
    for one in filter(None, found):
        part, _, words = one.partition(": ")
        if part.lower() not in known:
            raise Wrong(f"{name!r} names {part[:40]!r}, which is no part of the list")
        result[known[part.lower()]] = words.strip()
    return result


def card(issue):
    """One checked card. Raises Wrong with the first thing that is not right."""
    given = fields(issue["body"] or "")
    for name, text in given.items():
        if "\n" in text or len(text) > LONGEST or not text.isprintable():
            raise Wrong(f"{name!r} is not one short line")
        for pattern, what in PRIVATE:
            if re.search(pattern, text, re.I):
                raise Wrong(f"{name!r} has {what} in it. Take it out of the report first")
    for name in MUST:
        if not given.get(name):
            raise Wrong(f"{name!r} is empty")
    if given["How far it came"] not in HOW_FAR:
        raise Wrong(f"{given['How far it came'][:40]!r} is none of the five answers")
    if given.get("Hackbook") and not re.fullmatch(r"\d+\.\d+\.\d+", given["Hackbook"]):
        raise Wrong(f"{given['Hackbook'][:40]!r} is no version of Hackbook")
    lists = {name: parts(name, given.get(name, "")) for name in LISTS}
    twice = [part for part in PARTS if sum(part in found for found in lists.values()) > 1]
    if twice:
        raise Wrong(f"{twice[0]!r} has two answers")
    if lists["Works"] and given["How far it came"] != HOW_FAR[0]:
        raise Wrong("something works, but macOS does not run")
    return {**given, **lists, "macOS": macos(given["macOS"]), "number": int(issue["number"])}


def cell(text):
    """Text of a stranger. Nothing in it can be a link, a picture, a name to call or the end of a cell."""
    # The start of an address is enough for GitHub to make a link of it.
    return re.sub(r"[\\`*_{}\[\]<>|#~!&@]|(?i:h(?=ttps?:)|f(?=tp:)|w(?=ww\.))", lambda sign: f"&#{ord(sign[0])};", text)


def told(found):
    return cell(", ".join(f"{part}: {words}" if words else part for part, words in found.items()))


def table(cards):
    lines = ["| PC | Processor | Graphics | macOS | How far it came | Works | Does not work, or needs a look | Not tried or not sure | Hackbook | Report |", "|" + " --- |" * 10]
    for one in sorted(cards, key=lambda one: (one["Maker and model"].lower(), one["number"])):
        stopped = [f"Last on the screen: {one['Last on the screen']}"] if one.get("Last on the screen") else []
        trouble = "; ".join(filter(None, [told(one["Does not work"]), told(one["Needs a look"]), *map(cell, stopped)]))
        row = [cell(one["Maker and model"]), cell(one["Processor"]), cell(one["Graphics"]), one["macOS"], one["How far it came"], told(one["Works"]), trouble, told(one["Not tried or not sure"]), one.get("Hackbook", ""), f"#{one['number']}"]
        lines.append("| " + " | ".join(row) + " |")
    count = lambda sentence: sum(one["How far it came"] == sentence for one in cards)
    lines += ["", f"Reports: {len(cards)}. People sent them in. Nobody has checked them, and they don't say how often it works."]
    lines += [f"- {sentence}: {count(sentence)}" for sentence in HOW_FAR]
    return "\n".join(lines) + "\n"


def main():
    try:
        issues = json.load(sys.stdin)
        if not isinstance(issues, list) or not all(isinstance(one, dict) and {"number", "body"} <= one.keys() for one in issues):
            raise ValueError
    except ValueError:
        sys.exit("This is not what `gh issue list --json number,body` prints.")
    cards = []
    for issue in issues:
        try:
            cards.append(card(issue))
        except Wrong as why:
            print(f"#{issue['number']} is not in the table: {why}.", file=sys.stderr)
    print(table(cards), end="")


if __name__ == "__main__":
    main()
