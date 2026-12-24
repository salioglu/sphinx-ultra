#!/usr/bin/env python3
"""Generate tests/fixtures/toctree_adapters.json with Sphinx 9.1.0.

Regenerate with the locked core oracle profile:

    PYTHONNOUSERSITE=1 uv run --locked --python 3.12 \
        --project tools/oracle_profiles/core \
        python tools/gen_toctree_adapter_fixture.py --out tests/fixtures/toctree_adapters.json

`--check` in place of `--out ...` writes nothing and exits 1 when the
committed fixture differs.

The fixture holds what the three functions of
`sphinx/environment/adapters/toctree.py` that the HTML builder reads give in
six small projects, each built in process with the `html` builder. The tests of
src/env/toctree.rs compare their ports with it. A project's record holds:

- `documents`: `[docname, source]` pairs, sorted.
- `global_toctree`: calls of `global_toctree_for_doc`, with the page, the four
  options, and the result's `pformat` (`null` for `None`).
- `resolve`: calls of `_resolve_toctree`, with the page, the index of the
  toctree among the root document's, the options, and the result's `pformat`.
- `document_toc`: calls of `document_toc`, with `env.toc_num_entries` of the
  document.

Every call also holds `warnings`, the lines it logged, with the source
directory spelled `<SRCDIR>`. `html` is `builder.render_partial(node)` of the
same node.

Projects and calls are only appended, and none is changed.
"""

from __future__ import annotations

import argparse
import io
import json
import re
import sys
import tempfile
from importlib.metadata import version
from pathlib import Path

VERSIONS = {"sphinx": "9.1.0", "docutils": "0.22.4"}
for package, expected in VERSIONS.items():
    assert version(package) == expected, (package, version(package))
assert sys.version_info[:3] == (3, 12, 2), sys.version

from sphinx import addnodes  # noqa: E402
from sphinx.application import Sphinx  # noqa: E402
from sphinx.environment.adapters.toctree import (  # noqa: E402
    _resolve_toctree,
    document_toc,
    global_toctree_for_doc,
)
from sphinx.util.docutils import docutils_namespace  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
FIXTURE_PATH = ROOT / "tests" / "fixtures" / "toctree_adapters.json"
BUILDER = "html"
ANSI_COLOR = re.compile(r"\x1b\[[0-9;]*m")

TOCPROBE = {
    "index": (
        "Probe Root\n==========\n\n"
        ".. toctree::\n   :caption: First Caption\n   :maxdepth: 2\n\n   a\n   b\n\n"
        ".. toctree::\n   :caption: Second <Caption> & co\n   :hidden:\n\n   c\n\n"
        ".. toctree::\n   :titlesonly:\n\n   d\n   https://example.org/ext\n"
        "   Explicit Ext <https://example.com>\n   self\n   genindex\n"
    ),
    "a": (
        "A Doc\n=====\n\nA Sec 1\n-------\n\nA Sub 1.1\n~~~~~~~~~\n\nA Sec 2\n-------\n\n"
        ".. toctree::\n\n   a1\n"
    ),
    "a1": "A1 Doc\n======\n\nA1 Sec\n------\n",
    "b": "B Doc\n=====\n\n.. toctree::\n   :maxdepth: 1\n\n   sub/e\n",
    "c": "C Doc\n=====\n",
    "d": "D Doc\n=====\n\nD Sec\n-----\n",
    "sub/e": "E Doc\n=====\n\nE Sec\n-----\n",
}
EDGEPROBE = {
    "index": (
        "Edge Root\n=========\n\n.. toctree::\n   :maxdepth: 3\n\n   notitle\n   deep\n\n"
        ".. only:: latex\n\n   .. toctree::\n\n      latexonly\n"
    ),
    "notitle": "Just text, no title.\n",
    "deep": (
        ":tocdepth: 2\n\nDeep **Doc**\n============\n\nLevel 2\n-------\n\n"
        "Level 3\n~~~~~~~\n\nLevel 4\n^^^^^^^\n\n.. toctree::\n\n   deepchild\n"
    ),
    "deepchild": "Deep Child\n==========\n\nChild Sec\n---------\n",
    "latexonly": "Latex Only\n==========\n",
}
P1 = {"index": "Title\n=====\n\nBody.\n"}
P2 = {
    "index": (
        "Title\n=====\n\n"
        ".. toctree::\n   :caption: Cap\n\n   self\n   Ext <https://example.org/>\n   genindex\n\n"
        ".. py:module:: mymod\n\n.. py:function:: f()\n\nSection\n-------\n\nText.\n"
    ),
}
P3 = {"index": "Title\n=====\n\n.. toctree::\n   :hidden:\n\n   self\n"}
ONLY = {
    "index": (
        "Only Root\n=========\n\n"
        ".. only:: html\n\n   Html Sec\n   --------\n\n"
        ".. only:: latex\n\n   Latex Sec\n   ---------\n\n"
        ".. only:: html and\n\n   Bad Sec\n   -------\n\n"
        "Last Sec\n--------\n"
    ),
}


def global_options(**changed: object) -> dict:
    """The keyword arguments of `global_toctree_for_doc`: its defaults, and `changed`."""
    defaults = {"collapse": False, "includehidden": True, "maxdepth": 0, "titles_only": False}
    return {**defaults, **changed}


def resolve_options(**changed: object) -> dict:
    """The keyword arguments of `_resolve_toctree`: `changed` over an unpruned resolution."""
    options = {
        "prune": False,
        "maxdepth": 0,
        "titles_only": False,
        "collapse": False,
        "includehidden": False,
    }
    return {**options, **changed}


# What alabaster's navigation.html passes, and what a bare `toctree()` in a
# template does; the Python function has other defaults.
ALABASTER = global_options(collapse=True)
BARE = global_options(collapse=True, includehidden=False)
DEFAULTS = global_options()

# (name, documents, global_toctree calls, resolve calls, document_toc calls)
PROJECTS = [
    (
        "tocprobe",
        TOCPROBE,
        [
            *(
                (page, ALABASTER)
                for page in ("index", "a", "a1", "b", "c", "sub/e", "genindex", "search")
            ),
            ("a1", BARE),
            ("a1", DEFAULTS),
            ("a1", global_options(collapse=True, maxdepth=1)),
            ("a1", global_options(collapse=True, titles_only=True)),
            ("sub/e", global_options(collapse=True, maxdepth=3)),
        ],
        [
            ("a1", 0, resolve_options()),
            ("a1", 0, resolve_options(prune=True)),
            ("a1", 0, resolve_options(maxdepth=1, collapse=True)),
        ],
        ["index", "a", "a1", "sub/e", "ghost"],
    ),
    (
        "edgeprobe",
        EDGEPROBE,
        [
            *((page, ALABASTER) for page in ("index", "deep", "deepchild", "notitle", "genindex")),
            ("deepchild", DEFAULTS),
        ],
        [
            ("deepchild", 0, resolve_options()),
            ("deepchild", 0, resolve_options(prune=True)),
            ("deepchild", 0, resolve_options(collapse=True)),
            ("deep", 0, resolve_options()),
        ],
        ["index", "deep", "deepchild", "notitle"],
    ),
    (
        "p1",
        P1,
        [(page, options) for page in ("index", "genindex", "search") for options in (ALABASTER, BARE)],
        [],
        ["index"],
    ),
    (
        "p2",
        P2,
        [
            (page, options)
            for page in ("index", "genindex", "search", "py-modindex")
            for options in (ALABASTER, BARE)
        ],
        [],
        ["index"],
    ),
    (
        "p3",
        P3,
        [(page, options) for page in ("index", "genindex") for options in (ALABASTER, BARE)],
        [],
        ["index"],
    ),
    ("only", ONLY, [], [], ["index"]),
]


def capture_project(
    name: str,
    documents: dict[str, str],
    global_calls: list[tuple[str, dict]],
    resolve_calls: list[tuple[str, int, dict]],
    toc_calls: list[str],
    top: Path,
) -> dict:
    """Build `documents` below the directory `top` and record the calls."""
    srcdir = top / "src"
    srcdir.mkdir()
    (srcdir / "conf.py").write_text("project = 'Probe'\n", encoding="utf-8")
    for docname, source in documents.items():
        path = srcdir / f"{docname}.rst"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(source, encoding="utf-8")

    stream = io.StringIO()

    def new_warnings() -> list[str]:
        """The lines logged since the last call."""
        text = ANSI_COLOR.sub("", stream.getvalue()).replace(str(srcdir), "<SRCDIR>")
        stream.seek(0)
        stream.truncate()
        return [line for line in text.splitlines() if line.strip()]

    with docutils_namespace():
        app = Sphinx(
            srcdir,
            srcdir,
            top / "out",
            top / "doctrees",
            BUILDER,
            status=io.StringIO(),
            warning=stream,
            freshenv=True,
        )
        app.build()
        env, builder, tags = app.env, app.builder, app.builder.tags
        new_warnings()  # the build's own

        def pformat(node: object) -> str | None:
            return None if node is None else node.pformat()

        def html(node: object) -> str:
            return builder.render_partial(node)["fragment"]

        global_toctree = []
        for docname, options in global_calls:
            node = global_toctree_for_doc(env, docname, builder, tags=tags, **options)
            global_toctree.append(
                {
                    "docname": docname,
                    **options,
                    "pformat": pformat(node),
                    "warnings": new_warnings(),
                    "html": html(node),
                }
            )
        toctrees = list(env.master_doctree.findall(addnodes.toctree))
        resolve = []
        for docname, index, options in resolve_calls:
            node = _resolve_toctree(env, docname, builder, toctrees[index], tags=tags, **options)
            resolve.append(
                {
                    "docname": docname,
                    "toctree": index,
                    **options,
                    "pformat": pformat(node),
                    "warnings": new_warnings(),
                }
            )
        tocs = []
        for docname in toc_calls:
            node = document_toc(env, docname, tags)
            tocs.append(
                {
                    "docname": docname,
                    "pformat": pformat(node),
                    "warnings": new_warnings(),
                    "html": html(node),
                    "toc_num_entries": env.toc_num_entries.get(docname),
                }
            )
    return {
        "name": name,
        "documents": sorted(documents.items()),
        "global_toctree": global_toctree,
        "resolve": resolve,
        "document_toc": tocs,
    }


def dump(value: object) -> str:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def render_fixture() -> str:
    projects = []
    for project in PROJECTS:
        with tempfile.TemporaryDirectory(prefix="toctree-adapters-") as directory:
            # Resolved, as Sphinx resolves its source directory.
            top = Path(directory).resolve()
            record = dump(capture_project(*project, top))
            assert str(top) not in record, f"{project[0]}: the record holds {top}"
            projects.append(record)
    header = {**VERSIONS, "builder": BUILDER}
    lines = ",\n".join(projects)
    return f'{{"header":{dump(header)},"projects":[\n{lines}\n]}}\n'


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--out", type=Path, help="write the fixture to this file")
    mode.add_argument("--check", action="store_true", help="compare the committed fixture")
    arguments = parser.parse_args()

    fixture = render_fixture()
    if arguments.check:
        if FIXTURE_PATH.read_bytes() != fixture.encode("utf-8"):
            print(f"{FIXTURE_PATH} differs from a new run", file=sys.stderr)
            return 1
        return 0
    arguments.out.write_text(fixture, encoding="utf-8", newline="\n")
    projects = json.loads(fixture)["projects"]
    counts = ", ".join(
        f"{sum(len(project[key]) for project in projects)} {key}"
        for key in ("global_toctree", "resolve", "document_toc")
    )
    print(f"wrote {arguments.out}: {len(projects)} projects, {counts}, {len(fixture.encode())} bytes")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
