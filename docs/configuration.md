# Configuration

sphinx-ultra reads a Sphinx `conf.py` (a declarative subset), or its own
YAML/JSON file, and accepts `-D` overrides on the command line. This page
lists what is parsed, what the build actually consumes today, and the YAML
schema. Status per key is taken from the audited
[IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md).

## Discovery order

1. `conf.py` in the source directory (or the directory given with `-c`)
2. `sphinx-ultra.yaml`
3. `sphinx-ultra.yml`
4. `sphinx-ultra.json`
5. Built-in defaults

In sphinx-build mode one of the first four must exist (exit 2 otherwise). In
native mode `--config FILE` selects a file explicitly: `.py` goes through the
`conf.py` parser, anything else through serde. Every YAML/JSON field is
optional; a partial file loads over the defaults.

## `conf.py`: parsed, not executed

No Python interpreter runs. A logical-statement scanner and a Python literal
parser read assignments (plain, annotated as in `x: str = '...'`, and each
statement of a `;`-joined line) of:

- strings, including raw, bytes and other prefixed strings, triple-quoted
  strings and adjacent-string concatenation, with CPython 3.12's escapes
  (octal, `\x`, `\u`, `\U`, a backslash before a line break; an unknown
  escape keeps its backslash; `\N{...}` and a lone surrogate are not
  evaluated);
- integers and floats in Python 3.12's decimal grammar (digit separators,
  exponents), booleans, `None`;
- lists, tuples and dicts, nested to 200 levels and multi-line, with
  comments.

A name a `def` or `class` body assigns is local to it, as in Python, unless
that body declares it `global`. A UTF-8 byte order mark before the first
statement is skipped.

Every other construct the parser cannot evaluate (`import`, function calls,
`os.environ`, f-strings, `sys.path` manipulation, arithmetic, `+=`,
`.append()`, `del`) is dropped with a notice that names the line:

```
conf.py:4: unsupported value for 'html_theme' dropped (unsupported expression): os.environ.get(...)
```

These notices go to stderr (with a log prefix) but are **not** part of the
warning stream: they are not counted toward `-W` and not written to the `-w`
file. Executing a dynamic `conf.py` inside the project's virtualenv is the M5
Python sidecar.

Two readings differ from Python's on real projects. The header of a
top-level `if`, `try` or `else` block is dropped with a notice, and every
assignment under it is read as unconditional, the last one in the file
winning. And a dropped `+=`, `.append()` or `del` leaves the earlier value in
place.

**Three keys must evaluate.** `rst_prolog`, `rst_epilog` and `source_suffix`
change every document, so a value the reader cannot evaluate (any of the
constructs above, a name, a chained assignment, an assignment inside a block,
an attribute, item or `setattr` that names the key, a change through
`app.config` in `setup()`; a top-level `+=` of a literal to a value of its own
type the reader holds, a string to a string or a list or tuple to one of its
kind, is evaluated) is never dropped: the build stops with a configuration
error that names the key and the line, exit 2 in sphinx-build mode:

```
Configuration error!

    sphinx.errors.ConfigError: cannot evaluate rst_epilog (conf.py, line 81: unsupported expression): sphinx-ultra reads conf.py without running it, so rst_prolog and rst_epilog must be string literals; set it with -D rst_epilog=... to build without editing conf.py
```

`-D rst_prolog=...`, `-D rst_epilog=...` or `-D source_suffix=...` replaces
the value and builds the project as Sphinx builds it, unless conf.py sets an
attribute of that name (`app.config.rst_epilog = ...` in `setup()`), an item
of that name on any object but `globals()`, `vars()` or `locals()`, or calls
`setattr` with it (Sphinx stores those where an override does not reach them;
the message then asks for an edit of conf.py, and the build stops with `-D`
too). The native `build` subcommand, which takes no `-D`, exits 1 with the
same message naming the sphinx-build form of the command (`sphinx-ultra
SOURCEDIR OUTPUTDIR -D rst_epilog=...`). An item assigned to a plain top-level
dict literal (`html_context['rst_prolog'] = ...`) binds no key. A true value
that is no string (`rst_prolog = 1`) gets Sphinx's type warning and fails the
first document read with exit 2, as Sphinx crashes; a false one (`0`, `[]`,
`b''`) only warns; a non-empty `bytes` value is the configuration error.

A `docutils.conf` next to `conf.py` is not read. When one exists, sphinx-build
mode prints `NOTICE: docutils.conf is not read by sphinx-ultra: <path>` on
stderr, again outside the warning stream.

Every assignment that parses is kept as its literal in `conf_values`, which is
what the `.buildinfo` config hash is computed from (so the hash matches
`sphinx-build`'s even for keys the build does not otherwise use).

## Keys the build consumes

| Key | Effect | Since |
|---|---|---|
| `project`, `version`, `release`, `copyright`, `author`, `language` | Metadata; `project`/`version` go into `objects.inv`'s header. `version` and `release` default to empty, as in Sphinx. `language` picks image language variants (`figure_language_filename` at its default) and `\|today\|`'s format, which is English-only | 0.1 / 0.6 / wave 5a-1 |
| `today`, `today_fmt` | The `\|today\|` substitution: `today` verbatim, else the date formatted with `today_fmt`. `SOURCE_DATE_EPOCH` is read as Python's `float()` and `int()` read it; a value Sphinx cannot read, and `%U` or `%W` in `today_fmt`, stop the build with exit 2, as Sphinx crashes | wave 5a-1 / 5a-2 |
| `suppress_warnings` | Warning types (`ref`, `ref.ref`, `docutils`, `toc.not_included`, …) whose records are dropped before they are printed or counted, as in Sphinx | wave 5a-1 |
| `show_warning_types` | Print the ` [type.subtype]` suffix on records that have one (default on) | wave 5a-1 |
| `keep_warnings` | Keep docutils' `system_message`s in the doctree, as `FilterSystemMessages` does | wave 5a-1 |
| `primary_domain` | The domain bare object directives and roles resolve in (default `py`) | wave 5a-1 |
| `highlight_language`, `trim_doctest_flags` | The `literal_block` language stamp (`HighlightLanguageTransform`) and the doctest-flag trimming | wave 5a-1 |
| `smartquotes`, `smartquotes_action`, `smartquotes_excludes` | Sphinx's `SmartQuotes` transform: on by default (only `False` turns it off), what it educates (default `qDe`), and the languages and builders it skips (default `ja`, `zh_CN`, `zh_TW`; `man`, `text`, matched as substrings as Sphinx matches them) | wave 5a-2 |
| `default_role` | The role of bare interpreted text in every document, as `.. default-role::` sets it per document | wave 5a-2 |
| `rst_prolog`, `rst_epilog` | Text read before and after every document, as Sphinx inserts it; must be string literals (above) | wave 5a-2 |
| `manpages_url` | Where the `manpage` role links a page, formatted as Python's `str.format` formats it | wave 5a-2 |
| `math_number_all`, `math_eqref_format`, `math_numfig`, `math_numsep` | Equation numbering and the text of `:eq:` references (formatted as Python formats it) | wave 5a-2 |
| `root_doc` / `master_doc` | Root of the toctree graph. One setting, as in Sphinx: conf.py's `master_doc` wins over its `root_doc`, `-D master_doc` over both, and `-D root_doc` yields to a `master_doc`. In sphinx-build mode a read that did not find the root stops with Sphinx's error (exit 2), and a project rooted at `index` that has a `contents` document and no `index` falls back to `contents` with Sphinx's warning | 0.5 / wave 5a-2 |
| `source_suffix` | Which files are documents (default `.rst`; a string, a list or a dict, in the dict's order), in both CLI modes. A `-D` value is one suffix. A suffix mapped to a type other than `restructuredtext` stops the build once discovery finds a document of that type, with a configuration error naming it | wave 5a-2 |
| `include_patterns`, `exclude_patterns` | Source discovery, with Sphinx 9.1's exact pattern semantics ([SPHINX_PATTERNS_COMPATIBILITY.md](SPHINX_PATTERNS_COMPATIBILITY.md)); `include_patterns = []` discovers nothing | 0.4 / wave 5a-2 |
| `templates_path`, `html_static_path`, `html_extra_path` | Excluded from discovery, as Sphinx's `find_files` excludes them (the HTML builder's paths). Their files are not copied as Sphinx copies them: every build copies the source directory's `_static/` into the output's `_static/` and its `_templates/` into the output's `_templates/`, whatever these keys say, and no other directory they name (Sphinx copies the `html_static_path` directories into `_static/` and the `html_extra_path` directories into the output root, and never copies templates) | wave 5a-2 |
| `source_encoding` | Encoding of files inserted by `include`/`literalinclude` (default `utf-8-sig`); a non-UTF-8 value prints Sphinx's deprecation warning | 0.5 |
| `numfig`, `numfig_format`, `numfig_secnum_depth` | Figure/table/code-block numbering and `:numref:` rendering (`numfig_format` and explicit titles formatted as Python's `str.format`/`%` format them since wave 5a-2) | 0.5 |
| `nitpicky`, `nitpick_ignore`, `nitpick_ignore_regex` | Reference-resolution strictness. A `nitpick_ignore_regex` entry in syntax the `regex` crate does not support (look-around, back-references) ignores nothing and prints a notice | 0.4 / 0.5 |
| `intersphinx_mapping`, `intersphinx_disabled_reftypes`, `intersphinx_resolve_self`, `intersphinx_cache_limit`, `intersphinx_timeout` | Intersphinx, validated with Sphinx's own `ConfigError` texts | 0.5 |
| `tls_verify`, `tls_cacerts`, `user_agent` | The HTTP settings used when fetching inventories | 0.5 |
| `maximum_signature_line_length`, `python_maximum_signature_line_length`, `python_trailing_comma_in_multi_line_signatures`, `python_display_short_literal_types`, `python_use_unqualified_type_names`, `toc_object_entries`, `toc_object_entries_show_parents`, `add_function_parentheses`, `add_module_names`, `strip_signature_backslash` | Object-signature rendering and toc entries for `py:*` objects | 0.5 |
| `modindex_common_prefix` | `py-modindex` grouping | 0.5 |
| `validate_directives` | Run the built-in directive/role validators in the native `build` subcommand (default on; `-D validate_directives=0` disables). Always off in sphinx-build mode, which prints docutils' and Sphinx's own diagnostics instead | 0.4 / wave 5a-1 |
| `fail_on_warning` | Same as `-W` | 0.1 |
| `parallel_jobs` | Read-phase parallelism (`-j`) | 0.1 |
| `doctree_dir` | Cache directory (`-d`) | 0.4 |
| `max_cache_size_mb`, `cache_expiration_hours` | Cache retention | 0.4 |
| `tags` | Tags (with `-t`) that `.. only::` expressions are evaluated against, beside the builder's `html`, `format_html` and `builder_html`; also hashed into `.buildinfo` | 0.6 / wave 5a-1 |
| `html_context` | Only hashed into `.buildinfo` (no templates yet) | 0.5 |
| `extensions` | Not loaded; listed for the `.buildinfo` hash only | — |

Keys that are **parsed and hashed into `.buildinfo` but otherwise inert**
until the HTML writer and theme engine land: `html_theme`,
`html_theme_options`, `html_css_files`, `html_js_files`,
`html_logo`, `html_favicon`, `html_title`, `html_short_title`,
`html_show_copyright`, `html_show_sphinx`, `html_copy_source`,
`html_show_sourcelink`, `html_sourcelink_suffix`, `html_use_index`,
`html_use_opensearch`, `html_last_updated_fmt`, `html_style`. `extensions`
is inert too: no extension is loaded.

Sphinx's `config-inited` checks run after loading, and their records print in
the order Sphinx's handlers run: an `html_logo` or `html_favicon` that is
neither a file under the configuration directory nor a URL is dropped with
Sphinx's warning; `include_patterns`, `exclude_patterns`, `templates_path`,
`rst_prolog`, `rst_epilog`, `smartquotes`, `smartquotes_excludes` and the two
`*_signature_line_length` keys are type-checked the way `check_confval_types`
checks them (a `-D` string value for a `*_signature_line_length` key warns and
leaves the key unset, as it does under Sphinx), and so is the value set of
`toc_object_entries_show_parents`; a `source_suffix` of the wrong type is
Sphinx's `ConfigError`; an unknown `primary_domain` warns; and a value Sphinx
crashes on (a non-string `source_suffix` item, an unreadable
`SOURCE_DATE_EPOCH`, or a value that conf.py's `setup()` or a `config-inited`
handler deletes or augments so that Sphinx crashes) stops the build with exit
2 after the records before it.

## Overrides on the command line

```bash
sphinx-ultra docs _build -D project="My Docs" -D numfig=1 -D exclude_patterns=_build,drafts \
                          -D html_context.version=2.0 -A theme_color=blue -t draft -n
```

- `-D key=value` is converted as Sphinx's `convert_overrides` converts it:
  a list value is split on `,` without trimming; a dotted key reaches an
  item of a dict setting (`-D html_context.name=value`,
  `-D smartquotes_excludes.builders=man`) and nothing else, so
  `-D output.html_theme=furo` is ignored with no record, as in Sphinx; a
  dict setting given whole warns `cannot override dictionary config
  setting`. The bool keys added in wave 5a (`smartquotes`, `keep_warnings`,
  `math_numfig`, `math_number_all`, `trim_doctest_flags`) take Sphinx's `0`
  or `1`; the older bool keys still accept `true`/`false`, where Sphinx exits
  2. Keys that Sphinx keeps duplicated (`html_theme`/`theme.name`,
  `templates_path`/`template_dirs`, `html_static_path`/`static_dirs`) are
  synced. An unknown key warns with sphinx-build's text and counts toward
  `-W`. `-D rst_prolog`, `-D rst_epilog` and `-D source_suffix` replace a
  conf.py value the reader cannot evaluate (above). The remaining differences
  are listed in
  [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md#known-divergences-from-sphinx-910-m2-wave-5a-2).
- `-A name=value` sets an `html_context` entry; a value Python's `int()`
  reads is stored as a number, as Sphinx stores it.
- `-t TAG` defines a tag. `.. only::` expressions are evaluated against the
  tags and the builder's `html`, `format_html` and `builder_html`, and the tags
  reach the `.buildinfo` hash.
- `-n` sets `nitpicky`.

## YAML / JSON schema

The native schema is this crate's `BuildConfig`, not the `conf.py` key set:
the `output`, `theme` and `optimization` sections are nested. Everything is
optional.

```yaml
# Project metadata
project: "My Documentation"
version: "1.0"          # default: "" (Sphinx's default)
release: "1.0.0"
copyright: "2026, My Company"
author: "Me"
language: "en"
root_doc: "index"

# Discovery
source_suffix: ".rst"         # or [".rst", ".txt"], or {".rst": "restructuredtext"}
include_patterns: ["**"]
exclude_patterns: ["_build/**", "drafts/**"]
source_encoding: "utf-8-sig"

# Build behaviour
parallel_jobs: 8              # default: number of cores
fail_on_warning: false
validate_directives: true     # native build only; off in sphinx-build mode
nitpicky: false
nitpick_ignore: []            # [["py:class", "object"]]
nitpick_ignore_regex: []
doctree_dir: null             # default: OUTPUT/.sphinx-ultra-cache
max_cache_size_mb: 500
cache_expiration_hours: 24

# Warning stream and reading
suppress_warnings: []         # ["docutils", "ref.ref", ...]
show_warning_types: true
keep_warnings: false
primary_domain: "py"          # null: no default domain
highlight_language: "default"
trim_doctest_flags: true
today: ""
today_fmt: null               # default: "%b %d, %Y"
tags: []                      # also -t; evaluated by .. only::
smartquotes: true
smartquotes_action: "qDe"
smartquotes_excludes:
  languages: ["ja", "zh_CN", "zh_TW"]
  builders: ["man", "text"]
default_role: null
rst_prolog: null
rst_epilog: null
manpages_url: null

# Numbering
numfig: false
numfig_format: {}             # {figure: "Fig. %s", table: "Table %s", code-block: "Listing %s"}
numfig_secnum_depth: 1
math_number_all: false
math_eqref_format: null       # null: "({number})"
math_numfig: true
math_numsep: "."

# Intersphinx
intersphinx_mapping: {}       # {python: ["https://docs.python.org/3", [null]]}
intersphinx_disabled_reftypes: ["std:doc"]
intersphinx_resolve_self: ""
intersphinx_cache_limit: 5    # days; negative = never refresh
intersphinx_timeout: null
tls_verify: true
tls_cacerts: null             # a path, or {host: path}
user_agent: null

# Object signatures (py domain)
maximum_signature_line_length: null
python_maximum_signature_line_length: null
python_trailing_comma_in_multi_line_signatures: true
python_display_short_literal_types: false
python_use_unqualified_type_names: false
toc_object_entries: true
toc_object_entries_show_parents: "domain"
add_function_parentheses: true
add_module_names: true
strip_signature_backslash: false
modindex_common_prefix: []

# Excluded from discovery; copied only as the key table says
html_static_path: ["_static"]
html_extra_path: []
templates_path: ["_templates"]

# HTML keys: parsed and hashed into .buildinfo, inert until the HTML writer
html_css_files: []
html_js_files: []
html_logo: null
html_favicon: null
html_title: null
html_context: {}
extensions: []                # listing an extension has no effect yet

# Nested sections (inert until the HTML writer / theme engine)
output:
  html_theme: "sphinx_rtd_theme"
  syntax_highlighting: true
  highlight_theme: "github"
  search_index: true
  minify_html: false
  compress_output: false
theme:
  name: "sphinx_rtd_theme"
  options: {}
  custom_css: []
  custom_js: []
optimization:
  parallel_processing: true
  incremental_builds: true
  document_caching: true
  image_optimization: false
  asset_bundling: false
```

The repository's own [`sphinx-ultra.yaml`](../sphinx-ultra.yaml) and
[`examples/basic/sphinx-ultra.yaml`](../examples/basic/sphinx-ultra.yaml) are
loaded by a unit test, so they always parse against the current schema.

## Cache invalidation

A blake3 fingerprint of the loaded configuration is stored in the cache
directory. Any change to a content-bearing key empties the cache and triggers
a full read, once the build's set-up succeeded; the cache deletes only the
entries it wrote, and keeps the intersphinx inventory cache, as Sphinx keeps
it. The first build with wave 5a-2 is such a change for every project. `-W`/`fail_on_warning`, `-n`/`nitpicky` and the order of
`html_context` entries are excluded from the fingerprint, because they change
diagnostics, not output.
