#!/usr/bin/env python3
"""Generate src/confval_registry.rs and tests/fixtures/confval_units.json from Sphinx 9.1.0.

Regenerate both, or check that the committed files are what this writes, with:

    PYTHONNOUSERSITE=1 uv run --locked --python 3.12 \
        --project tools/oracle_profiles/core \
        python tools/gen_confval_registry.py (--out | --check)

The registry holds every configuration value an application of the `html`
builder registers with `extensions = []`, in registration order, then the
values each module of `sphinx.ext` adds when it is the one entry of
`extensions`, in the order of the module names.

The fixture's sections:

- `overrides`: what `-D name=value` makes of each of those first values for
  each text of `OVERRIDE_TEXTS`: the converted value and its type, or the
  record Sphinx logs, or the message of the `ConfigError` it raises.
- `checks`: the records of `check_confval_types` for a `conf.py` that gives
  each of those values each literal of `LITERALS`, then for the rows of
  `NAMED_CHECKS`. `raises` is the text of the exception the check itself
  raises, and `ended_before` the `config-inited` handler that raised before
  the check ran. An ENUM's candidates, which Sphinx prints in hash order,
  are in the order the source gives them. The rows come from `config-inited`
  alone: on 27 of them (a true `language` that is no `str`, and values of
  `locale_dirs`, `suppress_warnings` and `needs_sphinx`) a build of Sphinx
  fails before that event, and never comes to the check.

Values are PY-JSON as tools/gen_pytext_fixture.py writes it. Sections and
rows are only appended.

`--check` writes nothing; it exits 1, naming each file that is missing or
differs from what this would write.
"""

import argparse
import ast
import functools
import io
import logging
import os
import pkgutil
import re
import sys
import tempfile
import typing
from importlib.metadata import version
from pathlib import Path

# Defaults and handlers read these: the tables describe a build without them.
for _name in ("SOURCE_DATE_EPOCH", "CODE_SIGN_IDENTITY", "OTHER_CODE_SIGN_FLAGS"):
    os.environ.pop(_name, None)

import sphinx.config
import sphinx.ext
from sphinx.application import Sphinx
from sphinx.config import ENUM, Config
from sphinx.errors import ConfigError
from sphinx.util.logging import OnceFilter

from gen_pyformat_fixture import dump
from gen_pytext_fixture import py_json

EXPECTED_PYTHON = "3.12.2"
EXPECTED = {
    "sphinx": "9.1.0",
    "docutils": "0.22.4",
    "alabaster": "1.0.0",
    "jinja2": "3.1.6",
}
assert sys.version.split()[0] == EXPECTED_PYTHON, sys.version
for _name, _version in EXPECTED.items():
    assert version(_name) == _version, (_name, version(_name))

ROOT = Path(__file__).resolve().parent.parent
REGISTRY_PATH = ROOT / "src" / "confval_registry.rs"
FIXTURE_PATH = ROOT / "tests" / "fixtures" / "confval_units.json"

BASE_COUNT = 237
EXTENSION_COUNT = 159

# `type.__name__` to the variant of the Rust `PyType`.
PY_TYPES = {
    "NoneType": "NoneType",
    "bool": "Bool",
    "int": "Int",
    "float": "Float",
    "str": "Str",
    "bytes": "Bytes",
    "list": "List",
    "tuple": "Tuple",
    "dict": "Dict",
    "set": "Set",
    "frozenset": "FrozenSet",
    "function": "Function",
}

# The two ENUMs sphinx/config.py builds as it is imported, before
# `remember_order` is in place: their candidates in the source's order.
IMPORTED_ENUMS = {
    "translation_progress_classes": (True, False, "translated", "untranslated"),
    "toc_object_entries_show_parents": ("domain", "all", "hide"),
}

# The defaults that are functions. An alias returns the value of another
# setting; the others return a value of the type given, which is the one an
# empty conf.py leaves.
ALIASES = {
    "copyright": "project_copyright",
    "root_doc": "master_doc",
    "epub_title": "project",
    "epub_author": "author",
    "epub_publisher": "author",
    "epub_copyright": "copyright",
    "epub_css_files": "html_css_files",
    "epub_use_index": "html_use_index",
    "html_short_title": "html_title",
    "mathjax2_config": "mathjax_config",
    "singlehtml_sidebars": "html_sidebars",
    "autosummary_mock_imports": "autodoc_mock_imports",
}
COMPUTED = {
    "epub_basename": "str",
    "epub_language": "str",
    "html_title": "str",
    "latex_engine": "str",
    "latex_documents": "list",
    "latex_use_xindy": "bool",
    "latex_docclass": "dict",
    "man_pages": "list",
    "texinfo_documents": "list",
    "applehelp_bundle_name": "str",
    "applehelp_kb_product": "str",
    "applehelp_stopwords": "str",
    "applehelp_locale": "str",
    "applehelp_title": "str",
    "applehelp_codesign_identity": "NoneType",
    "applehelp_codesign_flags": "list",
    "devhelp_basename": "str",
    "htmlhelp_basename": "str",
    "qthelp_basename": "str",
}
# The defaults that are an object of no type of `PY_TYPES`.
OTHER_DEFAULTS = {"linkcheck_allowed_redirects"}

OVERRIDE_TEXTS = ["0", "1", "x", "5", "a,b", ""]
LITERALS = [
    "None", "True", "False", "0", "5", "1.5", "'x'", "''", "b'x'", "[]", "['a']", "()", "('a',)",
    "{}", "{'a': 1}",
]
# conf.py, the `-D` overrides, `extensions`.
NAMED_CHECKS = [
    ("html_title = 5\n", [], []),
    ("numfig_secnum_depth = 'x'\n", [], []),
    ("html_style = 5\n", [], []),
    ("html_domain_indices = 'x'\n", [], []),
    ("qthelp_theme = 5\n", [], []),
    ("html_copy_source = 1\n", [], []),
    ("applehelp_codesign_identity = 5\n", [], []),
    ("html_css_files = 'ab'\n", [], []),
    ("epub_cover = []\n", [], []),
    ("html_static_path = ()\n", [], []),
    ("epub_tocdepth = True\nnumfig_secnum_depth = True\n", [], []),
    ("epub_version = 3\n", [], []),
    ("html_codeblock_linenos_style = ['table', 'x']\n", [], []),
    ("toc_object_entries_show_parents = True\nepub_writing_mode = None\n", [], []),
    ("epub_writing_mode = 5\n", [], []),
    ("html_show_sphinx = 'yes'\nhtml_baseurl = None\nhtml4_writer = None\n", [], []),
    ("", [["latex_engine", "foo"]], []),
    ("", [["latex_documents", "x"]], []),
    ("extensions = ['sphinx.ext.autodoc']\nautodoc_member_order = 5\n", [], ["sphinx.ext.autodoc"]),
    ("mathjax_config = 5\n", [], []),
]


def remember_order():
    """Make every ENUM built from here on keep its candidates' order."""
    init = ENUM.__init__

    def ordered(self, *candidates):
        init(self, *candidates)
        self.source_order = candidates

    ENUM.__init__ = ordered


class Application:
    """An application of the `html` builder over an empty project. Making one
    points Sphinx's log handlers at its own stream: use one at a time."""

    def __init__(self, directory, extensions=()):
        (directory / "conf.py").write_text(f"extensions = {list(extensions)!r}\n", encoding="utf-8")
        (directory / "index.rst").write_text("T\n=\n", encoding="utf-8")
        self.warning = io.StringIO()
        self.app = Sphinx(
            directory, directory, directory / "_out", directory / "_doctrees", "html",
            status=io.StringIO(), warning=self.warning,
        )
        self.options = dict(self.app.config._options)

    def config(self, namespace, overrides=()):
        """A fresh configuration with the application's values."""
        config = Config(dict(namespace), dict(overrides))
        config._options = dict(self.options)
        return config

    def forget_records(self):
        self.warning.seek(0)
        self.warning.truncate()
        # A record logged `once=True` is remembered for the process's life.
        for handler in logging.getLogger("sphinx").handlers:
            for log_filter in handler.filters:
                if isinstance(log_filter, OnceFilter):
                    log_filter.messages.clear()

    def records(self):
        text = re.sub(r"\x1b\[[0-9;]*m", "", self.warning.getvalue())
        return [line.removeprefix("WARNING: ") for line in text.splitlines() if line.strip()]


def enum_order(name, valid):
    if name in IMPORTED_ENUMS:
        order = IMPORTED_ENUMS[name]
    else:
        order = valid.source_order
    if len(order) != len(valid._candidates) or set(order) != valid._candidates:
        raise SystemExit(f"{name}: the candidates are {valid!r}, not {order!r}")
    return order


def py_type(name, type_name):
    if type_name not in PY_TYPES:
        raise SystemExit(f"{name}: no PyType for {type_name}")
    return f"T::{PY_TYPES[type_name]}"


def rust_default(application, name, default):
    if callable(default):
        if name in ALIASES:
            other, sentinel = ALIASES[name], object()
            if default(application.config({other: sentinel})) is not sentinel:
                raise SystemExit(f"{name}: the default is not the value of {other}")
            return f'Alias("{other}")'
        if name not in COMPUTED:
            raise SystemExit(f"{name}: the default is a function; add it to ALIASES or COMPUTED")
        type_name = type(default(application.config({}))).__name__
        if type_name != COMPUTED[name]:
            raise SystemExit(f"{name}: the default is a {type_name}, not a {COMPUTED[name]}")
        return f"Computed({py_type(name, type_name)})"
    if name in ALIASES or name in COMPUTED:
        raise SystemExit(f"{name}: the default is no function")
    if name in OTHER_DEFAULTS:
        assert type(default).__name__ not in PY_TYPES, name
        return "Other"
    return f"Value({py_type(name, type(default).__name__)})"


def rust_enum_item(item):
    if item is None:
        return "E::None"
    if isinstance(item, bool):
        return f"E::Bool({str(item).lower()})"
    assert re.fullmatch(r"[a-z_-]+", item), item
    return f'E::Str("{item}")'


def rust_valid(name, valid):
    if valid is typing.Any:
        return "Any"
    if isinstance(valid, ENUM):
        return f"Enum(&[{', '.join(map(rust_enum_item, enum_order(name, valid)))}])"
    # `frozenset({Any})` is not checked either, but converts an override by
    # the default: no value of Sphinx's own has it.
    if typing.Any in valid:
        raise SystemExit(f"{name}: a set that holds Any has no form in ValidTypes")
    return f"Types(&[{', '.join(py_type(name, t) for t in sorted(t.__name__ for t in valid))}])"


def rust_row(application, name, extension):
    option = application.options[name]
    assert re.fullmatch(r"[a-z0-9_]+", name) and re.fullmatch(r"[a-z]*", option.rebuild), name
    return (
        f'    ConfVal {{ name: "{name}", default: {rust_default(application, name, option.default)}, '
        f'rebuild: "{option.rebuild}", valid: {rust_valid(name, option.valid_types)}, '
        f"extension: {f'Some("{extension}")' if extension else 'None'} }},\n"
    )


RUST_HEAD = '''\
//! The configuration values Sphinx 9.1.0 registers, and what it takes for
//! each. Generated by tools/gen_confval_registry.py from the options of its
//! applications; do not edit by hand.

use ConfDefault::{Alias, Computed, Other, Value};
use EnumItem as E;
use PyType as T;
use ValidTypes::{Any, Enum, Types};

/// A Python type `check_confval_types` can name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PyType {
    NoneType,
    Bool,
    Int,
    Float,
    Str,
    Bytes,
    List,
    Tuple,
    Dict,
    Set,
    FrozenSet,
    /// A function, which `linkcode_resolve` takes: no literal has it.
    Function,
}

impl PyType {
    const ALL: [PyType; 12] = [
        T::NoneType,
        T::Bool,
        T::Int,
        T::Float,
        T::Str,
        T::Bytes,
        T::List,
        T::Tuple,
        T::Dict,
        T::Set,
        T::FrozenSet,
        T::Function,
    ];

    /// `type.__name__`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            T::NoneType => "NoneType",
            T::Bool => "bool",
            T::Int => "int",
            T::Float => "float",
            T::Str => "str",
            T::Bytes => "bytes",
            T::List => "list",
            T::Tuple => "tuple",
            T::Dict => "dict",
            T::Set => "set",
            T::FrozenSet => "frozenset",
            T::Function => "function",
        }
    }

    /// The type of that name.
    pub(crate) fn of(name: &str) -> Option<PyType> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// `type.__bases__` without `object`.
    pub(crate) fn bases(self) -> &'static [PyType] {
        match self {
            T::Bool => &[T::Int],
            _ => &[],
        }
    }
}

/// The registered default, as `convert_overrides` and the type check read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfDefault {
    /// A value of this type (`NoneType` for `None`).
    Value(PyType),
    /// A function that returns the value of another setting (`copyright`:
    /// `project_copyright`).
    Alias(&'static str),
    /// A function that returns a value of this type whatever the
    /// configuration holds.
    Computed(PyType),
    /// An object of no type above (`linkcheck_allowed_redirects`' sentinel).
    Other,
}

/// A candidate of an `ENUM`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EnumItem {
    Str(&'static str),
    Bool(bool),
    None,
}

/// What a value may be besides one of the default's type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ValidTypes {
    /// `Any`: nothing is checked and an override stays text
    /// (`source_suffix`).
    Any,
    /// The types listed, sorted by name; empty for `frozenset()`.
    Types(&'static [PyType]),
    /// `ENUM(...)`, the candidates in the order the source gives them.
    Enum(&'static [EnumItem]),
}

/// A configuration value.
#[derive(Debug)]
pub(crate) struct ConfVal {
    pub(crate) name: &'static str,
    pub(crate) default: ConfDefault,
    /// The rebuild category: `""`, `"env"`, `"html"`, or a builder's.
    #[allow(dead_code)] // 5b-T41: the html rebuild category of the .buildinfo hash
    pub(crate) rebuild: &'static str,
    pub(crate) valid: ValidTypes,
    /// `None`: registered in every build. `Some(module)`: registered when
    /// `extensions` holds the module.
    pub(crate) extension: Option<&'static str>,
}

/// The values a build with these `extensions` registers, each once: the
/// order Sphinx's type check and its override warnings follow. Those of the
/// extensions come after the others, in the table's order (Sphinx's is that
/// of `extensions`).
pub(crate) fn registered_values(
    extensions: &[String],
) -> impl Iterator<Item = &'static ConfVal> + '_ {
    let mut seen = std::collections::HashSet::new();
    REGISTRY
        .iter()
        .filter(|row| match row.extension {
            None => true,
            Some(module) => extensions.iter().any(|loaded| loaded == module),
        })
        .filter(move |row| seen.insert(row.name))
}

/// The row of `name` that a build with these `extensions` registers, and its
/// rank among [`registered_values`].
pub(crate) fn registered(name: &str, extensions: &[String]) -> Option<(usize, &'static ConfVal)> {
    registered_values(extensions)
        .enumerate()
        .find(|(_, row)| row.name == name)
}
'''


def rust_static(doc, name, item, rows):
    return f"\n{doc}#[rustfmt::skip]\npub(crate) static {name}: &[{item}] = &[\n{''.join(rows)}];\n"


def generate_registry(directory):
    """The text of src/confval_registry.rs."""
    base = Application(directory)
    names = list(base.options)
    if len(names) != BASE_COUNT:
        raise SystemExit(f"{len(names)} values without an extension, not {BASE_COUNT}")
    rows = [rust_row(base, name, None) for name in names]
    modules = sorted(f"sphinx.ext.{m.name}" for m in pkgutil.iter_modules(sphinx.ext.__path__))
    for module in modules:
        application = Application(directory, [module])
        rows += [rust_row(application, name, module) for name in application.options if name not in base.options]
    if len(rows) != BASE_COUNT + EXTENSION_COUNT:
        raise SystemExit(f"{len(rows) - BASE_COUNT} values of extensions, not {EXTENSION_COUNT}")
    return (
        RUST_HEAD
        + rust_static(
            "/// Every value Sphinx 9.1.0 registers: those of a build with `extensions =\n"
            "/// []`, in registration order, then those each `sphinx.ext` module adds, in\n"
            "/// the order of the module names and of registration.\n",
            "REGISTRY", "ConfVal", rows,
        )
        + rust_static(
            "/// The modules whose values [`REGISTRY`] holds under `extension`.\n",
            "KNOWN_EXTENSIONS", "&str", [f'    "{module}",\n' for module in modules],
        )
    )


def override_row(application, name, text):
    application.forget_records()
    row = {"name": name, "value": text, "converted": None, "type": None, "record": None, "error": None}
    try:
        value = getattr(application.config({}, {name: text}), name)
    except ConfigError as error:
        return {**row, "error": str(error)}
    records = application.records()
    if records:
        [record] = records
        return {**row, "record": record}
    return {**row, "converted": py_json(value), "type": type(value).__name__}


def source_ordered(application, record):
    """`record` with an ENUM's candidates in the source's order."""
    match = re.match(r"The config value `(\w+)` has to be a one of (frozenset\(\{.*?\}\)), but ", record)
    if not match:
        return record
    name, printed = match.groups()
    valid = application.options[name].valid_types
    assert printed == str(valid._candidates), record
    ordered = ", ".join(map(repr, enum_order(name, valid)))
    return record.replace(printed, f"frozenset({{{ordered}}})", 1)


def check_rows(directory, extensions, inputs):
    """One row per (conf.py, overrides) of `inputs`."""
    application = Application(directory, extensions)
    listeners = application.app.events.listeners["config-inited"]
    failed = []

    def noting(handler):
        @functools.wraps(handler)
        def call(*args):
            try:
                return handler(*args)
            except Exception:
                failed.append(handler.__name__)
                raise

        return call

    listeners[:] = [listener._replace(handler=noting(listener.handler)) for listener in listeners]
    # In the order `emit` calls them.
    handlers = [listener.handler.__name__ for listener in sorted(listeners, key=lambda one: one.priority)]
    check = handlers.index("check_confval_types")

    rows = []
    for conf, overrides in inputs:
        namespace = {
            node.targets[0].id: ast.literal_eval(node.value) for node in ast.parse(conf).body
        }
        # As `_read_conf_py` leaves it.
        if namespace.get("language", "en") is None:
            namespace["language"] = "en"
        application.forget_records()
        failed.clear()
        config = application.config(namespace, overrides)
        application.app.config = config
        raises = ended_before = None
        try:
            config._report_override_warnings()
            application.app.events.emit("config-inited", config)
        except Exception as error:
            if not failed:
                raise
            [handler] = failed
            if handler == "check_confval_types":
                raises = str(error.__cause__)
            elif handlers.index(handler) < check:
                ended_before = handler
        rows.append({
            "conf": conf,
            "overrides": overrides,
            "extensions": extensions,
            "records": [
                source_ordered(application, record)
                for record in application.records()
                if record.startswith("The config value")
            ],
            "raises": raises,
            "ended_before": ended_before,
        })
    return rows


def generate_fixture(directory):
    """The text of tests/fixtures/confval_units.json."""
    application = Application(directory)
    names = list(application.options)
    overrides = [override_row(application, name, text) for name in names for text in OVERRIDE_TEXTS]
    inputs = [(f"{name} = {literal}\n", [], []) for name in names for literal in LITERALS] + NAMED_CHECKS
    checks = [None] * len(inputs)
    for extensions in ([], ["sphinx.ext.autodoc"]):
        chosen = [at for at, row in enumerate(inputs) if row[2] == extensions]
        rows = check_rows(directory, extensions, [inputs[at][:2] for at in chosen])
        for at, row in zip(chosen, rows, strict=True):
            checks[at] = row
    assert None not in checks
    fixture = {
        "header": {"generator": "tools/gen_confval_registry.py", "python": EXPECTED_PYTHON, **EXPECTED},
        "overrides": overrides,
        "checks": checks,
    }
    return dump(fixture) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--out", action="store_true", help="write the two files")
    mode.add_argument("--check", action="store_true", help="write nothing; exit 1 on any difference")
    args = parser.parse_args()

    remember_order()
    with tempfile.TemporaryDirectory(prefix="confval-") as directory:
        directory = Path(directory).resolve()
        wanted = {
            REGISTRY_PATH: generate_registry(directory).encode("ascii"),
            FIXTURE_PATH: generate_fixture(directory).encode("ascii"),
        }

    status = 0
    for path, content in wanted.items():
        name = path.relative_to(ROOT).as_posix()
        if args.out:
            path.write_bytes(content)
        elif not path.is_file():
            print(f"missing: {name}", file=sys.stderr)
            status = 1
        # A Windows checkout may hold CRLF line ends.
        elif path.read_bytes().replace(b"\r\n", b"\n") != content:
            print(f"differs: {name}", file=sys.stderr)
            status = 1
    return status


if __name__ == "__main__":
    sys.exit(main())
