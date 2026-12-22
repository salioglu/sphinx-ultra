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

A section is a function of `SECTIONS`; the fixture holds them in that order.
Sections and rows are only appended.
"""

import argparse
import ast
import io
import json
import sys
import tempfile
from pathlib import Path
from typing import Any

import sphinx
from sphinx.application import Sphinx
from sphinx.config import ENUM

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


def defaults():
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        src = root / "src"
        src.mkdir()
        (src / "conf.py").write_text("", encoding="utf-8")
        (src / "index.rst").write_text("Title\n=====\n", encoding="utf-8")
        app = Sphinx(src, src, root / "out", root / "doctrees", "html",
                     status=None, warning=io.StringIO(), freshenv=True)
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


SECTIONS = [header, literals, defaults]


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
