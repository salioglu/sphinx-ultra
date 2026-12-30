#!/usr/bin/env python3
"""Generate tests/fixtures/pygments_differential.json with Pygments 2.21.0 and Sphinx 9.1.0.

    PYTHONNOUSERSITE=1 uv run --locked --python 3.12 \
        --project tools/oracle_profiles/core \
        python tools/gen_pygments_fixture.py

`--check` writes nothing and exits 1 when the committed fixture differs.

The tests of src/highlight/differential.rs compare the port of the highlighter
with three sections:

- `format_cases`: a token stream and formatter arguments, and the HTML the
  formatter of Sphinx's `PygmentsBridge` gives.
- `token_cases`: a text and the options of a ported lexer, the tokens
  `get_tokens` gives, and the numbers of the unique rules that matched
  (tools/pygments_tables.py), by table.
- `bridge_cases`: the arguments of `PygmentsBridge.highlight_block`, and what it
  returned or raised and logged. `plain_html` is the HTML the port gives where
  it differs from Pygments by design (`plain_html` below).

`coverage` names one token case for every unique rule of the four tables.

A call of the committed HTML oracle has the id `<oracle case>#<number of the call
in that case, from 1>` in both sections that hold it. The rows taken from the
probes of the plan have the probe's name of the row. Cases are only appended, and
none is changed.
"""

from __future__ import annotations

import argparse
import ast
import io
import itertools
import json
import multiprocessing
import os
import random
import re
import sys
import tempfile
import unicodedata
from collections import Counter, defaultdict
from collections.abc import Iterable, Iterator
from contextlib import redirect_stderr, redirect_stdout
from dataclasses import dataclass, field, replace
from importlib.metadata import version
from pathlib import Path
from unittest import mock

VERSIONS = {"pygments": "2.21.0", "sphinx": "9.1.0", "python": "3.12.2", "unicode": "15.0.0"}
assert VERSIONS == {
    "pygments": version("pygments"),
    "sphinx": version("sphinx"),
    "python": ".".join(map(str, sys.version_info[:3])),
    "unicode": unicodedata.unidata_version,
}, "not the locked core profile"

import pygments  # noqa: E402
from pygments.lexer import Lexer  # noqa: E402
from pygments.lexers import find_lexer_class_by_name  # noqa: E402
from pygments.lexers.c_cpp import CLexer  # noqa: E402
from pygments.lexers.diff import DiffLexer  # noqa: E402
from pygments.lexers.markup import RstLexer  # noqa: E402
from pygments.lexers.python import (  # noqa: E402
    PythonConsoleLexer,
    PythonLexer,
    PythonTracebackLexer,
)
from pygments.lexers.ruby import RubyLexer  # noqa: E402
from pygments.lexers.special import TextLexer  # noqa: E402
from pygments.token import Error, Name, Text, Token, _TokenType  # noqa: E402
from pygments.util import ClassNotFound, get_bool_opt, get_list_opt  # noqa: E402
from sphinx import highlighting  # noqa: E402
from sphinx.highlighting import PygmentsBridge  # noqa: E402

from pygments_tables import TABLES, EndlessLoop, instrument, unique_rules  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
FIXTURE_PATH = ROOT / "tests" / "fixtures" / "pygments_differential.json"
ORACLE = ROOT / "tests" / "fixtures" / "html_oracle" / "core"
SITE_PACKAGES = Path(pygments.__file__).resolve().parents[1]
# The packages whose files give the source windows: both BSD-2-Clause.
WINDOW_PACKAGES = ("pygments", "sphinx")
WINDOW_LENGTH = 400
STYLE = "alabaster.support.Alabaster"

LEXERS = {
    "text": TextLexer,
    "python": PythonLexer,
    "pycon": PythonConsoleLexer,
    "pytb": PythonTracebackLexer,
    "c": CLexer,
}
# The lexer whose cases must match every rule of a table.
LEXER_OF_TABLE = {"python": "python", "pycon-base": "pycon", "pytb": "pytb", "c": "c"}
# The language names of the oracle's calls the port was planned with.
PLANNED_LANGUAGES = {
    "default", "python", "python3", "py", "py3", "pycon", "pycon3", "pytb", "c", "text", "none",
    "ruby",
}

TokenStream = list[tuple[_TokenType, str]]


# --- format_cases -----------------------------------------------------------------------------

FORMAT_SOURCES = [
    ("python-def", PythonLexer, "def f(a):\n    return a + 1\n"),
    ("python-docstring", PythonLexer, 'x = """a\nb\nc"""\n'),
    ("python-decorated-class", PythonLexer, "@cached\nclass A(B): pass  # <&>\n"),
    ("python-fstring", PythonLexer, "s = f'{x!r:>4}' % 0x1F\n"),
    ("c-include", CLexer, "#include <a.h>\nint n = 0;\n"),
    ("c-function", CLexer, "static int f(char *s)\n{\n    return s[0];\n}\n"),
    ("c-string", CLexer, 'char *s = "a\\n<b>";\n'),
    ("c-comment", CLexer, "/* a\n * b\n */\nx >>= 1;\n"),
    ("pycon-session", PythonConsoleLexer, ">>> x = 1\n>>> x\n1\n"),
    ("pycon-continuation", PythonConsoleLexer, ">>> def f():\n...     pass\n...\n"),
    (
        "pycon-traceback",
        PythonConsoleLexer,
        ">>> 1 / 0\nTraceback (most recent call last):\n"
        '  File "<stdin>", line 1, in <module>\nZeroDivisionError: division by zero\n',
    ),
    ("pycon-output", PythonConsoleLexer, ">>> print('<&>')\n<&>\n\ntext\n"),
    # Three lexers the port does not have, for the classes its own never give.
    ("ruby", RubyLexer, "puts 1\n"),
    ("diff", DiffLexer, "--- a\n+++ b\n@@ -1 +1 @@\n-x\n+y\n"),
    ("rst", RstLexer, "Title\n=====\n\n*a* **b** ``c`` `d`_\n"),
]
FORMAT_STREAMS: list[tuple[str, TokenStream]] = [
    ("no-token", []),
    ("one-newline", [(Text, "\n")]),
    ("token-over-three-lines", [(Token.Comment.Multiline, "/* a\nb\nc */"), (Text, "\n")]),
    ("adjacent-tokens-of-one-class", [(Name, "a"), (Name, "b"), (Error, "$"), (Text, "\n")]),
    ("one-class-across-a-line-end", [(Name, "a\n"), (Name, "b"), (Text, "\n")]),
    ("tokens-without-a-class", [(Token, "a"), (Text, " b"), (Name, "c"), (Token, "\n")]),
    ("empty-values", [(Name, ""), (Name, "a"), (Error, ""), (Text, "\n")]),
    ("no-line-end", [(Name, "a"), (Text, "\n"), (Name, "b")]),
    ("other-code", [(Token.Other.Code, "x = 1"), (Text, "\n"), (Token.Other.Traceback, "y\n")]),
    ("name-other-x", [(Token.Name.Other.X, "x"), (Token.Name.Other.X.Y, "y"), (Text, "\n")]),
    ("escapes", [(Token.String, "&<>\"'"), (Text, " &amp; <b>\n")]),
    ("line-breaks-of-python", [(Name, "a\u2028b\x85c\x0cd\x1ce"), (Text, "\u2028\n\x85\n")]),
]
START_45_DIGITS = 123456789012345678901234567890123456789012345
ABSENT = None
IN_RANGE = "in range"
FORMAT_ARGUMENTS: dict[str, list] = {
    "linenos": [False, "inline", "table", True],
    "linenostart": [ABSENT, 1, 0, -3, 98, 99999999999999999999, START_45_DIGITS],
    "hl_lines": [ABSENT, [], IN_RANGE, [0, -1, 9, 1]],
    "nowrap": [False, True],
}
FORMAT_ROWS_PER_STREAM = 3

SRC = "def f(a):\n    return a + 1\n\nx = f(2)\n"
# The rows of section C of the plan's probe `p3_bridge.py`: name, source, language, arguments.
FORMATTER_PROBE = [
    ("plain", SRC, "python", {}),
    ("linenos='inline'", SRC, "python", {"linenos": "inline"}),
    ("linenos='table'", SRC, "python", {"linenos": "table"}),
    ("linenos=True (html_codeblock_linenos_style = '')", SRC, "python", {"linenos": True}),
    ("linenos=False with linenostart", SRC, "python", {"linenos": False, "linenostart": 5}),
    ("inline, linenostart=98 (the width grows)", SRC, "python", {"linenos": "inline", "linenostart": 98}),
    ("inline, linenostart=0", SRC, "python", {"linenos": "inline", "linenostart": 0}),
    ("inline, linenostart=-3 (abs)", SRC, "python", {"linenos": "inline", "linenostart": -3}),
    ("table, linenostart=99999999999999999999", "a\nb\n", "python", {"linenos": "table", "linenostart": 99999999999999999999}),
    ("inline, linenostart=99999999999999999999", "a\nb\n", "python", {"linenos": "inline", "linenostart": 99999999999999999999}),
    ("hl_lines in range", SRC, "python", {"hl_lines": [2, 4]}),
    ("hl_lines out of range and 0 and negative", SRC, "python", {"hl_lines": [0, -1, 9, 1]}),
    ("hl_lines=[] ", SRC, "python", {"hl_lines": []}),
    ("hl_lines with inline numbers and linenostart=9 (hl counts emitted lines)", SRC, "python", {"linenos": "inline", "hl_lines": [1, 3], "linenostart": 9}),
    ("hl_lines with the table", SRC, "python", {"linenos": "table", "hl_lines": [2], "linenostart": 9}),
    ("nowrap", "x = 1", "python", {"nowrap": True}),
    ("nowrap with two lines", "x\ny", "python", {"nowrap": True}),
    ("empty source", "", "python", {}),
    ("empty source, inline numbers", "", "python", {"linenos": "inline"}),
    ("empty source, table", "", "python", {"linenos": "table"}),
    ("only newlines under python (stripnl=False)", "\n\n", "python", {}),
    ("only newlines under text (stripnl=True)", "\n\n", "text", {}),
    ("a token over several lines (docstring), hl line 2", 'x = """a\nb\nc"""\n', "python", {"hl_lines": [2]}),
    ("escapes", "a < b & c > \"d\" 'e'", "python", {}),
    ("adjacent tokens of one class merge (>> then >)", "a >>> b", "c", {}),
    ("CR LF and a lone CR", "a\r\nb\rc", "python", {}),
    ("a BOM first", "\ufeffx = 1", "python", {}),
    ("a tab stays (tabsize=0)", "if x:\n\treturn", "python", {}),
    ("a form feed and U+001C in the source", "a\x0cb\x1cc", "python", {}),
    ("non-ASCII identifiers and U+00B2", "\u00e9t\u00e9 = x\u00b2", "python", {}),
    ("text: leading and trailing blank lines go, inner stay", "\n\n a\n\n b \n\n\n", "text", {}),
    ("none: they stay", "\n\n a\n\n b \n\n\n", "none", {}),
    ("text with inline numbers after the strip", "\n\na\nb\n\n", "text", {"linenos": "inline"}),
]


def named(tokens: Iterable[tuple[_TokenType, str]]) -> list[list[str]]:
    return [[str(token_type), value] for token_type, value in tokens]


def argument_keys(arguments: dict) -> dict:
    """The fixture's four keys for the formatter arguments of one call."""
    linenostart = arguments.get("linenostart")
    return {
        "linenos": arguments.get("linenos", False),
        "hl_lines": arguments.get("hl_lines"),
        "linenostart": None if linenostart is None else str(linenostart),
        "nowrap": arguments.get("nowrap", False),
    }


def format_case(case_id: str, tokens: TokenStream, arguments: dict) -> dict:
    out = io.StringIO()
    PygmentsBridge("html", STYLE).get_formatter(**arguments).format(iter(tokens), out)
    return {
        "id": case_id,
        "tokens": named(tokens),
        **argument_keys(arguments),
        "html": out.getvalue(),
    }


def pairwise(parameters: dict[str, list]) -> list[dict]:
    """Rows that hold every pair of values of two parameters, chosen greedily."""
    rows = list(itertools.product(*(range(len(values)) for values in parameters.values())))
    pairs = {row: set(itertools.combinations(enumerate(row), 2)) for row in rows}
    missing = set().union(*pairs.values())
    chosen = []
    while missing:
        best = max(rows, key=lambda row: len(pairs[row] & missing))
        missing -= pairs[best]
        chosen.append(
            {name: values[index] for (name, values), index in zip(parameters.items(), best)}
        )
    return chosen


def format_cases() -> list[dict]:
    streams = [(name, list(lexer().get_tokens(text))) for name, lexer, text in FORMAT_SOURCES]
    streams += FORMAT_STREAMS
    rows = pairwise(FORMAT_ARGUMENTS)
    cases = []
    for number, (name, tokens) in enumerate(streams):
        cases.append(format_case(f"format:{name}", tokens, {}))
        in_range = [min(2, "".join(value for _type, value in tokens).count("\n") or 1)]
        for offset in range(FORMAT_ROWS_PER_STREAM):
            row = rows[(number * FORMAT_ROWS_PER_STREAM + offset) % len(rows)]
            arguments = {key: value for key, value in row.items() if value is not ABSENT}
            if arguments.get("hl_lines") == IN_RANGE:
                arguments["hl_lines"] = in_range
            spelled = ", ".join(f"{key}={value!r}" for key, value in arguments.items())
            cases.append(format_case(f"format:{name}, {spelled}", tokens, arguments))
    two_lines = [(Name, "a"), (Text, "\n"), (Name, "b"), (Text, "\n")]
    arguments = {"linenos": "inline", "linenostart": START_45_DIGITS}
    cases.append(format_case("format:start-45-digits", two_lines, arguments))

    bridge = PygmentsBridge("html", STYLE)
    for name, source, lang, arguments in FORMATTER_PROBE:
        tokens = list(bridge.get_lexer(source, lang, force=True).get_tokens(source))
        case = format_case(name, tokens, arguments)
        assert case["html"] == bridge.highlight_block(source, lang, force=True, **arguments), name
        cases.append(case)
    return cases


# --- token_cases: the sources written by hand -------------------------------------------------

# One snippet for each rule that no window of the two packages matches, by the rule's number.
PYTHON_SNIPPETS = {
    3: "#!/usr/bin/env python3\n#! a comment\n",
    12: "lazy from typing import Any\nlazy \\\n  from .a import b\n",
    13: "lazy import json as j\nlazy = 1\n",
    32: 'b"""a\\x00 "b" {c} %d\n""" + B"""\\N{DASH}"""\n',
    38: "x = 1e10 + 1_0E-5j + 2e+3\n",
    39: "x = 0o17 + 0O_7 + 0o8\n",
    40: "x = 0b1_01 + 0B1 + 0b2\n",
    91: "import a.b as c , d,e\n",
}

TRACEBACKS = {
    "chained": (
        "Traceback (most recent call last):\n"
        '  File "<stdin>", line 2, in <module>\n'
        "    {}['k']\n"
        "    ~~^^^^^\n"
        "KeyError: 'k'\n"
        "\n"
        "The above exception was the direct cause of the following exception:\n"
        "\n"
        "Traceback (most recent call last):\n"
        '  File "<stdin>", line 4, in <module>\n'
        "    raise ValueError('bad value: %r' % error) from error\n"
        "ValueError: bad value: KeyError('k')\n"
    ),
    "while-handling": (
        "Traceback (most recent call last):\n"
        '  File "/srv/caf\u00e9.py", line 10, in f\n'
        "    int('x')\n"
        "ValueError: invalid literal for int() with base 10: 'x'\n"
        "\n"
        "During handling of the above exception, another exception occurred:\n"
        "\n"
        "Traceback (most recent call last):\n"
        '  File "/srv/caf\u00e9.py", line 12, in f\n'
        "    [][1]\n"
        "    ~~^^^\n"
        "IndexError: list index out of range\n"
    ),
    "syntax-error": (
        "Traceback (most recent call last):\n"
        '  File "<stdin>", line 1, in <module>\n'
        '  File "mod.py", line 1\n'
        "    def f(:\n"
        "          ^\n"
        "SyntaxError: invalid syntax\n"
    ),
    "starts-at-a-file-line": (
        '  File "<stdin>", line 1\n'
        "    1 +\n"
        "       ^\n"
        "SyntaxError: invalid syntax\n"
    ),
    "keyboard-interrupt": (
        "^CTraceback (most recent call last):\n"
        '  File "<stdin>", line 1, in <module>\n'
        "    time.sleep(10)\n"
        "KeyboardInterrupt\n"
    ),
    "elided": "Traceback (most recent call last):\n  ...\nmod.MyError\n",
    "between-other-lines": (
        "not a traceback\n"
        "\n"
        "Traceback (most recent call last):\n"
        "    ...\n"
        "mod.MyError:\n"
        "Aborted!\n"
    ),
}
SESSIONS = {
    **{
        f"{name}-in-a-session": f">>> run()\n{traceback}>>> x = 1\n>>> x\n1\n"
        for name, traceback in TRACEBACKS.items()
    },
    "prompts": (
        ">>> def f(a):\n"
        "...     return a\n"
        "...\n"
        ">>> f('\u00e9')\n"
        "'\u00e9'\n"
        ">>>\n"
        ">>> import os\n"
        ">>>no space\n"
        "output\n"
    ),
    "interrupted": ">>> while True: pass\n... \n^C\nKeyboardInterrupt\n>>> ",
    "a-string-over-two-prompts": ">>> s = '''a\n... b'''\n>>> s\n'a\\nb'\n",
}

# One construct for each rule of `CLexer`, by the rule's number.
C_SNIPPETS: dict[int, str] = {
    0: "int a[2]; [[nodiscard]] int b;",
    1: "_Noreturn void die(void); _Alignas(8) char buf[2];",
    2: "struct point { int x; int y; }; union u;",
    3: "switch (n) { case 1: break; }",
    4: "return sizeof n; goto end;",
    5: "inline restrict thread naked;",
    6: "__m128i v; __m64 w;",
    7: "__declspec(dllexport) int q; __asm nop;",
    8: "_Bool flag = 1; _Atomic int at; _Decimal128 d;",
    9: "__int64 wide; __wchar_t c;",
    10: "unsigned long n; void *p;",
    11: 'char *s = L"wide" u8"u8" "plain";',
    12: "char c = '\\'', d = L'x', e = '\\x7f', o = '\\012';",
    13: "double d = 0x1.8p3 + 0X.8P-1L;",
    14: "float f = .5e-3f + 1e10L + -1.5E+2;",
    15: "float f = 1'000.5f + 5. + 10L;",
    16: "n = 0xFFul + -0xdead'beef;",
    17: "n = 0b1010u + 0B1;",
    18: "n = 0777 + -0'17;",
    19: "n = 1'000'000LLu + 10uz - 0;",
    20: "n = ~a ^ b % c ? d : -e;",
    21: "a[0] = f(b, c.d);",
    22: "p = NULL; ok = true;",
    23: "caf\u00e9 = \\u00e9x + $dollar + \\U0001F600x;",
    24: "#if 0\nnever\n#endif\na;",
    25: "#define N 1\na;",
    26: "  /* c */ #if 0\nnever\n  #endif\na;",
    27: "  /* c */ #define N 2\na;",
    28: "start:\n  retry : n++;\npublic:\n  a::b;",
    29: "a;\n\nb;",
    30: "a  =\tb;",
    31: "a = \\\n  b;",
    32: "a; // one \\\n   two\nb;",
    33: "a; /* b * / c **/ d; /***/ /**/ /\\\n* e *\\\n/ f;",
    34: "a; /*/ never closed\nb;",
    35: "static int /* ret */ main /* name */ (int argc, char **argv) /* pre */ // x\n const\n{\n}",
    36: "void * /* c */ alloc(size_t n) ;",
    37: "a = 1;",
    38: "} a;",
    39: "a = 1; b = { 2",
    40: "void f(void) { a; }",
    41: "void f(void) { { a; } b; }",
    42: "void f(void) { a } int b;",
    43: 's = "a" + b;',
    44: 's = "\\n\\x41\\101\\u00e9\\U0001F600";',
    45: 's = "text // no comment";',
    46: 's = "a \\\nb";',
    47: 's = "stray \\q";',
    48: "#include <a.h> /* two\nlines */\na;",
    49: '#include "x.h" // single\n# /* c */ include <y.h>\na;',
    50: "#pragma once\na;",
    51: "#define N /* a\nb */ 1\na;",
    52: "#define N 1 // c\na;",
    53: "#define HALF(n) n / 2\na;",
    54: "#define MAX(a, b) \\\n  ((a) > (b) ? (a) : (b))\na;",
    55: "#undef N\n#\na;",
    56: "#if 0\n#if 1\nnested\n#endif\nnever\n#endif\na;",
    57: "#if 0\nnever\n#else\nalways\n#endif\na;",
    58: "#if 0\nnever\n  #endif /* 0 \\\n#endif\na;",
    59: "#if 0\n  never 'x \\\n#endif \\\ncompiled\n#endif\na;",
    60: "struct /* c */ named { int a; }; struct [[a]] b;",
    61: "typedef vector<struct >v;",
    62: "struct { int a; } v;",
    63: "switch (n) { case 'c': case 2 ... 3: ; }",
    64: "switch (n) { case RED: ; case A::B: ; }",
    65: "int a [[x]] = 1;",
    66: "[[gnu::always_inline, maybe_unused]] int two(void) { }",
    67: '[[deprecated("no")]] int f;',
    68: "[[gnu::unused]] int f;",
    69: "[[a, b, \\\n c]] int f;",
    70: "[[a(1.5, 0x1p3)]] int f;",
    71: "[[a((1 + 2), \"s\", 'c')]] int f;",
}

TEXTS = {
    "empty": "",
    "one-line": "one line",
    "blank-lines-at-both-ends": "\n\n  a\n\n b \n\n\n",
    "cr-lf": "a\r\nb\r\n\rc",
    "a-bom": "\ufeffa\ufeff",
    "a-tab": "\ta\tb\n",
}
# Characters Python's classes hold and Rust's do not, or the reverse.
CODE_POINTS = {
    "python": {
        "u+00b2": "\u00e9t\u00e9 = x\u00b2 + 1\n",
        "u+0301": "x\u0301 = cafe\u0301 + 1\n",
        "u+001f": "a\x1fb = c\x1f+\x1f1\n",
        "u+0663": "x = \u0663 + 1\u0663 + \u0663.5 + a\u0663\n",
    },
    "c": {
        "u+00b2": "\u00e9t\u00e9 = x\u00b2 + 1;\n",
        "u+0301": "x\u0301 = cafe\u0301 + 1;\n",
        "u+001f": "a\x1fb = c\x1f+\x1f1;\n",
        "u+0663": "x = \u0663 + 1\u0663 + \u0663.5 + a\u0663;\n",
        "u+001f-before-gt": "typedef vector<struct /* c */\x1f>v;\n",
    },
}
LEXER_OPTIONS = [{"stripnl": False}, {"stripall": True}, {"ensurenl": False}, {"tabsize": 4}]
OPTION_SOURCES = {"text": "\n \n\ta\tb \n\n", "python": "\n \nif x:\n\treturn\ta # c"}
C_OPTIONS = ["stdlibhighlighting", "c99highlighting", "c11highlighting", "platformhighlighting"]
C_OPTION_SOURCE = "size_t a; uint8_t b; atomic_int c; pid_t d; int e;"


# --- token_cases: the sources cut from Pygments and Sphinx --------------------------------------


def windows(lines: Iterable[str]) -> Iterator[tuple[int, str]]:
    """Cut at line ends into texts of at most `WINDOW_LENGTH` characters, each with its first
    line's number from 1. A longer line is in none."""
    first, text = 1, ""
    for number, line in enumerate(lines, 1):
        if text and len(text) + len(line) > WINDOW_LENGTH:
            yield first, text
            text = ""
        if len(line) > WINDOW_LENGTH:
            continue
        if not text:
            first = number
        text += line
    if text:
        yield first, text


def doctest_sessions(source: str) -> Iterator[tuple[int, str]]:
    """The doctest sessions of the docstrings, each with its first line's number: the lines
    from one with a prompt to the next blank or less indented line."""
    for node in ast.walk(ast.parse(source)):
        if not isinstance(node, ast.Module | ast.ClassDef | ast.FunctionDef | ast.AsyncFunctionDef):
            continue
        docstring = ast.get_docstring(node, clean=False)
        if docstring is None:
            continue
        for found in re.finditer(r"^( *)>>> .*\n(?:\1.*\S.*\n)*", docstring + "\n", re.M):
            start = node.body[0].lineno + docstring.count("\n", 0, found.start())
            lines = [line[len(found[1]) :] for line in found[0].splitlines(keepends=True)]
            for line, text in windows(lines):
                yield start + line - 1, text


@dataclass(frozen=True)
class Candidate:
    lexer: str
    case_id: str
    text: str
    rules: dict[str, list[int]]


def candidates(path: str) -> list[Candidate]:
    """What one file of `SITE_PACKAGES` offers, each with the rules it matches."""
    source = (SITE_PACKAGES / path).read_text(encoding="utf-8")
    texts = [
        ("python", f"python:{path}:{line}", text)
        for line, text in windows(source.splitlines(keepends=True))
    ]
    for line, session in doctest_sessions(source):
        texts.append(("pycon", f"pycon:{path}:{line}", session))
        traceback = re.search(r"^Traceback \(most recent call last\):\n(?:(?!>>>).*\n)*", session, re.M)
        if traceback:
            texts.append(("pytb", f"pytb:{path}:{line}", traceback[0]))
    return [Candidate(lexer, name, text, lex(lexer, text, {})[1]) for lexer, name, text in texts]


def window_files() -> list[str]:
    return sorted(
        path.relative_to(SITE_PACKAGES).as_posix()
        for package in WINDOW_PACKAGES
        for path in (SITE_PACKAGES / package).rglob("*.py")
    )


def lex(name: str, text: str, options: dict) -> tuple[list[list[str]], dict[str, list[int]]]:
    """The tokens of `get_tokens`, and the unique rules that matched by table."""
    lexer = LEXERS[name](**options)
    if name == "text":
        parts = {}
    elif name == "pycon":
        # `PythonConsoleLexer.__init__`: two delegating lexers around three plain ones.
        parts = {
            "pycon-base": lexer.language_lexer.language_lexer,
            "python": lexer.language_lexer.root_lexer,
            "pytb": lexer.root_lexer,
        }
    else:
        parts = {name: lexer}
    for table, part in parts.items():
        assert type(part) is TABLES[table], (table, part)
    hits = {table: instrument(part) for table, part in parts.items()}
    tokens = named(lexer.get_tokens(text))
    return tokens, {table: sorted(rules) for table, rules in hits.items()}


@dataclass
class TokenCases:
    cases: list[dict] = field(default_factory=list)
    # By lexer: the id of the first case that matches a rule, by table and number.
    first: dict[str, dict[tuple[str, int], str]] = field(
        default_factory=lambda: defaultdict(dict)
    )

    def add(self, lexer: str, case_id: str, text: str, options: dict | None = None) -> None:
        options = options or {}
        tokens, rules = lex(lexer, text, options)
        for rule in matched(rules):
            self.first[lexer].setdefault(rule, case_id)
        self.cases.append(
            {
                "id": case_id,
                "lexer": lexer,
                "options": options,
                "text": text,
                "tokens": tokens,
                "rules": rules,
            }
        )

    def unmatched(self, table: str) -> list[int]:
        """The rules of `table` no case of its lexer matches."""
        first = self.first[LEXER_OF_TABLE[table]]
        return [rule for rule in range(len(unique_rules(TABLES[table]))) if (table, rule) not in first]

    def coverage(self) -> dict:
        """Per table the count of its unique rules, and one case for each."""
        for table, cls in TABLES.items():
            patterns = [entry[0] for entry in unique_rules(cls)]
            missing = [f"{rule} {patterns[rule]!r:.100}" for rule in self.unmatched(table)]
            if missing:
                raise SystemExit(f"no token case matches these rules of {table}: {missing}")
        return {
            table: {
                "rules": len(unique_rules(cls)),
                "cases": [
                    self.first[LEXER_OF_TABLE[table]][table, rule]
                    for rule in range(len(unique_rules(cls)))
                ],
            }
            for table, cls in TABLES.items()
        }


def matched(rules: dict[str, list[int]]) -> Iterator[tuple[str, int]]:
    return ((table, rule) for table, numbers in rules.items() for rule in numbers)


def mutated(lexer: str, text: str, number: int) -> str:
    """`text` with one character inserted, drawn from the case's number.

    Drawn again where Pygments never ends: its traceback lexer does not on a `File` line
    with more text after the line number, unless a later line reads as an exception.
    """
    drawn = random.Random(number)
    while True:
        position = drawn.randrange(len(text) + 1)
        mutation = text[:position] + drawn.choice("$?\"'\\\n") + text[position:]
        try:
            lex(lexer, mutation, {})
        except EndlessLoop:
            continue
        return mutation


def token_cases(oracle: list[OracleCall], pool: multiprocessing.pool.Pool) -> TokenCases:
    cases = TokenCases()
    for call in oracle:
        _result, lexer = highlight(call)
        for name, cls in LEXERS.items():
            if type(lexer) is cls:
                cases.add(name, call.case_id, call.source, lexer.options)

    # Every window and every snippet, by lexer, in the order they are added.
    written: dict[str, list[tuple[str, str]]] = {name: [] for name in LEXERS}

    def add(lexer: str, case_id: str, text: str) -> None:
        cases.add(lexer, case_id, text)
        written[lexer].append((case_id, text))

    offered = [found for file in pool.map(candidates, window_files()) for found in file]

    def add_windows(lexer: str) -> None:
        """Each window that matches a rule no earlier case of the lexer does."""
        for found in offered:
            if found.lexer == lexer and any(
                rule not in cases.first[lexer] for rule in matched(found.rules)
            ):
                add(lexer, found.case_id, found.text)

    def add_snippets(lexer: str, snippets: dict[int, str]) -> None:
        for rule, text in snippets.items():
            add(lexer, f"{lexer}:rule-{rule}", text)
            assert rule in cases.cases[-1]["rules"][lexer], (lexer, rule, text)

    add_windows("python")
    unmatched = cases.unmatched("python")
    assert set(unmatched) <= set(PYTHON_SNIPPETS), sorted(set(unmatched) - set(PYTHON_SNIPPETS))
    add_snippets("python", PYTHON_SNIPPETS)
    add_windows("pycon")
    for name, text in SESSIONS.items():
        add("pycon", f"pycon:{name}", text)
    add_windows("pytb")
    for name, text in TRACEBACKS.items():
        add("pytb", f"pytb:{name}", text)
    add_snippets("c", C_SNIPPETS)
    for name, text in TEXTS.items():
        cases.add("text", f"text:{name}", text)
    for lexer, texts in CODE_POINTS.items():
        for name, text in texts.items():
            cases.add(lexer, f"{lexer}:{name}", text)
    for lexer, bases in written.items():
        for number, (case_id, text) in enumerate(bases, 1):
            cases.add(lexer, f"{case_id}:mutated", mutated(lexer, text, number))
    for lexer, text in OPTION_SOURCES.items():
        for options in LEXER_OPTIONS:
            [(option, value)] = options.items()
            cases.add(lexer, f"{lexer}:{option}={value}", text, options)
    for option in C_OPTIONS:
        cases.add("c", f"c:{option}=False", C_OPTION_SOURCE, {option: False})
    return cases


# --- bridge_cases -----------------------------------------------------------------------------


@dataclass(frozen=True)
class Call:
    """The arguments of one `PygmentsBridge.highlight_block`, without its location."""

    case_id: str
    source: str
    lang: str
    opts: dict = field(default_factory=dict)
    force: bool = False
    arguments: dict = field(default_factory=dict)


@dataclass(frozen=True)
class OracleCall(Call):
    """A call the build of an oracle case made, with what it returned and logged."""

    html: str = ""
    warnings: tuple[str, ...] = ()


# The names of section A of the plan's probe `p3_bridge.py`.
LANGUAGES = [
    "default", "python", "py", "py3", "python3", "pycon", "pycon3", "none", "c", "rest", "text",
    "Python", "PYTHON", "C", "None", "NONE", "Default", "TEXT", "pytb", "py3tb", "python-console",
    "sage", "pyi", "ruby", "bash", "guess", "", " python", "python ", "python   ", "nosuchlang",
    "c++", "cpp", "udiff",
]
PROMPT_LANGUAGES = [
    "default", "python", "py", "py3", "python3", "pycon3", "Python", "sage", "none", "text",
]
C_TYPES = "size_t a; uint8_t b; ssize_t c; atomic_int d; int e;"
C_FLAGS_OFF = {
    "stdlibhighlighting": False,
    "c99highlighting": False,
    "platformhighlighting": False,
    "c11highlighting": False,
}
RAISE_ON_ERROR = {"filters": ["raiseonerror"]}
# Its sections A (the rows that are no language name), B and D: name, source, language, options, `force`.
BRIDGE_PROBE = [
    ("force=True, 'python'", "x", "python", {}, True),
    ("'>>>' alone under default", ">>>", "default"),
    ("' >>> x' under default", " >>> x", "default"),
    ("'>>>x' under default", ">>>x", "default"),
    ("guess, a python source with a shebang", "#!/usr/bin/python\nx = 1\n", "guess"),
    ("guess, plain words", "hello world", "guess"),
    ("error under default: silent, plain text", "x = $", "default"),
    ("error under python: warning, force", "x = $", "python"),
    ("error under python with force: no filter, no warning", "x = $", "python", {}, True),
    ("error under c", "int a = 3 @ 4;", "c"),
    ("error under py (the message prints the name as given)", "x = ?", "py"),
    ("error under python3, source with both quotes and a newline", "a = 'q' + \"d\"\n$\n", "python3"),
    ("error under python, source with a tab, a backslash and U+00E9 U+00A0 U+200B U+1F600", "s = '\\\\'\t# \u00e9\u00a0\u200b\U0001F600 $", "python"),
    ("error token is the first of several", "$ ? $", "python"),
    ("error under pycon (console lexer)", ">>> x = $\n", "pycon"),
    ("error under default with a prompt: silent", ">>> x = $\n", "default"),
    ("error under pytb", 'Traceback (most recent call last):\n  File "a", line 1, in <module>\nNo $ here\n', "pytb"),
    ("filters=['raiseonerror'] and force: the second branch (lang = none)", "x = $", "python", RAISE_ON_ERROR, True),
    ("Generic.Error is no Error token: no retry", 'Traceback (most recent call last):\n  File "a", line 1\nValueError: x\n', "pytb"),
    ("error under text cannot happen", "$ ? `", "text"),
    ("unknown name: warning, then TextLexer with stripnl=False", "\n\nx = $\n\n", "nosuchlang"),
    ("unknown name with trailing spaces", "x", "python   "),
    ("known alias of an unported lexer (ruby): no warning", "puts 1", "ruby"),
    ("stripnl=True under python", "\n\nx\n\n", "python", {"stripnl": True}),
    ("stripall under python", "  \n x  \n\n", "python", {"stripall": True}),
    ("ensurenl=False", "x", "python", {"ensurenl": False}),
    ("ensurenl=False, text", "x", "text", {"ensurenl": False}),
    ("tabsize=4", "if x:\n\treturn\ta", "python", {"tabsize": 4}),
    ("tabsize=4 under default", "\tx", "default", {"tabsize": 4}),
    ("c: all four flags off", C_TYPES, "c", C_FLAGS_OFF),
    ("c: defaults", C_TYPES, "c"),
    ("pycon: python3=True", ">>> print 1\n1\n", "pycon", {"python3": True}),
    ("pycon: python3=False (the Python 2 lexers)", ">>> print 1\n1\n", "pycon", {"python3": False}),
    ("an option no lexer reads", "x", "python", {"nosuchoption": 1}),
    ("stripnl as the string 'no'", "\nx\n", "text", {"stripnl": "no"}),
    ("stripnl as the string 'maybe'", "\nx\n", "text", {"stripnl": "maybe"}),
    ("stripnl as a list", "\nx\n", "text", {"stripnl": []}),
    ("tabsize as a string", "\tx", "python", {"tabsize": "8"}),
    ("tabsize as 'x'", "\tx", "python", {"tabsize": "x"}),
    ("tabsize negative", "\tx", "python", {"tabsize": -1}),
    ("filters=['whitespace']", "x y", "python", {"filters": ["whitespace"]}),
    ("filters=['nosuchfilter']", "x y", "python", {"filters": ["nosuchfilter"]}),
    ("filters=['raiseonerror'], no error", "x", "python", RAISE_ON_ERROR),
    ("encoding option", "x", "python", {"encoding": "latin-1"}),
    ("opts under default with a prompt (the console lexer gets them)", ">>> x\n", "default", {"python3": False}),
    ("opts for an unknown name (TextLexer gets them)", "\tx", "nosuchlang", {"tabsize": 4}),
    ("stripnl=True for none (Sphinx passes stripnl twice?)", "\nx\n", "none", {"stripnl": True}),
]
# Its section E, the inline calls: source, language.
INLINE_PROBE = [
    ("  x  ", "python"), ("a  ", "c"), ("x = $", "python"), ("\u00a0x\u00a0", "python"),
    ("\x1cx\x1c", "python"), ("x\ny", "python"), ("", "python"), ("x", "nosuchlang"),
    ("x = $", "default"), ("puts 1", "ruby"), (">>> x", "python"), (">>> x", "pycon"),
]
UNKNOWN_FILTER = {"filters": ["nosuch"]}
REFUSED = {"stripnl": "maybe"}
# The calls of the pre-flight probe `b4_bridge.py`: source, language, options, `force`.
OPTION_PROBE = [
    ("x = $", "python", RAISE_ON_ERROR),
    ("x = $", "python", RAISE_ON_ERROR, True),
    ("x = $", "default", RAISE_ON_ERROR),
    ("x = $", "Python", RAISE_ON_ERROR),
    (">>> x = $", "default", RAISE_ON_ERROR),
    ("x = $", "default", RAISE_ON_ERROR, True),
    *(
        ("x = 1", lang, UNKNOWN_FILTER)
        for lang in (
            "nosuchlang", "guess", "rest", "ruby", "Python", "python", "none", "default", "C", "c",
        )
    ),
    *(("x = 1", lang, REFUSED) for lang in ("nosuchlang", "guess", "rest", "ruby", "Python")),
    ("\n\nx\n\n", "rest"),
    ("\n\nx\n\n", "REST"),
    ("\n\nx\n\n", "Rst"),
    *(
        ("\tx", "python", {"tabsize": value})
        for value in (
            True, 2.7, "1_0", " 4 ", "+3", "-1", "4.0", float("nan"), float("inf"), [], b"4", 10**30,
        )
    ),
    *(
        ("x = 1", "python", {"filters": value})
        for value in (
            "whitespace symbols", "", None, 5, (), ("raiseonerror",), [5], {"raiseonerror": 1},
        )
    ),
    ("x", "python", {5: 1}),
    ("x", "python", {"stripnl": "YES", "stripall": 0, "ensurenl": "No"}),
    ("x", "pycon", {"python3": "maybe", "stripnl": "x"}),
    ("int x", "c", {"stripnl": "x", "c11highlighting": "q", "platformhighlighting": "z"}),
    ("x", "python", {"stripnl": 1.5}),
    ("x", "ruby", REFUSED),
    ("x = 1", "robotframework", {"tabsize": "x"}),
    ("\tx", "robotframework", {"tabsize": 8}),
    ("\tx", "robotframework"),
    ("x = $", "default", {"stripnl": True}),
    ("\n\nx = $\n\n", "default", {"stripnl": True}),
    ("\n\nx = $\n\n", "default", {"stripall": True}),
    ('echo "', "json"),
    ("{a: $}", "json"),
]
ECHO = "\n\n\techo $X\n\n"
OUTER_LINES = "\n\nx = $\n\n"
TOO_WIDE = 2**31
# Rows for what the lists above leave open, in their form: source, language, options, `force`.
BRIDGE_ROWS = [
    # Lexers the port does not have: which lose the newlines at the ends, and whose tab is widened.
    *(
        (ECHO, lang)
        for lang in (
            "bash", "console", "json", "yaml", "rst", "javascript", "toml", "udiff", "ruby",
            "robotframework", "rest", "guess",
        )
    ),
    (ECHO, "php", {"startinline": True}),
    ("x = 1", "bazel"),
    ("x = 1", "starlark"),
    # The warning names the first of two error tokens.
    ("$ ?", "python"),
    # The retry reads the options once more, for the lexer it takes.
    (OUTER_LINES, "Python"),
    (OUTER_LINES, "Python", RAISE_ON_ERROR, True),
    ("\tx = $", "default", {"tabsize": 4}),
    ("x = $", "python", {"filters": "whitespace raiseonerror"}),
    # Which of several refused options Pygments reads first.
    *(
        ("\tx", "python", opts)
        for opts in (
            {"tabsize": "x", "stripnl": "maybe"},
            {"stripall": "x", "stripnl": "y"},
            {"ensurenl": "y", "stripall": "x"},
            {"tabsize": "z", "ensurenl": "y"},
            {"filters": 5, "tabsize": "z"},
            {"tabsize": TOO_WIDE, "filters": ["nosuch"]},
        )
    ),
    *(
        ("int x", "c", opts)
        for opts in (
            {
                "stripnl": "e", "platformhighlighting": "d", "c11highlighting": "c",
                "c99highlighting": "b", "stdlibhighlighting": "a",
            },
            {
                "stripnl": "e", "platformhighlighting": "d", "c11highlighting": "c",
                "c99highlighting": "b",
            },
            {"stripnl": "e", "platformhighlighting": "d", "c11highlighting": "c"},
            {"stripnl": "e", "platformhighlighting": "d"},
        )
    ),
    # Values of the general options.
    ("\nx\n", "text", {"ensurenl": "off", "tabsize": "4", "stripnl": 1}),
    ("\nx\n", "text", {"stripnl": 0}),
    ("\nx\n", "text", {"stripnl": 10**30}),
    ("\nx\n", "text", {"stripnl": "FALSE"}),
    ("\nx\n", "text", {"stripnl": " no"}),
    ("\nx\n", "text", {"stripnl": ""}),
    ("\nx\n", "text", {"stripnl": [[1, {"a": (2,)}], "it's"]}),
    ("\tx", "python", {"stripall": None}),
    *(
        ("\tx", "python", {"tabsize": value})
        for value in (
            None, {}, (), TOO_WIDE, float(TOO_WIDE), str(TOO_WIDE), -TOO_WIDE - 1, -(10**30), -1e300,
        )
    ),
    # A tab size no C `int` holds: raised by the lexing, for every lexer that has the option.
    ("x", "python", {"tabsize": TOO_WIDE}),
    ("x", "python", {"tabsize": TOO_WIDE - 1}),
    *(
        ("\tx", lang, {"tabsize": TOO_WIDE})
        for lang in ("nosuchlang", "ruby", "guess", "Python", "default", "robotframework")
    ),
    # A name that is no string, or that no dict can look up.
    *(
        ("\tx", "python", {"filters": value})
        for value in (
            [None], [True], [("a", 1.5)], [[]], [{}], [("a", [])], ["raiseonerror", "nosuch"],
            "whitespace nosuch", ["RaiseOnError"],
        )
    ),
    ("\tx", "Python", {"filters": [5]}),
    ("\tx", "Python", {"filters": [[]]}),
    ("\tx", "nosuchlang", {"filters": [[]]}),
    ("\tx", "Rst", UNKNOWN_FILTER),
    # The lexer of the second try reads the `tabsize` that the first one replaced.
    ("\tx", "robotframework", {"tabsize": "x", "filters": ["nosuch"]}),
    ("\tx", "robotframework", {"tabsize": 3, "filters": ["nosuch"]}),
    # Options of another lexer are not read.
    ("\tx", "python", {"c99highlighting": "maybe"}),
    ("\tx", "python", {"encoding": 5, "inencoding": []}),
]


def probe_calls() -> list[Call]:
    calls = []
    for lang in LANGUAGES:
        calls.append(Call(f"{lang!r} plain", "x = 1", lang))
        if lang in PROMPT_LANGUAGES:
            calls.append(Call(f"{lang!r} >>>", ">>> x", lang))
    calls += [Call(*row) for row in BRIDGE_PROBE]
    for source, lang in INLINE_PROBE:
        name = f"source={source!r} lang={lang!r}"
        calls.append(Call(name, source, lang, arguments={"nowrap": True}))
    for source, lang, *rest in [*OPTION_PROBE, *BRIDGE_ROWS]:
        opts, force = (*rest, *({}, False)[len(rest) :])
        name = f"{source!r} {lang!r} opts={opts or None!r} force={force!r}"
        calls.append(Call(name, source, lang, opts, force))
    return calls


class WarningLog:
    """Stands for the logger of `sphinx.highlighting`; keeps each warning's formatted text."""

    def __init__(self, logger: object = None) -> None:
        self.logger = logger
        self.messages: list[str] = []

    def warning(self, message: object, *args: object, **kwargs: object) -> None:
        self.messages.append(str(message) % args)
        if self.logger is not None:
            self.logger.warning(message, *args, **kwargs)


class RecordingBridge(PygmentsBridge):
    """Keeps the first lexer `get_lexer` built: a retry builds a second one."""

    first_lexer: Lexer | None = None

    def get_lexer(self, *args: object, **kwargs: object) -> Lexer:
        lexer = super().get_lexer(*args, **kwargs)
        self.first_lexer = self.first_lexer or lexer
        return lexer


def highlight(call: Call) -> tuple[dict, Lexer | None]:
    """What the call returns or raises, and logs; and the lexer Sphinx built."""
    bridge = RecordingBridge("html", STYLE)
    with mock.patch.object(highlighting, "logger", WarningLog()) as log:
        try:
            html = bridge.highlight_block(
                call.source, call.lang, call.opts, call.force, None, **call.arguments
            )
            result = {"html": html}
        except Exception as error:
            # The class as the last line of a traceback names it.
            cls = type(error)
            module = "" if cls.__module__ == "builtins" else f"{cls.__module__}."
            result = {"raises": [f"{module}{cls.__qualname__}", str(error)]}
    return {**result, "warnings": log.messages}, bridge.first_lexer


def plain_html(call: Call, lexer: Lexer) -> str | None:
    """The HTML the port gives where it does not give Pygments' own; `None` elsewhere.

    For a lexer the port does not have, and for `guess`: the same call with the lexer's
    stream replaced by one `Text` token. For `python3` false and for a filter other than
    `raiseonerror`, which the port does not apply: the same call without that option.
    That call logs nothing: `warnings` of such a case are those of Pygments' own lexer.
    """
    if call.lang == "guess" or type(lexer) not in LEXERS.values():
        one_token = mock.patch.object(
            type(lexer), "get_tokens_unprocessed", lambda self, text: iter([(0, Text, text)])
        )
        with one_token:
            return html_without_warnings(call)
    ignored = set()
    if not get_bool_opt(call.opts, "python3", True):
        ignored.add("python3")
    if set(get_list_opt(call.opts, "filters", ())) - {"raiseonerror"}:
        ignored.add("filters")
    if not ignored:
        return None
    opts = {name: value for name, value in call.opts.items() if name not in ignored}
    return html_without_warnings(replace(call, opts=opts))


def html_without_warnings(call: Call) -> str:
    result, _lexer = highlight(call)
    assert result["warnings"] == [], call.case_id
    return result["html"]


def bridge_case(call: Call) -> dict:
    result, lexer = highlight(call)
    if isinstance(call, OracleCall):
        # The recorded arguments alone give what the build got.
        assert result == {"html": call.html, "warnings": list(call.warnings)}, call.case_id
    case = {
        "id": call.case_id,
        "source": call.source,
        "lang": call.lang,
        "opts": repr(call.opts),
        "force": call.force,
        **argument_keys(call.arguments),
        **result,
        "lexer": None if lexer is None else type(lexer).__name__,
    }
    # A call that raises has no HTML, neither Pygments' nor the port's.
    plain = plain_html(call, lexer) if "html" in result else None
    if plain is not None:
        case["plain_html"] = plain
    return case


# --- The calls of the committed HTML oracle -----------------------------------------------------

CALLS: list[dict] = []


def start_worker() -> None:
    """In a worker process: no network, the oracle's build date, and a record of every
    `PygmentsBridge.highlight_block`."""
    import socket

    def refuse(*_args: object, **_kwargs: object) -> None:
        raise RuntimeError("no network in the fixture's builds")

    socket.socket.connect = refuse
    socket.create_connection = refuse
    socket.getaddrinfo = refuse
    os.environ["SOURCE_DATE_EPOCH"] = "1700000000"

    log = highlighting.logger = WarningLog(highlighting.logger)
    highlight_block = PygmentsBridge.highlight_block

    def recording(self, source, lang, opts=None, force=False, location=None, **kwargs):
        log.messages.clear()
        html = highlight_block(self, source, lang, opts, force, location, **kwargs)
        CALLS.append(
            {
                "source": str(source),
                "lang": str(lang),
                "opts": dict(opts or {}),
                "force": bool(force),
                "arguments": kwargs,
                "html": html,
                "warnings": tuple(log.messages),
            }
        )
        return html

    PygmentsBridge.highlight_block = recording


def build_oracle_case(case: dict) -> list[OracleCall]:
    """Build one case of the oracle as its generator does, and return its highlight calls."""
    from sphinx.cmd.build import main as sphinx_build

    CALLS.clear()
    start = os.getcwd()
    with tempfile.TemporaryDirectory(prefix="pygments-fixture-") as directory:
        root = Path(directory)
        source = root / "source"
        source.mkdir()
        for file in case["input_files"]:
            path = source / file["logical_path"]
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes((ORACLE / file["storage_path"]).read_bytes())
        arguments = ["-q", "-b", "html", "-d", str(root / "doctrees"), str(source), str(root / "out")]
        os.chdir(source)
        try:
            with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()) as errors:
                code = sphinx_build(arguments)
        finally:
            os.chdir(start)
    if code != case["exit_code"]:
        raise SystemExit(f"{case['case_id']}: exit {code}, not {case['exit_code']}\n{errors.getvalue()}")
    return [
        OracleCall(case_id=f"{case['case_id']}#{number}", **call)
        for number, call in enumerate(CALLS, 1)
    ]


def oracle_calls(pool: multiprocessing.pool.Pool) -> list[OracleCall]:
    ledger = json.loads((ORACLE / "index.json").read_text(encoding="utf-8"))
    built = [case for case in ledger["cases"] if case["status"] == "built"]
    calls = [call for case in pool.map(build_oracle_case, built, chunksize=8) for call in case]
    for lang in sorted({call.lang for call in calls} - PLANNED_LANGUAGES):
        try:
            lexer = find_lexer_class_by_name(lang)
        except ClassNotFound:
            continue
        raise SystemExit(
            f"the oracle highlights {lang!r} code ({lexer.__name__}), which the port has no "
            "decision for: whether it stays plain text is the owner's to say (decision O3 of "
            "the wave 5b design)"
        )
    return calls


# --- The document ---------------------------------------------------------------------------------


def generate() -> dict:
    # `spawn` on every platform, so that a worker's patches stay in the worker.
    context = multiprocessing.get_context("spawn")
    with context.Pool(os.cpu_count(), initializer=start_worker) as pool:
        oracle = oracle_calls(pool)
        tokens = token_cases(oracle, pool)
    document = {
        "versions": VERSIONS,
        "format_cases": format_cases(),
        "token_cases": tokens.cases,
        "bridge_cases": [bridge_case(call) for call in [*oracle, *probe_calls()]],
        "coverage": tokens.coverage(),
    }
    for section in ("format_cases", "token_cases", "bridge_cases"):
        ids = Counter(case["id"] for case in document[section])
        repeated = [case_id for case_id, count in ids.items() if count > 1]
        assert not repeated, (section, repeated)
    return document


def render(document: dict) -> str:
    """JSON with sorted keys and one case per line."""

    def dumps(value: object) -> str:
        return json.dumps(value, sort_keys=True, ensure_ascii=True, separators=(",", ":"))

    members = []
    for key, value in sorted(document.items()):
        if isinstance(value, list):
            items = ",\n".join(map(dumps, value))
            members.append(f"{dumps(key)}:[\n{items}\n]")
        else:
            members.append(f"{dumps(key)}:{dumps(value)}")
    return "{\n" + ",\n".join(members) + "\n}\n"


def summary(document: dict, size: int) -> str:
    lexers = Counter(case["lexer"] for case in document["token_cases"])
    coverage = ", ".join(
        f"{table} {len(document['coverage'][table]['cases'])}/{document['coverage'][table]['rules']}"
        for table in TABLES
    )
    return (
        f"{len(document['format_cases'])} format cases, "
        f"{len(document['token_cases'])} token cases ("
        + ", ".join(f"{name} {lexers[name]}" for name in LEXERS)
        + f"), {len(document['bridge_cases'])} bridge cases, {size} bytes\n"
        f"coverage: {coverage}"
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="write nothing; exit 1 on any difference")
    arguments = parser.parse_args()

    document = generate()
    fixture = render(document).encode("ascii")
    print(summary(document, len(fixture)))
    if arguments.check:
        # A Windows checkout may hold CRLF line ends.
        if not FIXTURE_PATH.is_file() or FIXTURE_PATH.read_bytes().replace(b"\r\n", b"\n") != fixture:
            print(f"differs: {FIXTURE_PATH}", file=sys.stderr)
            return 1
        return 0
    FIXTURE_PATH.write_bytes(fixture)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
