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

A chained assignment of a literal (`version = release = '1.0'`) sets every
name.

Every other construct the parser cannot evaluate (function calls,
`os.environ`, f-strings, `sys.path` manipulation, arithmetic, `+=`,
`.append()`, `del`) is dropped with a notice that names the line. For a value
the HTML build follows (`html_theme`, `release`, `copyright`, `project` and
the like) an assignment that cannot be evaluated also says what the build
uses instead and how to set the value; for any other name the notice names the
statement. An `import` is skipped without a notice, unless it binds the name of
a value the HTML build follows (`from m import html_title`):

```
NOTICE: conf.py:4: sphinx-ultra cannot evaluate html_theme; the build uses Sphinx's default for it; set the value with -D html_theme=<value>
NOTICE: conf.py:5: unsupported value for 'my_name' dropped (unsupported expression): os.environ['X']
```

These notices go to stderr but are **not** part of the warning stream: they
are not counted toward `-W`, not written to the `-w` file, and not hidden by
`RUST_LOG`. Executing a
dynamic `conf.py` inside the project's virtualenv is the M5 Python sidecar.

Because the file is read and not run, a `conf.py` that raises an exception
or does not parse as Python does not stop the build by itself: what the
reader understands is used, the rest is dropped as above, and the build can
exit 0. `sphinx-build` exits 2 for such a file. Where the reader can tell, a
notice says so: `Sphinx cannot load this conf.py (<reason>) and stops with a
configuration error; sphinx-ultra builds with the values it can read`. It
recognizes nine shapes: a NUL byte; a string literal, or a bracket, that is
never closed; a closing bracket without an opening one, or of the wrong kind;
an unexpected indent; a block without an indented body; an unindent that
matches no outer level; and a `raise` at the top level. It does not recognize:

- any other syntax error (`x = = 1`, `print 'x'`, inconsistent tabs, …);
- a `NameError`, a failing import, `sys.exit()`, an exception a call raises,
  an `assert`, a `setup` that cannot be called;
- a `raise` in a block, a function or a one-line compound statement, or one
  followed by a non-ASCII character;
- an indentation error in a file whose indentation holds a tab, a form feed or
  a backslash continuation;
- a coding line Python rejects, and anything but a NUL byte in a file whose
  coding line names an encoding other than UTF-8, ASCII or Latin-1.

A `conf.py` that is not UTF-8 stops the build (exit 2; exit 1 in the native
subcommand).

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
| `project`, `version`, `release`, `copyright`, `author`, `language` | Metadata; `project`/`version` go into `objects.inv`'s header. A project without a name is `Project name not set`, and `version` and `release` default to empty, as in Sphinx, in both CLI modes. A number as `project`, `version`, `release` or `copyright` in `conf.py` stops the build with exit 2, as it crashes Sphinx. `language = None` prints Sphinx's warning and falls back to `en`; an empty `language` stops the build with exit 2 (`ValueError: Empty module name`), as in Sphinx; any other language than `en` prints a notice, because interface strings, the search language and dates stay English. `language` picks image language variants (`figure_language_filename` at its default) and `\|today\|`'s format, which is English-only | 0.1 / 0.6 / wave 5a-1 |
| `today`, `today_fmt` | The `\|today\|` substitution: `today` verbatim, else the date formatted with `today_fmt`. `SOURCE_DATE_EPOCH` is read as Python's `float()` and `int()` read it; a value Sphinx cannot read, and `%U` or `%W` in `today_fmt`, stop the build with exit 2, as Sphinx crashes | wave 5a-1 / 5a-2 |
| `suppress_warnings` | Warning types (`ref`, `ref.ref`, `docutils`, `toc.not_included`, `misc.highlighting_failure`, …) whose records are dropped before they are printed or counted, as in Sphinx | wave 5a-1 |
| `show_warning_types` | Print the ` [type.subtype]` suffix on records that have one (default on) | wave 5a-1 |
| `keep_warnings` | Keep docutils' `system_message`s in the doctree, as `FilterSystemMessages` does | wave 5a-1 |
| `primary_domain` | The domain bare object directives and roles resolve in (default `py`) | wave 5a-1 |
| `highlight_language` | The language of a code block that names none (default `default`: Python, or plain text where the code does not read as Python). Which names are highlighted: [below](#highlighted-languages) | wave 5a-1 / 5b-3 |
| `highlight_options` | Options of the lexers, by language: `{'python': {'tabsize': 4}}` ([below](#highlighted-languages)) | wave 5b-3 |
| `trim_doctest_flags` | Whether comments such as `# doctest: +SKIP` are left out of the page (default on) | wave 5a-1 |
| `smartquotes`, `smartquotes_action`, `smartquotes_excludes` | Sphinx's `SmartQuotes` transform: on by default (only `False` turns it off), what it educates (default `qDe`), and the languages and builders it skips (default `ja`, `zh_CN`, `zh_TW`; `man`, `text`, matched as substrings as Sphinx matches them) | wave 5a-2 |
| `default_role` | The role of bare interpreted text in every document, as `.. default-role::` sets it per document | wave 5a-2 |
| `rst_prolog`, `rst_epilog` | Text read before and after every document, as Sphinx inserts it; must be string literals (above) | wave 5a-2 |
| `manpages_url` | Where the `manpage` role links a page, formatted as Python's `str.format` formats it | wave 5a-2 |
| `math_number_all`, `math_eqref_format`, `math_numfig`, `math_numsep` | Equation numbering and the text of `:eq:` references (formatted as Python formats it) | wave 5a-2 |
| `root_doc` / `master_doc` | Root of the toctree graph. One setting, as in Sphinx: conf.py's `master_doc` wins over its `root_doc`, `-D master_doc` over both, and `-D root_doc` yields to a `master_doc`. In sphinx-build mode a read that did not find the root stops with Sphinx's error (exit 2), and a project rooted at `index` that has a `contents` document and no `index` falls back to `contents` with Sphinx's warning | 0.5 / wave 5a-2 |
| `source_suffix` | Which files are documents (default `.rst`; a string, a list or a dict, in the dict's order), in both CLI modes. A `-D` value is one suffix. A suffix mapped to a type other than `restructuredtext` stops the build once discovery finds a document of that type, with a configuration error naming it | wave 5a-2 |
| `include_patterns`, `exclude_patterns` | Source discovery, with Sphinx 9.1's exact pattern semantics ([SPHINX_PATTERNS_COMPATIBILITY.md](SPHINX_PATTERNS_COMPATIBILITY.md)); `include_patterns = []` discovers nothing | 0.4 / wave 5a-2 |
| `html_static_path`, `html_extra_path` | Copied as Sphinx copies them: the files of `html_static_path` into the output's `_static/`, those of `html_extra_path` into the output root. A `_static` directory that `html_static_path` does not name is not copied. Files ending in `.jinja` or `_t` below `html_static_path` are rendered as templates ([below](#static-templates)). An entry that does not exist, or that lies in the output directory, warns as in Sphinx; `None`, a number or bytes stops the build (exit 2). Both are excluded from discovery | wave 5a-2 / 5b-1 |
| `templates_path` | Where pages and static templates find the project's templates; excluded from discovery and never copied. Templates in it replace or extend the theme's ([page templates](#page-templates)) | wave 5a-2 / 5b-2 |
| `html_theme`, `html_theme_options` | `alabaster` (the default) and `basic` are built in and render the pages, with the theme's options. **Any other theme is replaced by `alabaster`** with its default options: a notice says so, and `html_theme_options` is ignored. `.buildinfo` still hashes the theme and the options you configured, as Sphinx does. An empty name stops the build (exit 2), as in Sphinx. An option that `alabaster` or `basic` does not have warns `unsupported theme option '...' given`, which counts toward `-W`. A theme option that is a yes/no value is read by Python's truth in most places, so the string `'false'` is true: write `False` | wave 5b-1 / 5b-2 |
| `html_logo`, `html_favicon` | The file is copied into `_static/` and linked from the pages; a value that is neither a file nor a URL is dropped with Sphinx's warning | wave 5b-1 |
| `pygments_style` | Selects `_static/pygments.css`: the styles of alabaster, `sphinx` and `none` are built in. Another style that Pygments has prints a notice and the theme's own is used; a plain name that Pygments does not have stops the build (exit 2), as in Sphinx | wave 5b-1 |
| `source_encoding` | Encoding of files inserted by `include`/`literalinclude` (default `utf-8-sig`); a non-UTF-8 value prints Sphinx's deprecation warning | 0.5 |
| `numfig`, `numfig_format`, `numfig_secnum_depth` | Figure/table/code-block numbering, captions and `:numref:` rendering (`numfig_format` and explicit titles formatted as Python's `str.format`/`%` format them). A caption needs the `%s` form (`{'figure': 'Fig. %s'}`): an entry `%` cannot apply to the number, such as `'Fig. {number}'`, stops the build with exit 2, as it crashes Sphinx | 0.5 / wave 5b-2 |
| `nitpicky`, `nitpick_ignore`, `nitpick_ignore_regex` | Reference-resolution strictness. A `nitpick_ignore_regex` entry in syntax the `regex` crate does not support (look-around, back-references) ignores nothing and prints a notice | 0.4 / 0.5 |
| `intersphinx_mapping`, `intersphinx_disabled_reftypes`, `intersphinx_resolve_self`, `intersphinx_cache_limit`, `intersphinx_timeout` | Intersphinx, validated with Sphinx's own `ConfigError` texts | 0.5 |
| `tls_verify`, `tls_cacerts`, `user_agent` | The HTTP settings used when fetching inventories | 0.5 |
| `maximum_signature_line_length`, `python_maximum_signature_line_length`, `python_trailing_comma_in_multi_line_signatures`, `python_display_short_literal_types`, `python_use_unqualified_type_names`, `toc_object_entries`, `toc_object_entries_show_parents`, `add_function_parentheses`, `add_module_names`, `strip_signature_backslash` | Object-signature rendering and toc entries for `py:*` objects | 0.5 |
| `modindex_common_prefix` | `py-modindex` grouping | 0.5 |
| `validate_directives` | Run the built-in directive/role validators in the native `build` subcommand (default on; set it in a YAML or JSON file). Always off in sphinx-build mode, which prints docutils' and Sphinx's own diagnostics instead | 0.4 / wave 5a-1 |
| `fail_on_warning` | Same as `-W` | 0.1 |
| `parallel_jobs` | Read-phase parallelism (`-j`) | 0.1 |
| `doctree_dir` | Cache directory (`-d`) | 0.4 |
| `max_cache_size_mb`, `cache_expiration_hours` | Cache retention | 0.4 |
| `tags` | Tags (with `-t`) that `.. only::` expressions are evaluated against, beside the builder's `html`, `format_html` and `builder_html`; also hashed into `.buildinfo` | 0.6 / wave 5a-1 |
| `html_context` | Variables of the page and static templates; hashed into `.buildinfo`. Its `css_files` and `script_files` entries are ignored with a notice | 0.5 / wave 5b-1 |
| `extensions` | Not loaded. `searchindex.js` lists those of `sphinx.ext.intersphinx`, `sphinx.ext.todo` and `sphinx.ext.viewcode` it names, the modules of Sphinx with an `env_version`, as Sphinx does; the settings of the `sphinx.ext` modules it names are accepted and type-checked | — |

### Keys that shape a page

Read since M2 wave 5b-2, with Sphinx's effect:

| Key | Effect |
|---|---|
| `html_title`, `html_short_title` | The title of the site in `<title>` and in the page frame |
| `html_style`, `html_css_files`, `html_js_files` | The style sheets and scripts a page links. An empty name stops the build (exit 2), as in Sphinx |
| `html_sidebars` | The sidebar templates by page pattern; two patterns for one page warn |
| `html_show_copyright`, `html_show_sphinx`, `html_show_sourcelink` | What the footer and the sidebar show |
| `html_copy_source`, `html_sourcelink_suffix` | Whether `_sources/` is written, and the ending of its files (`.txt`). A suffix that could lead out of the output directory stops the build |
| `html_show_search_summary` | Whether search results show a summary |
| `html_use_index`, `html_domain_indices` | Whether `genindex.html` and the domain index pages (`py-modindex.html`) are written |
| `html_permalinks`, `html_permalinks_icon` | The links beside headings, captions, signatures and glossary terms |
| `html_last_updated_fmt`, `html_last_updated_use_utc` | The date a page was built, where the theme shows it |
| `html_baseurl` | The canonical link of a page |
| `html_compact_lists` | Whether the paragraphs of a simple list lose their `<p>` |
| `html_secnumber_suffix` | The text after a section number. A `%` conversion in it stops the build at the first numbered link, as it crashes Sphinx |
| `html_scaled_image_link` | Whether a scaled image links to the file |
| `mathjax_path`, `mathjax_options`, `mathjax_inline`, `mathjax_display`, `mathjax3_config`, `mathjax4_config` | Math for MathJax: the script a page with math loads (a name without `://` is looked up under `_static/`), the attributes of its tag, the delimiters (two strings each) and the configuration written before it. An empty `mathjax_path`, a list of fewer than two delimiters or an option that is no string stops the build, as in Sphinx |
| `html_math_renderer` | `mathjax` is the only renderer. Another one of Sphinx's own (`imgmath`, with `sphinx.ext.imgmath` loaded) gives a notice, and math is written for MathJax. Any other name stops the build, also that of a renderer an extension from outside Sphinx registers |
| `html_codeblock_linenos_style` | Where the line numbers of a code block stand: `inline` (the default), before each line, or `table`, in a column of their own. Another string prints Sphinx's warning and is read as `table`; a number stops the build, as in Sphinx (wave 5b-3) |
| `html_output_encoding` | UTF-8 only: another value prints a notice and pages are written as UTF-8 |

The `download` role copies its file to `_downloads/<hash of the path>/<name>`,
and images are copied to `_images/`. For an image pattern (`name.*`) the page
takes the first of SVG, PNG, GIF and JPEG. alabaster's `sidebar_collapse` and
`sidebar_includehidden`, and `basic`'s `globaltoc_collapse`,
`globaltoc_includehidden` and `globaltoc_maxdepth`, shape the sidebar's
toctree. A warning about a toctree entry prints once more for each page whose
sidebar shows the entry, as in Sphinx.

Keys that sphinx-ultra **does not support** print one line, `NOTICE: <key> is
not supported by sphinx-ultra and is ignored`, when a project uses them:
`html_additional_pages`, `html_split_index`, `html_use_opensearch`,
`html_file_suffix`, `html_link_suffix`, `html_search_language`,
`html_search_options`, `html_search_scorer`, `mathjax_config`,
`mathjax2_config`, `mathjax_config_path`, `trim_footnote_reference_space`,
`show_authors`, `option_emphasise_placeholders` and `locale_dirs`.
`html_theme_path` has a line of its own: themes outside the binary are not
loaded. A notice is outside the warning stream.

These values **stop the build**: a `template_bridge`, which sphinx-ultra
cannot load, and, as in Sphinx, a true `html4_writer`, an unknown
`html_math_renderer`, a string where `html_sidebars` needs a list, and an
`html_last_updated_fmt` with `%U` or `%W`.

Sphinx's `config-inited` checks run after loading, and their records print in
the order Sphinx's handlers run: an `html_css_files` or `html_js_files` entry
of the wrong shape is dropped with `invalid css_file: ..., ignored` (or
`js_file`; the css record can print twice, as in Sphinx); an `html_logo` or
`html_favicon` that is neither a file under the configuration directory nor
a URL is dropped with Sphinx's warning; the type of every setting is checked
(below), and the value set of `toc_object_entries_show_parents` and the like;
a `source_suffix` of the wrong type is
Sphinx's `ConfigError`; an unknown `primary_domain` warns; and a value Sphinx
crashes on (a non-string `source_suffix` item, an unreadable
`SOURCE_DATE_EPOCH`, or a value that conf.py's `setup()` or a `config-inited`
handler deletes or augments so that Sphinx crashes) stops the build with exit
2 after the records before it.

**Types.** sphinx-ultra checks every setting Sphinx registers, its other
builders' and those of the `sphinx.ext` modules in `extensions` included, as
`check_confval_types` does: `html_title = 5` prints ``The config value
`html_title' has type `int'; expected `str'.``, which counts toward `-W`. The
setting then has its default, or the value itself where Sphinx prints it (a
title). The check covers values that `conf.py` sets with a top-level literal.
It is silent, although Sphinx may warn, for a value set in a block or by `+=`,
for a value that a later statement only names (`print(html_title)`), and for a
value set before a statement that uses `exec`, `eval`, `compile`,
`__import__`, `globals` or the like as code: in a file with `re.compile(...)` or
`__import__('pkg').__version__`, only the values after that line are checked.

**Links.** A symbolic link in the source tree to a directory the search for
documents is already inside is not followed: `NOTICE: document discovery:
'<path>' is a link to a directory that is being read and is not followed`.

### Highlighted languages

Code blocks, doctest blocks, `literalinclude` and the `code` role are
highlighted as Sphinx 9.1.0 does it with Pygments 2.21.0, for these languages:

| Code | Names |
|---|---|
| Python | `python`, `py`, `python3`, `py3`, `default`; `sage`, `bazel`, `starlark`, `pyi` |
| Python console session | `pycon`, `pycon3`, `python-console`; also a block in one of the first five names above, in lower case, that starts with `>>>` |
| Python traceback | `pytb`, `py3tb` |
| C | `c` |
| plain text | `text`, `none` |

- **`default`** highlights a block as Python if Pygments' lexer finds no error in
  it, and shows it as plain text without a warning if it does. A block that names
  `python` and holds such an error prints `Lexing literal_block '...' as "python" resulted in an
  error at token: '...'. Retrying in relaxed mode.` and is highlighted as far as
  possible.
- **Any other language Pygments has** (`bash`, `json`, `yaml`, `cpp`, …) shows
  plain text, and a `NOTICE:` line names it once per build. Line numbers,
  emphasized lines and captions work. The code is not checked, so a warning Sphinx
  prints about an error in it is missing.
- **`guess`** shows plain text with a notice: sphinx-ultra does not guess.
- **A name Pygments does not have** shows plain text and prints Sphinx's warning
  `Pygments lexer name '...' is not known`.

Both warnings have the type `misc.highlighting_failure`. They count for `-W`;
`suppress_warnings = ['misc.highlighting_failure']` silences them. `default`,
`pycon3`, `none` and `guess` are Sphinx's own names and must be in lower case; upper
and lower case are the same in all others, but `Python` does not switch to the
console session for a block that starts with `>>>`.

`highlight_options` holds a dict of options for each language. The old form, one
dict of options without a language, belongs to `highlight_language`, as in Sphinx.
These options have an effect:

- `stripnl`, `stripall`, `ensurenl` and `tabsize`, for every language;
- `filters: ['raiseonerror']`, in a highlighted language: an error in the code stops
  the build;
- for `c`: `stdlibhighlighting`, `c99highlighting`, `c11highlighting` and
  `platformhighlighting`.

A value that Pygments refuses (`'tabsize': 'x'`) stops the build with exit 2 at the
first block of that language, as in Sphinx. Any other option has no effect and
prints a notice, `sphinx-ultra ignores the lexer option '...'`; `python3: False` of
`pycon` and Pygments' other filters are among them. No notice is printed for
`encoding` and `inencoding`, for `python3` of another language than `pycon`, which
change nothing in Sphinx either, and for the options of a language without a lexer
here, whose own notice is printed instead.

### Page templates

A template in `templates_path` with the name of a theme template replaces it,
and `{% extends "!layout.html" %}` extends the original, as in Sphinx. Pages see
Sphinx's variables and functions (`pathto`, `hasdoc`, `toctree`, …), the
`theme_<option>` values, `html_context` and `-A`.

Templates run in sphinx-ultra's own engine, not in Jinja2. A template it cannot
render stops the build (exit 2; exit 1 in the native subcommand) with an error
that names the template, the line and the construct. The ones a project is likely to meet:

- the filters `center`, `filesizeformat`, `forceescape`, `pprint`, `random`,
  `round`, `tojson`, `truncate`, `urlencode`, `urlize`, `wordcount`, `wordwrap`
  and `xmlattr`;
- the functions `lipsum`, `joiner` and `cycler`;
- Python methods of strings and lists, such as `'a,b'.split(',')`;
- a syntax the engine lacks: `{% print x %}`, `{{ +1 }}`, `{{ 1, 2 }}`;
- `{% from 'x.html' import m %}` where the macro `m` holds a `{% block %}`;
- a template that does not exist, which also stops Sphinx.

Under a theme that is not built in, `html_sidebars` may name a template only
that theme has: it is left out, with one notice per name. A project template
that extends or includes a template of that theme stops the build.

### Static templates

A file whose name ends in `.jinja` or `_t` (the old spelling), in a directory
of `html_static_path` or named there directly, is rendered and written
without that ending, as in Sphinx. It sees the global template variables,
such as `project`, `release` and `theme_<option>`, and what `html_context` and
`-A` set, and it can include templates of `templates_path` and of the
built-in themes.

Templates run in sphinx-ultra's own engine, not in Jinja2. In a directory, a
template with a syntax error, or one that includes a template that does not
exist, prints Sphinx's `Failed to copy a file in html_static_file` warning
and the build goes on without the file. This holds for a syntax the engine lacks
too, though Sphinx writes such a file. A template with a filter, a function or a
Python method that sphinx-ultra lacks (`{{ project.startswith('P') }}`) stops the
build with an error that names the template, the line and the construct. A few
constructs render differently; they are listed in
[IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md#known-divergences-from-sphinx-910-m2-wave-5b).

### What the copy leaves out

`exclude_patterns` applies below an entry of `html_static_path` or
`html_extra_path`, matched against the path below that entry, as in Sphinx.
So `_build` does not match a `_build` directory inside an `html_extra_path`
entry; `**/_build` does. Without it, two output directories in one source
tree copy each other. For safety, and unlike Sphinx, the copy does not enter
a file-system root, the output directory, a directory it is already inside
(a link cycle), or a place it writes to; it prints a `NOTICE` that names the
entry instead.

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
  setting`. A bool key takes `0` or `1`, as in Sphinx: `-D numfig=true` is
  a configuration error (exit 2). A number Python cannot read warns and is
  ignored. Every setting Sphinx registers is accepted, those of its other
  builders and of the `sphinx.ext` modules in `extensions` included. Another
  name, sphinx-ultra's own keys among them (`fail_on_warning`, `tags`,
  `parallel_jobs`, `doctree_dir`, `validate_directives`: use `-W`, `-t`, `-j`,
  `-d`), warns with sphinx-build's text and counts toward
  `-W`. `-D rst_prolog`, `-D rst_epilog` and `-D source_suffix` replace a
  conf.py value the reader cannot evaluate (above). The remaining differences
  are listed in
  [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md#known-divergences-from-sphinx-910-m2-wave-5a-2).
  Where an extension sphinx-ultra does not know may register the name, or
  `extensions` could not be evaluated, it is ignored with a notice instead.
- `-A name=value` sets an `html_context` entry; a value Python's `int()`
  reads is stored as a number, as Sphinx stores it. Page and static templates
  see it.
- `-t TAG` defines a tag. `.. only::` expressions are evaluated against the
  tags and the builder's `html`, `format_html` and `builder_html`, and the tags
  reach the `.buildinfo` hash.
- `-n` sets `nitpicky`.

## YAML / JSON schema

A YAML or JSON file holds this crate's own keys and Sphinx's, at the top
level. Everything is optional.

- A top-level key named as a value of Sphinx's HTML build is read as
  `conf.py`'s: it configures the build, enters the `.buildinfo` hash, and the
  files `html_static_path` and `html_extra_path` name are copied. This holds
  for keys the example below leaves out too, such as
  `html_last_updated_fmt` or `html_sidebars`.
- A `null` is an unset value for the keys the example below shows with it,
  except for `language`, where it prints Sphinx's `language = None` warning.
  For a key that holds a list or a dict it can be an error: leave the key out.
- The nested `output:`, `theme:` and `optimization:` tables of earlier
  versions are still accepted but have no effect. Each of their keys prints
  a line such as `NOTICE: output.html_theme is not read by sphinx-ultra`;
  set `html_theme` at the top level instead.
- A repeated key is an error in a YAML file.
- The entries of a dict in a JSON file are read in sorted order, not in the
  file's. Use YAML or `conf.py` where the order of a setting's entries
  matters.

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
highlight_options: {}         # {python: {tabsize: 4}}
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

# Theme: alabaster or basic; any other name is built with alabaster
html_theme: "alabaster"
html_theme_options: {}        # {page_width: "1100px"}

# Copied to _static/ and to the output root; excluded from discovery
html_static_path: ["_static"] # an entry that does not exist warns
html_extra_path: []
templates_path: ["_templates"]

# HTML keys
html_css_files: []
html_js_files: []
html_logo: null               # copied to _static/
html_favicon: null            # copied to _static/
html_title: null
html_context: {}
extensions: []                # listing an extension has no effect yet
```

The repository's own [`sphinx-ultra.yaml`](../sphinx-ultra.yaml) and
[`examples/basic/sphinx-ultra.yaml`](../examples/basic/sphinx-ultra.yaml) are
loaded by a unit test, so they always parse against the current schema.

## Cache invalidation

A blake3 fingerprint of the loaded configuration is stored in the cache
directory. Any change to a content-bearing key empties the cache and triggers
a full read, once the build's set-up succeeded; the cache deletes only the
entries it wrote, and keeps the intersphinx inventory cache, as Sphinx keeps
it. The first build with wave 5a-2 is such a change for every project, and so
is the first build with wave 5b-1. A new version of sphinx-ultra can also change
the format of the saved doctrees and environment, as wave 5b-3 did; the first build
with it reads every document again. A `copyright` that holds `%Y` changes with
the year, so such a project is read in full once each January.
`-W`/`fail_on_warning`, `-n`/`nitpicky` and the order of `html_context`
entries are excluded from the fingerprint, because they change diagnostics,
not output.
