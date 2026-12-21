#!/usr/bin/env python3
"""Generate tests/fixtures/html_config_units.json with Sphinx 9.1.0 and CPython 3.12.2.

Regenerate with the locked core oracle profile:

    PYTHONNOUSERSITE=1 uv run --locked --python 3.12 \
        --project tools/oracle_profiles/core \
        python tools/gen_html_config_fixture.py --out tests/fixtures/html_config_units.json

`--check <fixture>` in place of `--out <fixture>` writes nothing and exits 1
when the fixture differs.

What Sphinx's HTML builder reads from a configuration, for the unit tests of
the configuration's ports. Values are PY-JSON, the encoding of
tools/gen_pytext_fixture.py. The fixture's sections:

- `header`: the versions, and `local_year`, the year the sections that
  depend on the local time are generated for.
- `literals`: `ast.literal_eval(src)` of a `conf.py` literal `src`.

A section is a function of `SECTIONS`; the fixture holds them in that order.
Sections and rows are only appended.
"""

import argparse
import ast
import json
import sys
from pathlib import Path

import sphinx

from gen_pytext_fixture import py_json

assert sphinx.__version__ == "9.1.0", sphinx.__version__
assert sys.version_info[:3] == (3, 12, 2), sys.version

LOCAL_YEAR = 2030

LITERALS = [
    "{'b': 1, 'a': 2}",
    "{'zeta': 1, 'alpha': {'y': 1, 'x': 2}, 'beta': [3, 2, 1]}",
    "{'a': 1, 'b': 2, 'a': 3}",
    "('2019, First Author', '2020-2021, Second Author')",
    "['2019, First Author', '2020-2021, Second Author']",
    "('only',)", "('grouped')", "()", "[]", "{}",
    "[(None, {'body': 'var x = 1;'}), ('a.js', {'defer': 'defer', 'async': None})]",
    "[('print.css', {'media': 'print', 'priority': 100}), 'site.css']",
    "{'flag': True, 'off': False, 'none': None, 'n': 3, 'neg': -7, 'f': 1.5, 'e': 1e16, 'small': 0.00001}",
    "{'nosidebar': True, 'page_width': '940px', 'sidebar_width': 220}",
    "{'**': ['about.html', 'navigation.html'], 'index': []}",
    "{'tex': {'macros': {'RR': 'R'}}, 'b': [1, 2.5, True, None]}",
    "'2001-%Y, The Authors'", "'a' 'b'",
    "{'k': ('t', ['l', ('n',)])}",
    "[\n    'x',\n    'y',\n]",
    "1_000", "-0.0",
]


def header():
    return {"sphinx": "9.1.0", "python": "3.12.2", "local_year": LOCAL_YEAR}


def literals():
    return [{"src": src, "value": py_json(ast.literal_eval(src))} for src in LITERALS]


SECTIONS = [header, literals]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--out", type=Path, help="the fixture to write")
    mode.add_argument("--check", type=Path, help="the fixture to compare; exit 1 on any difference")
    args = parser.parse_args()

    fixture = {section.__name__: section() for section in SECTIONS}
    want = (json.dumps(fixture, indent=1, ensure_ascii=False) + "\n").encode("utf-8")
    if args.check:
        # A Windows checkout may hold CRLF line ends.
        if not args.check.is_file() or args.check.read_bytes().replace(b"\r\n", b"\n") != want:
            print(f"differs: {args.check}", file=sys.stderr)
            return 1
        return 0

    args.out.write_bytes(want)
    counts = ", ".join(f"{len(rows)} {name}" for name, rows in fixture.items() if name != "header")
    print(f"wrote {args.out}: {counts} rows")
    return 0


if __name__ == "__main__":
    sys.exit(main())
