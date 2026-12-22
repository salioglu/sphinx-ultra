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
- `defaults`: each configuration value the HTML builder reads, as an
  application of the `html` builder holds it with an empty `conf.py`
  (`numfig_format` with the entries `init_numfig_format` adds). `computed`
  says the registered default is a function of other values; `types` is
  the sorted names of the types the value may have, or the text `ENUM(...)`
  or `Any`.
- `copyright`: a `copyright` value (`{"unset": true}` for none) under a
  `SOURCE_DATE_EPOCH` (`null` for none), after each of the three
  `config-inited` handlers that change it: `evaluate_copyright_placeholders`
  (the exception's text when it raises, which ends the row),
  `correct_copyright_year` and `check_confval_types`. `epub_record` says the
  second left a list under `epub_copyright`, which the third reports.
- `copyright_alias`: the `copyright` an application of the `html` builder
  holds for a `conf.py` and command line overrides that set either of
  `copyright` and `project_copyright`.
- `highlight_options`: the value `convert_highlight_options` leaves for a
  `conf.py`.
- `asset_records`: the records an application logs for a `conf.py` with
  `html_css_files`, `html_js_files` or `epub_css_files`, without their
  `WARNING: `.
- `asset_lists`: the style sheets, the scripts and the theme's or
  `html_style`'s names the builder holds for a `conf.py` once it is
  initialized. An asset is `{"filename", "priority", "attributes"}`.
- `asset_tags`: `files` are the static files of a project of two pages, at
  their place in the output directory; a row of `rows` is what a page's
  `css_tag` or `js_tag` gives for an asset, or the `error` it raises: a
  `ThemeError`'s message, another exception's `repr`.

`copyright`, `copyright_alias` and `highlight_options` run in the year
`LOCAL_YEAR`: the clock is not read.

A section is a function of `SECTIONS`; the fixture holds them in that order.
Sections and rows are only appended.
"""

import argparse
import ast
import calendar
import contextlib
import io
import json
import os
import sys
import tempfile
import time
import types
from pathlib import Path
from typing import Any

import sphinx
import sphinx.config
from sphinx.application import Sphinx
from sphinx.builders.html._assets import _CascadingStyleSheet, _JavaScript
from sphinx.config import ENUM, Config
from sphinx.errors import ThemeError
from sphinx.testing.util import _clean_up_global_state
from sphinx.util.console import nocolor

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

# The values of `CLASSIFICATION` (src/html/config.rs) that Sphinx registers,
# in its order.
DEFAULTS = """
html_theme html_theme_path html_theme_options html_title html_short_title html_style html_logo
html_favicon html_css_files html_js_files html_static_path html_extra_path html_last_updated_fmt
html_last_updated_use_utc html_sidebars html_additional_pages html_domain_indices html_permalinks
html_permalinks_icon html_use_index html_split_index html_copy_source html_show_sourcelink
html_sourcelink_suffix html_use_opensearch html_file_suffix html_link_suffix html_show_copyright
html_show_search_summary html_show_sphinx html_context html_output_encoding html_compact_lists
html_secnumber_suffix html_search_language html_search_options html_search_scorer
html_scaled_image_link html_baseurl html_codeblock_linenos_style html_math_renderer html4_writer
mathjax_path mathjax_options mathjax_inline mathjax_display mathjax_config mathjax2_config
mathjax3_config mathjax4_config mathjax_config_path
project author project_copyright copyright version release language today today_fmt templates_path
template_bridge pygments_style highlight_language highlight_options root_doc numfig numfig_format
numfig_secnum_depth math_number_all math_eqref_format math_numfig math_numsep smartquotes
smartquotes_action smartquotes_excludes trim_doctest_flags trim_footnote_reference_space
strip_signature_backslash add_function_parentheses show_authors toc_object_entries
toc_object_entries_show_parents option_emphasise_placeholders python_use_unqualified_type_names
python_maximum_signature_line_length python_trailing_comma_in_multi_line_signatures
python_display_short_literal_types maximum_signature_line_length c_maximum_signature_line_length
cpp_maximum_signature_line_length javascript_maximum_signature_line_length
exclude_patterns locale_dirs modindex_common_prefix master_doc add_module_names manpages_url
""".split()


EPOCHS = [
    None, "0", "1622505600", str(calendar.timegm((2030, 1, 1, 0, 0, 0))),
    str(calendar.timegm((2031, 1, 1, 0, 0, 0))), "1893455999", "-1",
]

UNSET = object()

# Each under every value of EPOCHS.
COPYRIGHTS = [
    UNSET, "", "2030, Author", "2030 Author", "2030", "2030Author", "2030.", "2030-Author",
    "2020-2030, Author", "2020-2030 Author", "2020-2030", "2020-2030x", "2020 - 2030, Author",
    "2020\u20132030, Author", "2030-2030, A", "2030-2020, A", "2030, 2030 A", "2019-2030-2031, A",
    "2025, Author", "2020-2025, Author", "Copyright 2030, Author", " 2030, Author", "%Y, Author",
    "2020-%Y, Author", "Copyright %Y Author", "%Y-%Y, A", "%Y%Y", "%y, A", "%%Y, A", "abc", "20",
    ("2030, A", "2020-2030, B", "C %Y", "plain"), ["2030, A", "%Y B"], ["plain", "2025, Z"], (), [],
    2030, ["2030, A", 7], None,
]

# Each under the one `SOURCE_DATE_EPOCH` given.
FURTHER_COPYRIGHTS = [
    (("%Y", 7), None), (["a %Y", None], None), (["a", ["%Y"]], None), ([["x"], "a"], None),
    ([True], None), ([1.5], None), (1.5, None), (True, None), (("a", None), None),
    (2**63, None), (("a", 2**63), None), (["a %Y", -(2**63) - 1], None),
    ([["x"], "2030, a"], "1622505600"),
    # `str.isdigit` takes other digits than ASCII's.
    ("\uff12\uff10\uff12\uff10-2030, A", "1622505600"),
    ("\u00b2\u00b2\u00b2\u00b2-2030, A", "1622505600"),
    ("2030, A", "-62200000000"),
]

# `conf.py` and the overrides, in the command line's order.
ALIASES = [
    ("copyright = 'A %Y'\nproject_copyright = 'B %Y'\n", []),
    ("project_copyright = 'B %Y'\ncopyright = 'A %Y'\n", []),
    ("project_copyright = 'B %Y'\n", []),
    ("copyright = 'A %Y'\n", [("copyright", "O %Y")]),
    ("copyright = 'A %Y'\n", [("project_copyright", "P %Y")]),
    ("project_copyright = 'B %Y'\n", [("copyright", "O %Y")]),
    ("project_copyright = 'B %Y'\n", [("project_copyright", "P %Y")]),
    ("", [("project_copyright", "P %Y")]),
    ("", [("copyright", "O %Y"), ("project_copyright", "P %Y")]),
    ("", [("project_copyright", "P %Y"), ("copyright", "O %Y")]),
    ("copyright = ('A %Y', 'A2 %Y')\n", [("copyright", "O %Y")]),
]

HIGHLIGHT_OPTIONS = [
    "highlight_options = {'stripnl': False}\n",
    "highlight_options = {'python': {'stripnl': False}}\n",
    "highlight_options = {}\n",
    "highlight_options = {'python': {'stripnl': False}, 'tabsize': 4}\n",
    "highlight_options = {'stripnl': False}\nhighlight_language = 'c'\n",
    "highlight_options = {'a': {}, 'b': {}}\n",
]

INVALID_ASSETS = "html_css_files = [1, 'ok.css', (2, 3, 4)]\nhtml_js_files = [None, 'ok.js']\n"

ASSET_RECORDS = [
    INVALID_ASSETS,
    INVALID_ASSETS + "epub_css_files = []\n",
    "html_css_files = [1]\nepub_css_files = [9.5]\n",
    "html_css_files = [('a',), ['a', {}, 3], 1.5, True, {'a': 1}]\n",
    "html_js_files = [3, ('a.js',), {'x': 1}]\n",
    "html_css_files = ['a.css', ('b.css', {'media': 'print'}), ['c.css', {}]]\n",
    # An int outside i64.
    "html_css_files = [9223372036854775808, 'ok.css']\n"
    "html_js_files = [-9223372036854775809, 'ok.js']\n",
]

FIXTURES = Path(__file__).resolve().parent.parent / "tests" / "fixtures"


def without_path_lists(project):
    """The `conf.py` of a fixture project without its two lists of paths."""
    lines = (FIXTURES / project / "conf.py").read_text(encoding="utf-8").splitlines(True)
    paths = ("html_static_path = [", "html_extra_path = [")
    kept = [line for line in lines if not line.startswith(paths)]
    assert len(kept) == len(lines) - 2, project
    return "".join(kept)


ASSET_LISTS = [
    "",
    "html_theme = 'basic'\n",
    "html_style = 'mine.css'\n",
    "html_style = ['a.css', 'b.css']\n",
    "html_style = ('t.css',)\n",
    "html_style = []\n",
    "html_style = 'https://x.example/y.css'\n",
    "html_css_files = ['a.css', 'a.css', ('a.css', {'priority': 800}), "
    "('a.css', {'media': 'print'}), 'pygments.css']\n",
    "html_css_files = [('a.css', {'rel': 'alternate stylesheet', 'type': 'text/x', "
    "'title': 'T'})]\n",
    "html_js_files = ['a.js', 'a.js', 'doctools.js']\n",
    "html_css_files = ('t.css',)\n",
    "html_js_files = [(None, {'body': 'x'}), ('', {'body': 'y'}), "
    "('https://example.org/a.js', {'async': 'async'})]\n",
    without_path_lists("html_static_files"),
    "html_css_files = [1, 'ok.css']\n",
    # Empty names, and an int outside i64 as an entry and as a priority.
    "html_style = ''\nhtml_css_files = ['']\nhtml_js_files = ['']\n",
    "html_style = ['']\n",
    "html_css_files = [9223372036854775808, ('a.css', {'priority': 9223372036854775808})]\n"
    "html_js_files = [9223372036854775808, ('a.js', {'priority': -9223372036854775809})]\n",
    # A dict's order does not tell two assets apart; a bool is an int.
    "html_css_files = [('a.css', {'title': 'T', 'media': 'M'}), "
    "('a.css', {'media': 'M', 'title': 'T'}), ('a.css', {'priority': True, 'media': None})]\n",
    "html_css_files = ['/abs.css', '../up.css']\nhtml_js_files = ['/abs.js', '../up.js']\n",
    # A priority is any number, and equal ones make equal assets.
    "html_css_files = [('b.css', {'priority': 199.5}), ('c.css', {'priority': 200.0}), 'a.css']\n"
    "html_js_files = [('b.js', {'priority': 199.5}), ('c.js', {'priority': -1.5}), 'a.js']\n",
    "html_css_files = [('a.css', {'priority': 9223372036854775807.0}), "
    "('b.css', {'priority': 9223372036854775807}), ('c.css', {'priority': 9223372036854775809}), "
    "('d.css', {'priority': 9223372036854775808}), ('e.css', {'priority': 1e300}), "
    "('f.css', {'priority': -9223372036854775809})]\n",
    "html_css_files = [('a.css', {'priority': 200.0}), ('a.css', {'priority': 200}), "
    "('a.css', {'priority': True}), ('a.css', {'priority': 1.0})]\n",
    # A script's body is any hashable value, equal as Python compares it.
    "html_js_files = [(None, {'body': 5}), (None, {'body': 5.0}), (None, {'body': '5'}), "
    "(None, {'body': True}), (None, {'body': 1}), (None, {'body': 1.5}), (None, {'body': None}), "
    "(None, {'body': 9223372036854775808}), (None, {'body': ('a', 1)}), "
    "(None, {'body': ('a', 1.0)}), (None, {'body': ()}), ('b.js', {'body': 5})]\n",
    # A false name of a script is the empty one.
    "html_js_files = [(0, {}), ('', {}), (None, {}), (False, {}), (0.0, {'id': 'a'}), "
    "([], {'id': 'b'}), ((), {'id': 'c'}), ({}, {'id': 'd'})]\n",
]

STATIC_FILES = [
    ("_static/print.css", "@media print { body { color: black; } }\n"),
    ("_static/extra.css", "p { margin: 0; }\r\n"),
    ("_static/custom.js", "console.log('custom');\n"),
    ("_static/empty.css", ""),
    ("_static/cr-only.css", "\r\r"),
]

TAGGED_ASSETS = [
    _CascadingStyleSheet("_static/print.css", priority=100, media="print"),
    _CascadingStyleSheet("_static/extra.css", priority=800),
    _CascadingStyleSheet("https://cdn.example/x.css", priority=800,
                         **{"data": "a\"b<c>&'", "data-foo": "y", "id": "z"}),
    _CascadingStyleSheet("_static/empty.css", priority=800),
    _CascadingStyleSheet("_static/cr-only.css", priority=800),
    _CascadingStyleSheet("_static/missing.css", priority=800),
    _JavaScript("_static/custom.js", priority=800),
    _JavaScript("https://example.org/a.js", priority=800, **{"async": "async"}),
    _JavaScript("", priority=800, body="var x = 1;"),
    _JavaScript("https://cdn.example/y.js", priority=800,
                **{"data": "1", "data-foo": "2", "defer": ""}),
    _CascadingStyleSheet("_static/print.css", priority=100, media="print"),
    _CascadingStyleSheet("_static/q.css?x=1"),
    _CascadingStyleSheet("_static/extra.css", rel="alternate stylesheet", title="Alt"),
    _CascadingStyleSheet("_static/extra.css", media=None),
    _JavaScript("_static/custom.js"),
    _JavaScript("_static/custom.js", defer="defer", priority=1),
    _JavaScript("https://cdn.example/MathJax.js?config=TeX"),
    _JavaScript("_static/MathJax.js?config=TeX"),
    _JavaScript("_static/q.js?x=1"),
    _JavaScript("", body="if (a < b && c) {}", id="i"),
    _JavaScript("", body="x", nothing=None),
    _JavaScript("_static/custom.js", body="ignored?"),
    _CascadingStyleSheet("_static/empty.css"),
    _CascadingStyleSheet("_static/cr-only.css"),
    _CascadingStyleSheet("_static/extra.css", rel=None, type=None),
    # An empty name in `html_css_files` or `html_style` is the directory.
    _CascadingStyleSheet("_static/"),
    _JavaScript("_static/"),
    _JavaScript(""),
    _JavaScript("", body=None),
    # What the name of a file resolves to.
    _CascadingStyleSheet("_static/extra.css/"),
    _CascadingStyleSheet("_static/missing/../extra.css"),
    _CascadingStyleSheet("_static/extra.css#fragment"),
    _CascadingStyleSheet("/_static/missing.css"),
]

# Tagged on the same pages, their rows after all those of TAGGED_ASSETS.
LATER_TAGGED_ASSETS = [
    # A priority that is no int, and a body that is no str.
    _CascadingStyleSheet("_static/extra.css", priority=199.5),
    _JavaScript("", body=5),
    _JavaScript("", body=1.5, priority=199.5),
    _JavaScript("", body=1e16),
    _JavaScript("", body=True, id="i"),
    _JavaScript("", body=9223372036854775808),
    _JavaScript("", body=("a", 1)),
    _JavaScript("", body=()),
    _JavaScript("_static/custom.js", body=5),
]


def header():
    return {"sphinx": "9.1.0", "python": "3.12.2", "local_year": LOCAL_YEAR}


def literals():
    return [{"src": src, "value": py_json(ast.literal_eval(src))} for src in LITERALS]


def type_names(valid_types):
    if valid_types is Any:
        return "Any"
    if isinstance(valid_types, ENUM):
        return "ENUM(" + ", ".join(sorted(map(repr, valid_types._candidates))) + ")"
    return sorted(kind.__name__ for kind in valid_types)


@contextlib.contextmanager
def application(conf_py, overrides=None, files=()):
    """An application of the `html` builder for a project with `conf_py`."""
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        src = root / "src"
        src.mkdir()
        (src / "conf.py").write_text(conf_py, encoding="utf-8")
        (src / "index.rst").write_text("Title\n=====\n", encoding="utf-8")
        for path, text in files:
            (src / path).parent.mkdir(exist_ok=True)
            (src / path).write_bytes(text.encode("utf-8"))
        yield Sphinx(src, src, root / "out", root / "doctrees", "html",
                     confoverrides=overrides, status=None, warning=io.StringIO(), freshenv=True)


@contextlib.contextmanager
def local_year(epoch):
    """`sphinx.config` in the year LOCAL_YEAR, under `SOURCE_DATE_EPOCH`."""
    now = time.struct_time((LOCAL_YEAR, 6, 15, 12, 0, 0, 5, 166, 0))
    real, held = sphinx.config.time, os.environ.pop("SOURCE_DATE_EPOCH", None)
    sphinx.config.time = types.SimpleNamespace(localtime=lambda: now, gmtime=time.gmtime)
    if epoch is not None:
        os.environ["SOURCE_DATE_EPOCH"] = epoch
    try:
        yield
    finally:
        sphinx.config.time = real
        os.environ.pop("SOURCE_DATE_EPOCH", None)
        if held is not None:
            os.environ["SOURCE_DATE_EPOCH"] = held


def defaults():
    with application("") as app:
        rows = []
        for name in DEFAULTS:
            option = app.config._options[name]
            rows.append({
                "name": name,
                "default": py_json(getattr(app.config, name)),
                "computed": callable(option.default),
                "rebuild": option.rebuild,
                "types": type_names(option.valid_types),
            })
    return rows


def copyright_row(value, epoch):
    row = {"input": {"unset": True} if value is UNSET else py_json(value), "epoch": epoch}
    config = Config({} if value is UNSET else {"copyright": value}, {})
    # As `sphinx.builders.epub3.setup` registers it.
    config.add("epub_copyright", lambda self: self.copyright, "epub", frozenset({str}))
    with local_year(epoch):
        try:
            sphinx.config.evaluate_copyright_placeholders(None, config)
        except (AttributeError, TypeError) as error:
            return row | {"after_placeholders": {"raises": str(error)}}
        row["after_placeholders"] = py_json(config.copyright)
        sphinx.config.correct_copyright_year(None, config)
        row["after_year"] = py_json(config.copyright)
        epub_record = isinstance(config.__dict__.get("epub_copyright"), list)
        sphinx.config.check_confval_types(None, config)
    return row | {"final": py_json(config.copyright), "epub_record": epub_record}


def copyright():
    rows = [copyright_row(value, epoch) for value in COPYRIGHTS for epoch in EPOCHS]
    return rows + [copyright_row(value, epoch) for value, epoch in FURTHER_COPYRIGHTS]


def copyright_alias():
    rows = []
    for conf_py, overrides in ALIASES:
        with local_year(None), application(conf_py, dict(overrides)) as app:
            rows.append({
                "conf": conf_py,
                "overrides": [list(override) for override in overrides],
                "copyright": py_json(app.config.copyright),
            })
    return rows


def highlight_options():
    rows = []
    for conf_py in HIGHLIGHT_OPTIONS:
        namespace = {}
        exec(conf_py, namespace)  # noqa: S102
        config = Config(namespace, {})
        sphinx.config.convert_highlight_options(None, config)
        rows.append({"conf": conf_py, "value": py_json(config.highlight_options)})
    return rows


def asset_records():
    rows = []
    nocolor()
    for conf_py in ASSET_RECORDS:
        # A second application in one process warns of what the first registered.
        _clean_up_global_state()
        with application(conf_py) as app:
            lines = app._warning.getvalue().splitlines()
        assert all(line.startswith("WARNING: ") for line in lines), lines
        records = [line.removeprefix("WARNING: ") for line in lines]
        rows.append({"conf": conf_py, "records": records})
    return rows


def asset_fields(asset):
    return {
        "filename": asset.filename,
        "priority": py_json(asset.priority),
        "attributes": py_json(asset.attributes),
    }


def asset_lists():
    rows = []
    for conf_py in ASSET_LISTS:
        with application(conf_py) as app:
            rows.append({
                "conf": conf_py,
                "css_files": [asset_fields(asset) for asset in app.builder._css_files],
                "script_files": [asset_fields(asset) for asset in app.builder._js_files],
                "styles": list(app.builder._get_style_filenames()),
            })
    return rows


def asset_tags():
    rows, later_rows = [], []

    def tag_assets(app, pagename, templatename, context, doctree):
        if pagename not in {"index", "sub/page"}:
            return
        tagged = [(asset, rows) for asset in TAGGED_ASSETS]
        tagged += [(asset, later_rows) for asset in LATER_TAGGED_ASSETS]
        for asset, section in tagged:
            kind = "css" if isinstance(asset, _CascadingStyleSheet) else "js"
            row = {"page": pagename, "kind": kind} | asset_fields(asset)
            try:
                row["result"] = context[f"{kind}_tag"](asset)
            except ThemeError as error:
                row["error"] = str(error)
            except OSError as error:
                row["error"] = repr(error)
            section.append(row)

    files = [*STATIC_FILES, ("sub/page.rst", "Page\n====\n")]
    with application("html_static_path = ['_static']\n", files=files) as app:
        app.connect("html-page-context", tag_assets)
        app.build()
    rows += later_rows
    assert len(rows) == 2 * (len(TAGGED_ASSETS) + len(LATER_TAGGED_ASSETS))
    return {"files": [{"path": path, "text": text} for path, text in STATIC_FILES], "rows": rows}


SECTIONS = [
    header, literals, defaults, copyright, copyright_alias, highlight_options,
    asset_records, asset_lists, asset_tags,
]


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
    sections = [(name, rows) for name, rows in fixture.items() if name != "header"]
    counts = ", ".join(
        f"{len(rows['rows'] if isinstance(rows, dict) else rows)} {name}" for name, rows in sections
    )
    print(f"wrote {args.out}: {counts} rows")
    return 0


if __name__ == "__main__":
    sys.exit(main())
