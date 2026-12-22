#!/usr/bin/env python3
"""Generate tests/fixtures/html_context_capture.json with Sphinx 9.1.0.

Regenerate with the locked core oracle profile:

    PYTHONNOUSERSITE=1 uv run --locked --python 3.12 \
        --project tools/oracle_profiles/core \
        python tools/gen_html_context_fixture.py --out tests/fixtures/html_context_capture.json

`--check` in place of `--out ...` writes nothing and exits 1 when the
committed fixture differs.

The fixture holds what Sphinx gives its templates in 17 builds: 16 cases of
the core HTML oracle and the project tests/fixtures/html_template_constructs.
src/html/jinja/capture.rs renders the same templates with the same contexts
and compares the text with the oracle's reference pages, or with the page
kept here for the project that is not in the oracle.

Each case is built in a child process as tools/html_oracle_runner.py builds a
reference, from the inputs committed with the oracle. Its record holds:

- `theme_dirs`: the theme's directories as directories below vendor/.
- `templates_path`: as configured.
- `all_docs`: the document names, sorted.
- `global`: `builder.globalcontext` when `prepare_writing` returns.
- `static_context`: the one context all static templates are rendered with.
- `statics`: the static files rendered from a template, sorted by path; the
  template is `vendor:<path below vendor/>` or `input:<path below the source
  directory>`.
- `pages`: per page, in build order, the context as the template engine gets
  it and the calls the template makes to the five functions in it, in order.

Values are PY-JSON, the encoding of tools/gen_pytext_fixture.py, with four
more tags: `markup` for a `markupsafe.Markup`, `css` and `js` for the asset
objects, `callable` for a function, and `other` for a value of any other type,
which the tool reports on stderr.

The tool fails when a page it captured is not the committed reference page.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
from importlib.metadata import version
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

from tools.gen_html_oracle import (  # noqa: E402
    SOURCE_DATE_EPOCH,
    WORK_ROOT_SENTINEL,
    _find_root_leaks,
    _normalize_reference_bytes,
    normalize_warnings,
)
from tools.html_oracle_runner import (  # noqa: E402
    install_buildinfo_normalizer,
    install_search_root_normalizer,
    install_shims,
)

VERSIONS = {"sphinx": "9.1.0", "jinja2": "3.1.6"}
for package, expected in VERSIONS.items():
    assert version(package) == expected, (package, version(package))

FIXTURES = ROOT / "tests" / "fixtures"
FIXTURE_PATH = FIXTURES / "html_context_capture.json"
ORACLE = FIXTURES / "html_oracle" / "core"
SNIPPETS = "tests/fixtures/sphinx_doctree_differential.json"
WORK_ROOT = ROOT / "target" / "html-context" / WORK_ROOT_SENTINEL

# The cases in fixture order. A name with a dot is a snippet of SNIPPETS; the
# oracle numbers those cases, so its ledger is searched for their origin.
ORACLE_CASES = [
    "html_projects/html_chrome_config",
    "html_projects/html_theme_basic",
    "html_projects/html_theme_options",
    "html_projects/html_static_files",
    "html_projects/html_user_templates",
    "sx_writer.theme_options_colors",
    "sx_writer.theme_options_alt",
    "sx_writer.theme_logo_without_name",
    "sx_writer.footer_bare",
    "sx_writer.html_title_empty",
    "sx_writer.basic_theme_page",
    "sx_writer.basic_theme_nosidebar",
    "html_projects/html_last_updated",
    "docutils_snippets/docutils-0001",
    "docutils_snippets/docutils-0516",
    "inventory_projects/unicode_names",
]
LOCAL_CASE = "local/html_template_constructs"
# `copyright` is a list there, and the build date is overridden: Sphinx then
# finds that `epub_copyright` has the wrong type.
LOCAL_WARNINGS = (
    "WARNING: The config value `epub_copyright' has type `list'; expected `str'.\n"
)

CONTEXT_FUNCTIONS = ("pathto", "hasdoc", "toctree", "css_tag", "js_tag")


class CaptureError(Exception):
    """A build that cannot become a case of the fixture."""


class Encoder:
    """PY-JSON of the values of one build."""

    def __init__(self, source_root: Path) -> None:
        self.source_root = source_root

    def text(self, text: str) -> str:
        """The spelling a reference page has for `text`."""
        data = _normalize_reference_bytes("page.html", text.encode("utf-8"), self.source_root)
        return data.decode("utf-8")

    def value(self, value: object, where: str) -> object:
        from markupsafe import Markup
        from sphinx.builders.html._assets import _CascadingStyleSheet, _JavaScript

        if value is None or isinstance(value, (bool, int)):
            return value
        if isinstance(value, Markup):
            return {"__py__": "markup", "text": self.text(str(value))}
        if isinstance(value, str):
            return self.text(value)
        if isinstance(value, float):
            return {"__py__": "float", "repr": repr(value)}
        if isinstance(value, (_CascadingStyleSheet, _JavaScript)):
            filename = value.filename
            return {
                "__py__": "css" if isinstance(value, _CascadingStyleSheet) else "js",
                "filename": filename and self.text(os.fspath(filename)),
                "priority": value.priority,
                "attributes": self.value(dict(value.attributes), where),
            }
        if isinstance(value, tuple):
            return {"__py__": "tuple", "items": [self.value(item, where) for item in value]}
        if isinstance(value, list):
            return [self.value(item, where) for item in value]
        if isinstance(value, dict):
            items = []
            for key, item in value.items():
                if not isinstance(key, str):
                    raise CaptureError(f"{where}: the dict key {key!r} is no string")
                items.append([self.text(key), self.value(item, f"{where}.{key}")])
            return {"__py__": "dict", "items": items}
        if callable(value):
            return {"__py__": "callable", "name": getattr(value, "__name__", type(value).__name__)}
        print(f"{where}: a value of type {type(value).__qualname__}", file=sys.stderr)
        return {
            "__py__": "other",
            "type": type(value).__qualname__,
            "repr": self.text(repr(value)),
        }


def vendored_path(path: Path) -> str | None:
    """The path below vendor/ of a file or directory of a theme package."""
    import alabaster
    import sphinx

    packages = {alabaster: "alabaster-1.0.0", sphinx: "sphinx-9.1.0"}
    for package, prefix in packages.items():
        root = Path(package.__file__).resolve().parent
        if path.resolve().is_relative_to(root):
            vendored = Path(prefix) / path.resolve().relative_to(root)
            if (ROOT / "vendor" / vendored).exists():
                return vendored.as_posix()
    return None


def install_hooks(case: dict, source_root: Path, output_root: Path) -> None:
    """Record into `case` what the HTML builder gives its templates."""
    import sphinx.util.fileutil
    from sphinx.builders.html import StandaloneHTMLBuilder

    encoder = Encoder(source_root)
    outfile = ""

    def recorder(name, function, calls):
        def record(*args, **kwargs):
            result = function(*args, **kwargs)
            calls.append(
                {
                    "fn": name,
                    "args": encoder.value(list(args), name),
                    "kwargs": encoder.value(kwargs, name),
                    "result": encoder.value(result, name),
                }
            )
            return result

        record.__name__ = name
        return record

    original_prepare_writing = StandaloneHTMLBuilder.prepare_writing

    def prepare_writing(self, docnames):
        original_prepare_writing(self, docnames)
        theme_dirs = [vendored_path(Path(path)) for path in self.theme.get_theme_dirs()]
        if None in theme_dirs:
            raise CaptureError(f"a theme directory is not vendored: {self.theme.get_theme_dirs()}")
        case["theme_dirs"] = theme_dirs
        case["templates_path"] = [os.fspath(path) for path in self.config.templates_path]
        case["all_docs"] = sorted(self.env.all_docs)
        case["global"] = encoder.value(self.globalcontext, "global")
        original_render = self.templates.render

        def render(template, context):
            calls = []
            for name in CONTEXT_FUNCTIONS:
                context[name] = recorder(name, context[name], calls)
            page = {
                "pagename": context["pagename"],
                "template": template,
                "outfile": outfile,
                "context": encoder.value(context, "page"),
                "calls": calls,
            }
            output = original_render(template, context)
            page["output"] = encoder.text(output)
            case["pages"].append(page)
            return output

        self.templates.render = render

    original_handle_page = StandaloneHTMLBuilder.handle_page

    def handle_page(self, pagename, addctx, templatename="page.html", *, outfilename=None, event_arg=None):
        nonlocal outfile
        path = Path(outfilename) if outfilename else Path(self.get_output_path(pagename))
        outfile = path.relative_to(self.outdir).as_posix()
        original_handle_page(
            self, pagename, addctx, templatename, outfilename=outfilename, event_arg=event_arg
        )

    original_copy_asset_file = sphinx.util.fileutil.copy_asset_file

    def copy_asset_file(source, destination, context=None, renderer=None, *, force=False):
        source, target = Path(source), Path(destination)
        if context is not None and source.name.lower().endswith(("_t", ".jinja")):
            if target.is_dir():
                target /= source.name
            suffix = 2 if target.name.lower().endswith("_t") else len(".jinja")
            target = target.with_name(target.name[:-suffix])
            vendored = vendored_path(source)
            if vendored is not None:
                template = f"vendor:{vendored}"
            else:
                template = f"input:{source.resolve().relative_to(source_root).as_posix()}"
            path = target.resolve().relative_to(output_root).as_posix()
            if any(static["path"] == path for static in case["statics"]):
                raise CaptureError(f"{path} is rendered twice")
            case["statics"].append({"path": path, "template": template})
            static_context = encoder.value(context, "static")
            if case.setdefault("static_context", static_context) != static_context:
                raise CaptureError(f"{path} is rendered with a context of its own")
        original_copy_asset_file(source, destination, context, renderer, force=force)

    StandaloneHTMLBuilder.prepare_writing = prepare_writing
    StandaloneHTMLBuilder.handle_page = handle_page
    sphinx.util.fileutil.copy_asset_file = copy_asset_file


def build_case(case_root: Path) -> int:
    """Build the project in `case_root`; runs in a child process."""
    source_root, output_root = case_root / "source", case_root / "output"
    install_shims()
    install_search_root_normalizer(source_root)
    install_buildinfo_normalizer()
    case = {"statics": [], "pages": []}
    install_hooks(case, source_root, output_root)

    from sphinx.cmd.build import main as sphinx_build

    arguments = ["-q", "-w", str(case_root / "warnings.txt"), "-b", "html"]
    arguments += ["-d", str(case_root / "doctree"), str(source_root), str(output_root)]
    status = sphinx_build(arguments)
    # os.walk gives the static files in the order of the file system.
    case["statics"].sort(key=lambda static: static["path"])
    (case_root / "case.json").write_text(json.dumps(case), encoding="utf-8")
    return status


def capture_case(key: str, inputs: dict[str, bytes], expected_warnings: str) -> dict:
    """The record of one case, from a build of `inputs`."""
    case_root = WORK_ROOT / key
    source_root = case_root / "source"
    for name, data in inputs.items():
        path = source_root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    environment = os.environ | {"PYTHONNOUSERSITE": "1", "SOURCE_DATE_EPOCH": SOURCE_DATE_EPOCH}
    command = [sys.executable, str(Path(__file__).resolve()), "--build-case", str(case_root)]
    process = subprocess.run(
        command, cwd=source_root, env=environment, capture_output=True, text=True, encoding="utf-8"
    )
    if process.returncode != 0:
        raise CaptureError(f"{key}: exit {process.returncode}: {process.stderr}")
    warnings = normalize_warnings(
        (case_root / "warnings.txt").read_bytes(),
        source_root,
        output_root=case_root / "output",
        doctree_root=case_root / "doctree",
        case_root=case_root,
    )
    if warnings != expected_warnings:
        raise CaptureError(f"{key}: another warning stream:\n{warnings}")
    for line in process.stderr.splitlines():
        if ": a value of type " in line:
            print(f"{key}: {line}", file=sys.stderr)

    recorded = json.loads((case_root / "case.json").read_text(encoding="utf-8"))
    fields = ("theme_dirs", "templates_path", "all_docs", "global", "static_context", "statics", "pages")
    return {"case": key, **{field: recorded[field] for field in fields}}


def capture_oracle_case(case: dict) -> dict:
    """The record of a case of the oracle; its pages are the references."""
    key = f"{case['profile']}/{case['source_set']}/{case['case_id']}"
    inputs = {
        file["logical_path"]: (ORACLE / file["storage_path"]).read_bytes()
        for file in case["input_files"]
    }
    captured = capture_case(key, inputs, case["warnings"])
    references = {file["logical_path"]: ORACLE / file["storage_path"] for file in case["files"]}
    for page in captured["pages"]:
        if page.pop("output").encode("utf-8") != references[page["outfile"]].read_bytes():
            raise CaptureError(f"{key}: {page['outfile']} is not the reference page")
    return captured


def oracle_cases() -> list[dict]:
    """The ledger's records of ORACLE_CASES."""
    ledger = json.loads((ORACLE / "index.json").read_text(encoding="utf-8"))["cases"]
    by_key = {f"{case['source_set']}/{case['case_id']}": case for case in ledger}
    by_origin = {case["origin"]["origin_path"]: case for case in ledger}
    snippets = json.loads((ROOT / SNIPPETS).read_text(encoding="utf-8"))["cases"]
    position = {snippet["name"]: index for index, snippet in enumerate(snippets)}
    return [
        by_origin[f"{SNIPPETS}[{position[name]}]"] if "." in name else by_key[name]
        for name in ORACLE_CASES
    ]


def dump(value: object) -> str:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def render_fixture() -> str:
    if WORK_ROOT.exists():
        shutil.rmtree(WORK_ROOT)
    try:
        cases = [capture_oracle_case(case) for case in oracle_cases()]
        project = FIXTURES / LOCAL_CASE.removeprefix("local/")
        inputs = {
            path.relative_to(project).as_posix(): path.read_bytes()
            for path in sorted(project.rglob("*"))
            if path.is_file()
        }
        cases.append(capture_case(LOCAL_CASE, inputs, LOCAL_WARNINGS))
    finally:
        shutil.rmtree(WORK_ROOT.parent, ignore_errors=True)
    for case in cases:
        leaks = _find_root_leaks(dump(case).encode("utf-8"), [WORK_ROOT, ROOT])
        if leaks:
            raise CaptureError(f"{case['case']}: the capture holds the path {leaks[0]}")
    header = {**VERSIONS, "source_date_epoch": SOURCE_DATE_EPOCH}
    lines = ",\n".join(dump(case) for case in cases)
    return f'{{"header":{dump(header)},"cases":[\n{lines}\n]}}\n'


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--out", type=Path, help="write the fixture to this file")
    mode.add_argument("--check", action="store_true", help="compare the committed fixture")
    mode.add_argument("--build-case", type=Path, help=argparse.SUPPRESS)
    arguments = parser.parse_args()
    if arguments.build_case is not None:
        return build_case(arguments.build_case)

    try:
        fixture = render_fixture()
    except CaptureError as error:
        print(error, file=sys.stderr)
        return 1
    if arguments.check:
        if FIXTURE_PATH.read_bytes() != fixture.encode("utf-8"):
            print(f"{FIXTURE_PATH} differs from a new capture", file=sys.stderr)
            return 1
        return 0
    arguments.out.write_text(fixture, encoding="utf-8", newline="\n")
    cases = json.loads(fixture)["cases"]
    pages = sum(len(case["pages"]) for case in cases)
    print(f"wrote {arguments.out}: {len(cases)} cases, {pages} pages, {len(fixture.encode())} bytes")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
