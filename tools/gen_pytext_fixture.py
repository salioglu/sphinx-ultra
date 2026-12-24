#!/usr/bin/env python3
"""Generate tests/fixtures/pytext_units.json from CPython 3.12.2 and MarkupSafe 3.0.3.

Regenerate with the locked core oracle profile:

    PYTHONNOUSERSITE=1 uv run --locked --python 3.12 \
        --project tools/oracle_profiles/core \
        python tools/gen_pytext_fixture.py [--check]

`--check` writes nothing and exits 1 when the committed fixture is not what
this generates.

src/html/pytext.rs ports the Python text functions Sphinx's HTML builder and
its templates go through; this generator records what each returns, row by
row. The fixture's sections:

- `markupsafe_escape`: `str(markupsafe.escape(in))`.
- `html_escape_quote`: `html.escape(in, quote=True)`.
- `striptags`: `markupsafe.Markup(in).striptags()`.
- `html_unescape`: `html.unescape(in)`.
- `values`: `str()`, `repr()` and `bool()` of a value, which `value` holds as
  PY-JSON: `null`, `true`, `false`, a string and an integer stand for
  themselves and an array for a `list`; a tuple, a dict (its items in order)
  and a float are `{"__py__": "tuple", "items": [...]}`,
  `{"__py__": "dict", "items": [[key, value], ...]}` and
  `{"__py__": "float", "repr": "..."}`, and an integer outside the 64-bit
  signed range is `{"__py__": "int", "digits": "..."}`.
- `json_dumps`: `json.dumps(value)` of a value in PY-JSON.

Two kinds of input are refused, because the port knowingly differs there: a
decimal character reference of more than 4,300 digits, for which CPython's
`int()` raises `ValueError`, and a character of the categories Cf, Co or Cn,
which `py_repr_str` (src/utils.rs) does not escape.

Rows are only appended.
"""

import argparse
import html
import json
import re
import sys
import unicodedata
from importlib.metadata import version
from pathlib import Path

from markupsafe import Markup, escape

from gen_pyformat_fixture import check_inputs, dump

EXPECTED_PYTHON = "3.12.2"
EXPECTED_MARKUPSAFE = "3.0.3"
EXPECTED_UNIDATA = "15.0.0"
assert sys.version.split()[0] == EXPECTED_PYTHON, sys.version
assert version("markupsafe") == EXPECTED_MARKUPSAFE, version("markupsafe")
assert unicodedata.unidata_version == EXPECTED_UNIDATA, unicodedata.unidata_version

FIXTURE_PATH = Path(__file__).resolve().parent.parent / "tests" / "fixtures" / "pytext_units.json"

MARKUPSAFE_ESCAPE = [
    "", "plain", "&<>'\"", "&amp;", "a < b && c > d", "caf\u00e9 \u2603 \U0001f600", "it's \"x\"",
]

HTML_ESCAPE_QUOTE = ["", "plain", "&<>'\"", "&amp;", "a < b && c > d", "caf\u00e9", "it's \"x\""]

STRIPTAGS = [
    "", "Main &raquo;\t<em>About</em>", "a<!-- <b> -->c", "a<!-- b", "x < y > z", "a<b", "&lt;b&gt;",
    "a&nbsp;b", "a\u00a0b", "a\x1cb\x1fc", "  lead <i>and</i>\n trail  ", "<p>one</p><p>two</p>",
    "a<!---->b", "a<!-->b-->c", "a<b>c<!-- d -->e</b>f",
    "1 &lt; 2 <span class=\"x\">&amp;&amp;</span> 3 &gt; 2", "<a href=\"x>y\">t</a>", "&amp;lt;",
    "a > b < c", "\u2028x\u2029y", "a\x0bb\x0cc\x85d",
]

HTML_UNESCAPE = [
    "", "plain", "&amp;", "&amp", "&ampx", "&notit;", "&notin;", "&not", "&#x41;", "&#X41;", "&#65;",
    "&#65", "&#0;", "&#x80;", "&#x81;", "&#x9f;", "&#xD800;", "&#x110000;", "&#1;", "&#xFFFE;",
    "&#x10FFFF;", "&#xFDD0;", "&unknown;", "&", "& ", "&;", "&#;", "&#x;", "&#xg;", "&lt", "&ltx",
    "&lt;x", "&NotEqualTilde;", "&#99999999999999999999;", "&#x" + "f" * 40 + ";", "&AMP;", "&AMP",
    "&Amp;", "&a" + "b" * 31 + ";", "&a" + "b" * 32 + ";", "&gt;&gt", "&#38;amp;", "&apos;&quot;",
    "&#x0D;", "&#13;", "&#128;", "&#xa0;", "&nbsp", "&ThickSpace;", "&fjlig;", "&#0065;", "&#x00041;",
    "x&copy;y&copyz", "&#9;&#10;",
    # A prefix that ends inside a multi-byte character of the port's UTF-8.
    "&not\u00e9;",
]

VALUES = [
    None, True, False, 0, 1, -7, 2**63 - 1, 0.0, -0.0, 1.0, 0.1, 1e16, 1e-05, 1.5e300, float("inf"),
    float("-inf"), float("nan"), "", "a", "it's", 'say "hi"', "both ' and \"", "tab\tnl\n", "caf\u00e9",
    "\x7f\u00a0\u2028", [], [1], [1, "a", None, True, 1.0], (), (1,), ("a",), (1, 2), {}, {"k": "v"},
    {"b": 1, "a": 2}, {"k": "it's"}, [[], (), {}], {"t": (1,), "l": ["x"], "d": {"n": None}},
    ["2012, A", "2013, B"], ("2012, A", "2013, B"), [0.1, 1e16], {"": ""}, -(2**63),
    # Integers outside the 64-bit signed range.
    2**63, -(2**63) - 1, [2**63], (123456789012345678901234567890,), {"n": -(2**63) - 1},
]

# Further values of the section `json_dumps`, after `VALUES`.
JSON_VALUES = [
    # strings: what ensure_ascii escapes and what it leaves
    "plain ascii ~ !", "quote \" backslash \\ slash /", "\b\f\n\r\t", "\x00\x01\x1f", "\x7f", "\x80\u00a0\u00e9\u00ff",
    "\u2028\u2029", "\ufffd", "\U0001f600", "a\U00020000b", "</script><!-- & ' >", "caf\u00e9 \u2603",
    # numbers
    0, -1, 10**18, 2**63, -(2**63) - 1, 10**40, 0.0, -0.0, 1.5, 0.1, 1e16, 1e-05, 1.5e300, 123456789.12345679, 5e-324,
    1.7976931348623157e308, float("inf"), float("-inf"), float("nan"), True, False, None,
    # containers
    [], {}, (), [[]], [{}], {"a": []}, [1, 2, 3], (1, "a", None), {"a": 1, "b": [True, False, None]},
    {"b": 1, "a": 2}, {"": ""}, {"k": {"k": {"k": "v"}}}, {"tex": {"inlineMath": [["$", "$"], ["\\(", "\\)"]]}},
    {"loader": {"load": ["[tex]/ams"]}, "tex": {"packages": {"[+]": ["ams"]}, "tags": "ams"}},
    {"\u00e9": "\u00e9", "k\"q": "v\\w"}, {"n": 2**70, "t": (1.0, -0.0), "f": [float("inf"), float("nan")]},
    [0.1, [0.2, (0.3,)]], {"a": {"b": 1}, "c": [{"d": 2}, {"e": 3}]},
]


def text_rows(inputs, call):
    rows = []
    for text in inputs:
        check_inputs(text)
        if re.search(r"&#[0-9]{4301}", text):
            raise SystemExit("a decimal reference of more than 4,300 digits: CPython raises ValueError")
        rows.append({"in": text, "out": call(text)})
    return rows


def py_json(value):
    if type(value) is int and not -(2**63) <= value < 2**63:
        return {"__py__": "int", "digits": str(value)}
    if value is None or isinstance(value, (bool, int)):
        return value
    if isinstance(value, str):
        check_inputs(value)
        return value
    if isinstance(value, float):
        return {"__py__": "float", "repr": repr(value)}
    if isinstance(value, list):
        return [py_json(item) for item in value]
    if isinstance(value, tuple):
        return {"__py__": "tuple", "items": [py_json(item) for item in value]}
    if isinstance(value, dict):
        return {"__py__": "dict", "items": [[py_json(key), py_json(item)] for key, item in value.items()]}
    raise SystemExit(f"{value!r} has no PY-JSON form")


def generated():
    """The fixture and the bytes of its file."""
    fixture = {
        "header": {
            "generator": "tools/gen_pytext_fixture.py",
            "python": EXPECTED_PYTHON,
            "markupsafe": EXPECTED_MARKUPSAFE,
            "unidata": EXPECTED_UNIDATA,
        },
        "markupsafe_escape": text_rows(MARKUPSAFE_ESCAPE, lambda text: str(escape(text))),
        "html_escape_quote": text_rows(HTML_ESCAPE_QUOTE, lambda text: html.escape(text, quote=True)),
        "striptags": text_rows(STRIPTAGS, lambda text: Markup(text).striptags()),
        "html_unescape": text_rows(HTML_UNESCAPE, html.unescape),
        "values": [
            {"value": py_json(value), "str": str(value), "repr": repr(value), "truthy": bool(value)}
            for value in VALUES
        ],
        "json_dumps": [
            {"value": py_json(value), "json": json.dumps(value)} for value in VALUES + JSON_VALUES
        ],
    }
    return fixture, (dump(fixture) + "\n").encode("utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="write nothing; exit 1 on any difference")
    args = parser.parse_args()

    fixture, want = generated()
    if args.check:
        # A Windows checkout may hold CRLF line ends.
        if not FIXTURE_PATH.is_file() or FIXTURE_PATH.read_bytes().replace(b"\r\n", b"\n") != want:
            print(f"differs: {FIXTURE_PATH}", file=sys.stderr)
            return 1
        return 0

    FIXTURE_PATH.write_bytes(want)
    counts = ", ".join(f"{len(rows)} {name}" for name, rows in fixture.items() if name != "header")
    print(f"wrote {FIXTURE_PATH}: {counts} rows")
    return 0


if __name__ == "__main__":
    sys.exit(main())
