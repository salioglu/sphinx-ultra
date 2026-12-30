<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
  <img src="assets/logo.svg" width="168" alt="sphinx-ultra: a sphinx in profile with speed streaks">
</picture>

# sphinx-ultra

**`sphinx-build`, reimplemented in Rust.**<br>
Parity is verified against real Sphinx 9.1 output, one oracle at a time.

[![Crates.io](https://img.shields.io/crates/v/sphinx-ultra.svg?logo=rust)](https://crates.io/crates/sphinx-ultra)
[![Downloads](https://img.shields.io/crates/d/sphinx-ultra.svg)](https://crates.io/crates/sphinx-ultra)
[![docs.rs](https://img.shields.io/docsrs/sphinx-ultra?logo=docs.rs)](https://docs.rs/sphinx-ultra)
[![CI](https://github.com/salioglu/sphinx-ultra/actions/workflows/ci.yml/badge.svg)](https://github.com/salioglu/sphinx-ultra/actions/workflows/ci.yml)
[![Coverage](https://codecov.io/gh/salioglu/sphinx-ultra/branch/main/graph/badge.svg)](https://codecov.io/gh/salioglu/sphinx-ultra)
[![MSRV](https://img.shields.io/badge/MSRV-1.85-orange.svg?logo=rust)](https://github.com/salioglu/sphinx-ultra/blob/main/Cargo.toml)
[![License: MIT, with third-party parts](https://img.shields.io/badge/license-MIT%20%2B%20third--party-blue.svg)](#license)
[![Sponsor](https://img.shields.io/badge/sponsor-%E2%9D%A4-ff69b4?logo=github)](https://github.com/sponsors/salioglu)

[Install](#install) · [Quick start](#quick-start) · [What works today](#what-works-today) · [How parity is verified](#how-parity-is-verified) · [Roadmap](#roadmap) · [Documentation](#documentation) · [Contributing](#contributing)

</div>

---

> **Pre-1.0. Not yet a replacement for `sphinx-build` in production.**
>
> Everything *behind* the page is real and oracle-verified: a docutils-fidelity
> RST parser, docutils' and Sphinx's read transforms, a persisted build
> environment with the toctree graph, numbering, the std, Python, citation and
> math domains, intersphinx, and Sphinx's own warnings and docutils' diagnostics,
> printed as `sphinx-build` prints them. Since 0.6.0 the build also writes
> `searchindex.js`, `objects.inv` and `.buildinfo` in Sphinx 9.1's formats.
> The `_static/` directory is Sphinx's too, for the `alabaster` and `basic`
> themes, and so are the pages: each document's page, `genindex.html`,
> `search.html` and the domain index pages come from the resolved doctree and
> equal Sphinx's in 1,684 of 1,688 oracle projects. Code in Python, Python
> console sessions and tracebacks, C and plain text is highlighted as Sphinx
> highlights it; **code in any other language is plain text**, and a notice names
> the language. There is no Markdown, extension support or sphinx-needs yet. A
> project with any other `html_theme` is built with `alabaster` in its place, and
> a notice says so. See
> [What works today](#what-works-today) and
> [docs/IMPLEMENTATION_STATUS.md](docs/IMPLEMENTATION_STATUS.md), which is
> audited file-and-line against the binary.

## Why

Sphinx is the standard for Python and hardware/automotive documentation, and
it is slow on large trees: tens of minutes for tens of thousands of pages, and
a full rebuild whenever `conf.py` moves. sphinx-ultra is a from-scratch Rust
implementation of the same pipeline with one rule: **compatibility is verified,
never claimed.** Every "Sphinx-compatible" statement in this repository is
backed by a differential test against the real `sphinx-build` 9.1.0 or
docutils 0.22.4, run from a pinned environment and committed as a fixture.

The 1.0 target is a drop-in `sphinx-build -b html` with sphinx-needs built in,
the five most used themes, the most used extensions, and parallel, incremental
builds that are 10–100× faster. The plan is in
[docs/ROADMAP.md](docs/ROADMAP.md).

## Install

**From crates.io** (Rust 1.85 or newer):

```bash
cargo install sphinx-ultra --locked
```

**Prebuilt binaries** for Linux (x86_64 glibc and musl, aarch64), macOS
(x86_64, Apple Silicon) and Windows (x86_64) are attached to every
[GitHub release](https://github.com/salioglu/sphinx-ultra/releases/latest),
each with a `.sha256` checksum. On Linux and macOS the install script
downloads the right archive, verifies the checksum and installs to
`~/.local/bin`:

```bash
curl -fsSL https://raw.githubusercontent.com/salioglu/sphinx-ultra/main/scripts/install.sh | sh
```

**From source:**

```bash
git clone https://github.com/salioglu/sphinx-ultra.git
cd sphinx-ultra
cargo build --release          # binary at target/release/sphinx-ultra
```

## Quick start

sphinx-ultra accepts `sphinx-build`'s argument shape, so a quickstart
`Makefile` works by swapping the binary name:

```bash
# Classic sphinx-build style
sphinx-ultra docs _build/html -b html

# Make-mode, what `make html` runs: output goes to _build/html
sphinx-ultra -M html docs _build

# Overrides, nitpicky mode, fresh environment, quiet, all cores, warnings as errors
sphinx-ultra docs _build -D project=MyDocs -n -E -q -j auto -W -w warnings.log
```

Supported: positional `SOURCEDIR OUTPUTDIR`, `-b html`, `-M html`/`-M clean`,
`-c`, `-d`, `-D`, `-A`, `-t`, `-n`, `-q`, `-E`, `-a`, `-T`, `-j N|auto`, `-W`,
`--keep-going`, `-w FILE`, repeatable `-v`. Other builders and make-mode
targets exit 2 with an explicit message. Exit codes follow sphinx-build: 0 on
success (docutils ERROR records included, as in Sphinx; an unreadable document
is skipped with Sphinx's warning), 1 on `-W` with warnings, 2 on usage and
configuration errors and on every input that crashes Sphinx 9.1.0. One
difference: a source file that is not valid UTF-8 exits 1, where Sphinx
crashes with exit 2.
Warnings go to stderr as `sphinx-build` prints them, and to the `-w` file.
sphinx-build mode is incremental by default.

The native interface is also available:

```bash
sphinx-ultra build --source docs --output _build --jobs 8 --incremental
sphinx-ultra clean --output _build
sphinx-ultra stats --source docs
```

`clean` and `build --clean` remove only a directory a build wrote, and refuse
one that holds a repository or sources
([the rule](docs/getting-started.md#cleaning)).

Configuration is auto-detected in this order: `conf.py` (a declarative subset
is parsed, not executed), `sphinx-ultra.yaml`, `.yml`, `.json`, then defaults.
Details are in [docs/configuration.md](docs/configuration.md); a tour of the
CLI is in [docs/getting-started.md](docs/getting-started.md).

## What works today

Status after M2 wave 5b (unreleased), established by tracing the
binary's call graph and running it. Every row marked *verified* has a committed
differential fixture generated from the pinned upstream toolchain.

| Subsystem | Status | Verified by |
|---|---|---|
| **RST parsing** — docutils block + inline grammar, the docutils body directives, Sphinx's directives and roles (`toctree`, `versionadded`, `code-block`, `only`, `math`, `index`, `glossary`, the `py:*` and std object directives, …) | ✅ Working | 830 docutils + 791 Sphinx read-phase cases, zero divergence; since wave 5a-2 also Sphinx's roles and custom roles, `rst_prolog`/`rst_epilog`, the structure directives (`contents`, `sectnum`, `meta`, `header`, `footer`, `target-notes`, `title`) and Sphinx's extra directives (`productionlist`, `tabularcolumns`, `centered`, `acks`, …) |
| **Read transforms** — docutils' and Sphinx's (targets, substitutions, footnotes and citations, auto-numbering, `docinfo`, glossary sorting, smart quotes, section numbering, `contents`, target notes, …) in Sphinx's order; the persisted doctree is Sphinx's post-read tree | ✅ Working (wave 5a) | the 791 Sphinx cases, their 114-case smart-quotes variant and the HTML oracle's 829 docutils snippets compared post-read and resolved, zero divergence; a 100-case read-state oracle (ids, registries, warnings), no row open |
| **Build environment** — persisted `BuildEnvironment`, toctree graph and relations, `numfig` numbering, toctree consistency warnings (missing or excluded entries, orphans, multiple parents, circular toctrees), body toctree resolution, Sphinx's outdated-document computation | ✅ Working | 50-project / 139-document environment oracle, every resolved doctree and warning stream byte-for-byte |
| **std, citation and math domains + cross-references** — labels, glossary terms, `option`/`envvar`/`confval`, citations, equations, `:ref:`/`:numref:`/`:doc:`/`:term:`/`:any:`/`:eq:`, nitpicky mode, Sphinx's dangling-reference warnings | ✅ Working | environment oracle |
| **Python domain** — all fourteen `py:*` directives with a real signature grammar (`ast.unparse` port, PEP 695), doc fields, `:py:*:` resolution, `py-modindex` data, the bare `.. function::` spellings `primary_domain` routes to `py` | ✅ Working | environment oracle, 125 py signature/config cases |
| **`include` / `literalinclude`** — full option sets incl. `:pyobject:`, `:diff:`, `:dedent:`; included files tracked as rebuild dependencies; a missing or circular include reported as docutils reports it | ✅ Working | environment oracle |
| **intersphinx** — `intersphinx_mapping` validation, local and HTTPS inventories with TLS options and an on-disk cache, `:external:` roles | ✅ Working | 12-file `objects.inv` oracle |
| **`searchindex.js`, `objects.inv`, `.buildinfo`** — Sphinx 9.1 formats: a port of `IndexBuilder` with the Snowball English stemmer, the inventory writer, `stable_hash` config/tag hashes | ✅ Working (0.6.0) | 25k-word stemming fixture; artifacts compared against `sphinx-build` for every HTML fixture |
| **Incremental builds** — blake3 config fingerprint, per-document doctrees, dependency-driven invalidation | ✅ Working | end-to-end CLI suite |
| **Warnings and exit codes** — Sphinx's texts and `[type.subtype]` categories, docutils' reporter records in Sphinx's record grammar and order, `suppress_warnings`, `show_warning_types`, `-W`, `-w`, `--keep-going` | ✅ Working (records since wave 5a-1) | environment oracle (full warning stream), the warning stream and exit class of the 1,688 runnable core HTML-oracle cases and of the 3 that crash Sphinx (3 warning streams open, all of the C and C++ domains), CLI suite |
| **Directive and role validation** — 10 + 10 built-in validators | ⚠️ Native `build` only | off in sphinx-build mode, which prints docutils' and Sphinx's own diagnostics instead |
| **Index pages** — `genindex.html`, `search.html`, `py-modindex.html` | ✅ Working (wave 5b-2) | environment oracle for the data, the core HTML oracle for the pages, no difference; no split index, no OpenSearch file |
| **`conf.py`** — read, not run: strings and numbers as CPython 3.12 reads them, booleans, nested lists/dicts/tuples, string concatenation, annotated and `;`-joined assignments; an unsupported construct is dropped with a notice naming its line, except for `rst_prolog`, `rst_epilog` and `source_suffix`, where it is a configuration error (exit 2; 1 in the native subcommand) that `-D` rescues in sphinx-build mode | ⚠️ Partial | CLI suite; dynamic values need the Python sidecar (M5) |
| **HTML pages** — Sphinx's body markup, page frame, sidebar toctree, relations, `_sources/`, `_images/`, `_downloads/` | ✅ Working (wave 5b) | every page of the 1,688 runnable core HTML-oracle cases is compared in each test run; one differs, inside a block of Ruby code |
| **Code highlighting** — a port of Pygments' lexers for Python, Python console sessions, Python tracebacks, C and plain text, with line numbers, emphasized lines, `highlight_options` and Sphinx's lexer warnings | ⚠️ Five lexers (wave 5b-3) | 977 cases against Pygments 2.21.0 and Sphinx, no difference; any other language is plain text in Sphinx's wrapper, with a notice |
| **Static files** — `_static/` of the `alabaster` and `basic` themes, `html_static_path` (templates included), `html_extra_path`, logo and favicon | ✅ Working (wave 5b-1) | the static files of every runnable core HTML-oracle case, no difference |
| **Themes and templates** | ⚠️ Partial | Sphinx's own `basic` and alabaster templates are built in and render every page, with the project's own `templates_path`; any other `html_theme` is built with alabaster, with a notice; Jinja2 constructs the engine lacks stop the build with an error that names them |
| **Markdown / MyST** | 🔴 Not yet | a `.md` file is a document only if `source_suffix` names `.md`, and then the build stops with a configuration error naming it |
| **Extensions, autodoc, sphinx-needs** | 🔴 Not yet | listing an extension has no effect; a constraint engine exists as a library |
| **Other builders (`dirhtml`, `latex`, …), live-reload server** | 🔴 Not yet | roadmap M3 and M7 |

Eight gaps are worth knowing before you point sphinx-ultra at a real project:

- **Only the themes `alabaster` and `basic` exist.** Any other `html_theme`
  is built with alabaster in its place and `html_theme_options` is ignored. A
  `NOTICE:` line on stderr says so; it does not fail `-W`. A sidebar only the
  other theme has is left out, with a notice; a project template that extends
  a template of that theme stops the build.
- **Code is highlighted in five kinds only**: Python, Python console sessions,
  Python tracebacks, C and plain text, under
  [all their names](docs/configuration.md#highlighted-languages). A block in
  another language (`bash`, `json`, `yaml`, …) shows plain text; line numbers,
  emphasized lines and captions still work. A `NOTICE:` line names each such
  language once per build and does not fail `-W`. Sphinx's warning about an error
  in such code is missing, so a `-W` build can pass here and fail in Sphinx.
- **Some HTML settings are ignored, with a notice**: `html_additional_pages`,
  `html_split_index`, `html_use_opensearch`, `html_file_suffix` and
  [a few more](docs/configuration.md#keys-the-build-consumes). A `language`
  other than `en` keeps English interface strings and search.
- **Images** scaled with `:scale:` get their size from PNG, GIF, JPEG and SVG
  files only, and `:loading: embed` links the image instead of embedding it.
- **`rst_prolog`, `rst_epilog` and `source_suffix` must be literals.**
  `conf.py` is read, not run, so a value it computes (an f-string, a call,
  `.format()`, a change in `setup()`) stops the build with a configuration
  error naming the key; `-D rst_epilog=...` (or the key concerned) builds the
  project without editing `conf.py`, except when conf.py sets the key as an
  attribute (`app.config.rst_epilog = ...` in `setup()`), as an item of an
  object other than `globals()`, `vars()` or `locals()`, or with `setattr`,
  where the message asks for an edit of `conf.py`. Seven of the nine measured
  real-world projects that set a prolog or epilog stop here. Two other blind
  spots of the reader: assignments in a top-level `if`/`try` block are all
  read, the last one winning, and `+=`/`.append()`/`del` on other keys are
  dropped with a notice.
- **Extensions are not loaded**, so their directives and roles print
  docutils' `Unknown directive type` / `Unknown interpreted text role`
  errors.
- **A warm build writes every page again**, one after another: consistency,
  cross-reference and image warnings print on every build, where
  `sphinx-build -b html` prints them only for the documents it rewrites, so a
  warm `-W` build with a dangling reference fails where Sphinx's passes (M2
  wave 5c).
- **References into the `c`, `cpp`, `js` and `rst` domains are counted, not
  resolved**, until those domains land (M5).

Every known difference from Sphinx 9.1.0 is listed, by owner, in
[docs/IMPLEMENTATION_STATUS.md](docs/IMPLEMENTATION_STATUS.md#known-divergences-from-sphinx-910-m2-wave-5b).

## How parity is verified

Each layer of the pipeline has its own oracle: a Python generator runs the
pinned upstream (`sphinx==9.1.0`, `docutils==0.22.4`, `sphinx-needs==8.5.0`)
from a locked environment, records what it produces, and a Rust test replays
the same input through sphinx-ultra and compares byte-for-byte. The fixtures
are committed, so the tests need no Python; one CI job runs the generators again
and fails if a committed file changes.

| Oracle | Cases | Compares |
|---|---|---|
| docutils doctree | 830 | pseudo-XML of the parse layer |
| Sphinx read phase | 791 | pseudo-XML of the post-read doctree, after Sphinx's directives, roles and read transforms |
| Sphinx read phase, smart quotes on | 114 | the same, with Sphinx's `SmartQuotes` transform |
| docutils snippets under Sphinx | 829 | the post-read and the dummy-resolved doctree of the HTML oracle's docutils cases |
| Read state | 100 | the ids `set_id` hands out, the node registries, the final parser position, the warning stream |
| Smart-quotes units | 2,292 entries | docutils 0.22.4's `educate_quotes`/`educate_tokens`, quote sets per language, tag normalization |
| Python formatting units | 4,879 entries | CPython 3.12.2's `str.format`, `format_map`, `%`, `int()`, `float()` and float `repr` |
| Build environment | 50 projects, 139 documents | `tocs`, relations, numbering, std and py registries, index entries, resolved doctrees, the full warning stream |
| Pattern matching | 881 | `sphinx.util.matching` verdicts for `include_patterns` / `exclude_patterns` |
| `objects.inv` | 12 inventories | header bytes and decoded records, both directions |
| English search terms | 25,000 words | Snowball stem and final indexed term |
| Template engine | 487 templates, 17 captured builds | Jinja2 3.1.6's output for Sphinx's template environment; Sphinx's own pages and static files from the contexts it passed |
| Pygments | 977 cases, 1,019 source files | token streams, formatted HTML and Sphinx's `PygmentsBridge` with its warnings; the token streams of the source files by digest, in a test that runs on demand |
| **HTML output** | 1,691 core + 142 sphinx-needs projects | the whole output tree, `searchindex.js`, `objects.inv`, `needs.json`, warnings, exit class. Every test run on Linux and macOS builds the 1,688 runnable core cases and compares each output file, the warning stream and the exit status; what still differs is listed in two strict tables (1 and 3 rows). 1,684 cases are equal in everything |

The test suite is 2,393 tests across 15 targets, green in CI on Linux and
Windows, and on a macOS machine; the macOS CI job runs when a hosted runner is
available. Regeneration commands and the exemption tables (every known gap is
pinned so that fixing it fails a test until the entry is removed) are in
[docs/testing.md](docs/testing.md).

## Performance

No end-to-end numbers are published yet. Documents are read in parallel;
pages are written one after another, all of them on every build. Corpus-based
benchmarks with regression gates arrive after the HTML writer (roadmap M2 wave
5c and M7).

## Architecture

```mermaid
flowchart LR
    subgraph read["read (parallel, rayon)"]
        A[discover sources<br/>include/exclude patterns] --> B[docutils-fidelity<br/>RST parser]
        B --> R[read transforms<br/>in Sphinx's order]
        R --> C[doctree IR<br/>bincode-persisted]
    end
    subgraph merge["merge (sorted docname order)"]
        C --> D[BuildEnvironment<br/>tocs · std/py/citation/math domains · index · dependencies]
    end
    subgraph resolve["resolve"]
        D --> E[toctree graph · numbering<br/>xref resolution · intersphinx]
        E --> F[Sphinx-format warnings]
    end
    subgraph write["write"]
        E --> G[searchindex.js · objects.inv · .buildinfo]
        E --> H[HTML pages<br/>index pages · images · downloads]
        V[vendored themes<br/>project static files] --> S[_static/]
        V --> H
    end
    O1[(docutils oracle)] -.pins.-> B
    O4[(Sphinx read oracles)] -.pin.-> R
    O2[(Sphinx env oracle)] -.pins.-> D
    O3[(HTML oracle)] -.pins.-> F
    O3 -.pins.-> G
    O3 -.pins.-> S
    O3 -.pins.-> H
```

The crate is one binary plus a library (`sphinx_ultra`) whose modules mirror
the subsystems above: `rst/` and `doctree/` (parser and IR), `transforms/`
(the read transforms), `diagnostics.rs` (the warning stream), `env/` (the
environment, toctree, numbering, std, py, citation and math domains,
genindex, objects),
`py/` (signature grammar), `intersphinx/`, `search.rs`, `inventory.rs`,
`html/` (the page writer, themes, the template engine, static files),
`highlight/` (the port of Pygments and of Sphinx's highlighter),
`builder.rs` (the pipeline) and `config.rs` / `python_config.rs`. `vendor/`
holds the theme files of Sphinx and alabaster, unmodified and embedded in the
binary. API docs are on [docs.rs](https://docs.rs/sphinx-ultra).

## Roadmap

| Milestone | Theme | Status |
|---|---|---|
| M1 | Honest, solid core: trustworthy CLI, exit codes, cache, patterns | ✅ shipped in 0.4.0 |
| M2 | A real doctree: parser, environment, domains, `include`, search/inventory artifacts, the HTML writer | 🟡 waves 1–4.5 shipped (0.4.1–0.6.0); wave 5 in three stages: 5a read-side parity (done), **5b the HTML writer and alabaster** (done: templates, static files, pages and highlighted code), 5c builders and the golden corpus |
| M3 | Themes and search: sphinx-rtd-theme, furo, pydata, book (alabaster and `search.html` moved into M2 wave 5b) | ⬜ |
| M4 | Extensions wave 1, native: mathjax, copybutton, extlinks, autosectionlabel, todo, graphviz, mermaid, sphinx-design, napoleon, … | ⬜ |
| M5 | Python bridge: dynamic `conf.py`, autodoc, autosummary, myst-parser | ⬜ |
| M6 | sphinx-needs, first-class | ⬜ |
| M7 | Production: benchmarks, i18n, LaTeX/EPUB/man builders, live reload, 1.0 | ⬜ |

The full plan, with the theme and extension support matrices and the testing
strategy, is [docs/ROADMAP.md](docs/ROADMAP.md).

## Documentation

| Document | What it covers |
|---|---|
| [docs/getting-started.md](docs/getting-started.md) | Installation, both CLI modes, a first build, troubleshooting |
| [docs/configuration.md](docs/configuration.md) | `conf.py` subset, the YAML/JSON schema, `-D` overrides, which keys the build consumes |
| [docs/IMPLEMENTATION_STATUS.md](docs/IMPLEMENTATION_STATUS.md) | Audited status of every subsystem with evidence and known divergences |
| [docs/testing.md](docs/testing.md) | The oracles, how to regenerate fixtures, how to run the HTML differential |
| [docs/ROADMAP.md](docs/ROADMAP.md) | Milestones, support matrices, risks |
| [docs/SPHINX_PATTERNS_COMPATIBILITY.md](docs/SPHINX_PATTERNS_COMPATIBILITY.md) | `include_patterns` / `exclude_patterns` semantics |
| [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) · [docs/RELEASING.md](docs/RELEASING.md) · [docs/SECURITY.md](docs/SECURITY.md) | Development workflow, the release process, the security policy |
| [CHANGELOG.md](CHANGELOG.md) | Release history |

## Contributing

Issues, test reports from real documentation trees, and pull requests are
welcome. The development loop is:

```bash
scripts/dev.sh setup           # toolchain components, cargo-audit, cargo-deny, cargo-llvm-cov
scripts/dev.sh check           # fmt + clippy -D warnings + cargo test --locked
scripts/dev.sh install-hooks   # pre-commit and pre-push hooks
```

Commits follow [Conventional Commits](https://www.conventionalcommits.org/)
(`feat:`, `fix:`, `docs:`, …); release-please turns them into the changelog
and the next version. Read [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) before
your first pull request, and [docs/SECURITY.md](docs/SECURITY.md) for how to
report a vulnerability privately.

## License

sphinx-ultra's own code is MIT, see [LICENSE](LICENSE). The binary embeds and
ports parts of Sphinx, alabaster, Pygments and other projects, so the
crate's licence expression is `MIT AND BSD-2-Clause AND BSD-3-Clause AND
PSF-2.0 AND Unicode-3.0`; [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) names
each project, its licence and what comes from it.

sphinx-ultra is an independent project. It reimplements the behaviour of
[Sphinx](https://www.sphinx-doc.org/), [docutils](https://docutils.sourceforge.io/)
and [sphinx-needs](https://sphinx-needs.readthedocs.io/), whose test suites and
source are the oracles this project is measured against. Thanks to
[@johnml1135](https://github.com/johnml1135) for the search index, inventory
and `.buildinfo` writers and the HTML oracle corpus.
