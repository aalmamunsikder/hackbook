#!/usr/bin/env python3
"""Tests of tools/reports.py: python3 app/tests/test_reports.py. Every report here is made up."""
import io, json, sys, unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest import mock

APP = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(APP / "tools"))
import reports  # noqa: E402

RUNS = {"Maker and model": "MSI MAG B460 TOMAHAWK", "Processor": "Intel Core i5-10400", "Graphics": "AMD Radeon RX 6600", "macOS": "Sequoia 15.8.4", "How far it came": "macOS is installed and runs",
        "Works": "Picture, sound, Wi-Fi and Bluetooth, USB sockets, start without the stick", "Needs a look": "Sleep: it wakes up by itself", "Not tried or not sure": "Apple Account", "Hackbook": "1.4.0"}
STOPS = {"Maker and model": "Dell OptiPlex 7050", "Processor": "Intel Core i5-7500", "Graphics": "Intel HD Graphics 630", "macOS": "Ventura 13", "How far it came": "It stopped while text was running",
         "Last on the screen": "Still waiting for root device", "Tried so far": "Another USB socket", "Hackbook": "1.4.0"}


def issue(number, fields, **more):
    """As GitHub writes it, with every field of the form."""
    fields = {**fields, **more}
    names = [*reports.MUST, *reports.MAY, *reports.FREE]
    return {"number": number, "body": "\n\n".join(f"### {name}\n\n{fields.get(name) or '_No response_'}" for name in names)}


def run(issues):
    out, err = io.StringIO(), io.StringIO()
    with mock.patch("sys.stdin", io.StringIO(json.dumps(issues))), redirect_stdout(out), redirect_stderr(err):
        reports.main()
    return out.getvalue(), err.getvalue()


class Reports(unittest.TestCase):
    def test_failures_stand_in_the_same_table(self):
        out, err = run([issue(7, RUNS), issue(9, STOPS)])
        rows = [line for line in out.splitlines() if line.startswith("| ")][2:]
        self.assertEqual((len(rows), err), (2, ""))
        self.assertIn("Dell OptiPlex 7050 | Intel Core i5-7500 | Intel HD Graphics 630 | Ventura 13 | It stopped while text was running |  | Last on the screen: Still waiting for root device |", rows[0])
        self.assertIn("| Picture, Sound, Wi-Fi and Bluetooth, USB sockets, Start without the stick | Sleep: it wakes up by itself | Apple Account | 1.4.0 | #7 |", rows[1])

    def test_only_counts_and_no_percentage(self):
        out, _ = run([issue(1, RUNS), issue(2, RUNS), issue(3, STOPS)])
        self.assertIn("Reports: 3.", out)
        self.assertIn("- macOS is installed and runs: 2\n- The installer started: 0\n- It stopped while text was running: 1\n", out)
        self.assertNotIn("%", out)
        self.assertNotIn("percent", out)

    def test_what_does_not_follow_the_form_is_left_out_with_the_reason(self):
        for fields, more, why in [
            (RUNS, {"How far it came": "It works great"}, "none of the five answers"),
            (RUNS, {"macOS": "Sequoia 14"}, "Sequoia is not 14"),
            (RUNS, {"macOS": "Vista 6"}, "no macOS"),
            (RUNS, {"Processor": ""}, "'Processor' is empty"),
            (RUNS, {"Works": "Everything"}, "no part of the list"),
            (RUNS, {"Does not work": "Sound"}, "two answers"),
            (RUNS, {"Hackbook": "newest"}, "no version of Hackbook"),
            (STOPS, {"Works": "Sound"}, "macOS does not run"),
            (STOPS, {"Last on the screen": "a\nb"}, "not one short line"),
            (STOPS, {"Last on the screen": "x" * 301}, "not one short line"),
            (STOPS, {"Last on the screen": "en0 00:11:22:33:44:55"}, "a network address"),
            (RUNS, {"Maker and model": "MSI C02XK1ABJG5H"}, "a serial number"),
            (RUNS, {"Maker and model": "MSI /Users/jane"}, "a folder of a person"),
        ]:
            out, err = run([issue(5, fields, **more), issue(6, RUNS)])
            self.assertIn(why, err)
            self.assertTrue(err.startswith("#5 is not in the table: "))
            self.assertIn("Reports: 1.", out)
        for body in [None, "", "It works, thanks!", "### Something\n\nelse"]:
            self.assertIn("#5 is not in the table", run([{"number": 5, "body": body}])[1])

    def test_text_of_a_stranger_can_do_nothing(self):
        out, err = run([issue(5, RUNS, **{"Maker and model": "MSI | <img src=x> [a](http://x.com) www.x.com @someone `x`"}), issue(6, RUNS, **{reports.FREE[1]: "### Works\n<script> | x"[8:]})])
        self.assertEqual(err, "")
        for bad in ("<img", "[a]", "@someone", "`", "<script>", "http:", "www."):
            self.assertNotIn(bad, out)
        self.assertEqual({line.count("|") for line in out.splitlines() if line.startswith("|")}, {11})

    def test_a_log_can_have_headings(self):
        body = issue(5, RUNS)["body"].replace(f"### {reports.FREE[1]}\n\n_No response_", f"### {reports.FREE[1]}\n\n```text\n### a line of a log\nC02XK1ABJG5H\n```")
        out, err = run([{"number": 5, "body": body}])
        self.assertEqual((err, "C02XK1" in out), ("", False))

    def test_wrong_input_is_named(self):
        for text in ("", "{}", "[1]", '[{"number": 1}]'):
            with mock.patch("sys.stdin", io.StringIO(text)), self.assertRaises(SystemExit):
                reports.main()

    def test_the_names_are_those_of_the_form(self):
        form = (APP.parent / ".github/ISSUE_TEMPLATE/real-pc.yml").read_text(encoding="utf-8")
        for name in (*reports.MUST, *reports.MAY, *reports.FREE):
            self.assertTrue(f"label: {name}" in form or f'label: "{name}"' in form, name)
        self.assertEqual(form.count("label: "), len(reports.MUST + reports.MAY + reports.FREE))
        for sentence in reports.HOW_FAR:
            self.assertIn(f"**{sentence}**", form)

    def test_the_parts_and_versions_are_those_of_the_app(self):
        source = lambda file: (APP / file).read_text(encoding="utf-8")
        after, area, versions = source("core/src/after.rs"), source("desk/src/installed.rs"), source("core/src/versions.rs")
        for part in reports.PARTS:
            self.assertTrue(f'"{part}"' in after or f'"{part}"' in area, part)
        for name, number in reports.RELEASES.items():
            self.assertTrue(f'"{name}"' in versions and f'"{number}"' in versions, name)


if __name__ == "__main__":
    unittest.main()
