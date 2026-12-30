# Testing and the oracles

Every compatibility claim in this repository is backed by a differential
fixture: a Python generator runs the pinned upstream toolchain, records what
it produces, and a Rust test replays the same input through sphinx-ultra and
compares. The fixtures are committed, so `cargo test` needs no Python.

Pins: `sphinx==9.1.0`, `docutils==0.22.4`, `snowballstemmer==3.1.1`;
for the sphinx-needs profile `sphinx-needs==8.5.0` at commit `58bcb59` with
`docutils==0.21.2`. Every generator asserts its pins at runtime.

## Running the suite

```bash
cargo test --locked --all-features        # what CI runs: 2,393 tests (+10 ignored), 15 targets
scripts/dev.sh check                       # fmt --check, clippy -D warnings, then the suite
```

| Target | Tests | What it pins |
|---|---|---|
| lib unit tests (`src/`) | 1,804 (+3 ignored) | parser, read transforms, environment, domains, search, inventory, config, the conf.py reader; over their unit fixtures: smart quotes, Python formatting and text functions, the HTML configuration, Sphinx's type check and `-D` conversion, the template engine and Sphinx's captured template contexts, image sizes, page fragments of the HTML oracle, the lexers and the formatter against Pygments; the hashes of the vendored files |
| bin unit tests (`src/main.rs`) | 7 | argument-mode dispatch |
| `tests/e2e_cli.rs` | 362 | the real binary against fixture projects: exit codes, the warning stream on stderr and `-w`, record order at `-j 1` and `-j 4`, output trees, `--config` routing, incremental rebuilds, the three Sphinx artifacts, every input that crashes Sphinx 9.1.0 in both CLI modes, conf.py reading, `-D`/`-A`, discovery and the root check, the theme's and the project's static files, the notices, pages and index pages, images and downloads, highlighted code with its warnings and notices, what `clean` removes and refuses |
| `tests/html_differential.rs` | 108 (+4 ignored) | the HTML oracle harness: ledger schema, comparators, diagnostics, report, and the two strict gates (pages and other output files; warnings, exit status, inventory and search index) over every runnable core case |
| `tests/env_differential.rs` | 64 | the environment oracle, one test per compared key group |
| `tests/rst_proptest.rs` | 17 | the parser never panics on arbitrary input, signatures, annotations, include options; nor do the conf.py reader, the smart-quotes read and Python formatting |
| `tests/pattern_compatibility_tests.rs` | 10 | hand-written Sphinx 9.1 pattern semantics |
| `tests/sphinx_doctree_differential.rs` | 8 (+2 ignored) | the Sphinx read-phase oracle on the post-read tree, and the HTML oracle's docutils snippets post-read and resolved |
| `tests/inventory_roundtrip.rs` | 5 | `objects.inv` reader and writer, byte-exact |
| `tests/read_state_differential.rs` | 1 (+1 ignored) | the read-state oracle |
| `tests/sphinx_smartquotes_differential.rs` | 1 | the Sphinx read-phase oracle's smart-quotes variant |
| `tests/doctree_serde.rs`, `doctree_intern_cap.rs`, `doctree_differential.rs`, `pattern_differential.rs` | 6 | bincode round-trip, interner bound, the docutils and pattern oracles |

The ignored tests are the exhaustive HTML oracle run, its diagnostics helper,
the censuses that print each strict table's current rows, a measurement of the
lexers' start-up time (`compile_time_of_each_table`), and two heavy tests of
the lexers in `src/highlight/differential.rs`:

```bash
cargo test --release --locked --lib highlight::differential:: -- --ignored --nocapture
```

`the_locked_site_packages_lex_as_in_pygments` lexes the 1,019 files that
`tests/fixtures/pygments_corpus_digests.tsv` lists and compares their tokens
with Pygments' by digest. It reads them from the locked core profile
([below](#regenerating-fixtures)), or from the site-packages directory that
`PYGMENTS_CORPUS_ROOT` names, and prints the throughput.
`hostile_inputs_finish` lexes long texts with strings, comments and brackets
that are never closed, and prints the times.

## The oracles

| Oracle | Fixture | Cases | Generator | Consumer |
|---|---|---|---|---|
| docutils doctree (parse layer) | `tests/fixtures/doctree_differential.json` | 830 | `tools/gen_doctree_fixture.py` | `tests/doctree_differential.rs` |
| Sphinx read phase (post-read doctree) | `tests/fixtures/sphinx_doctree_differential.json` | 791 | `tools/gen_sphinx_fixture.py` | `tests/sphinx_doctree_differential.rs` |
| Sphinx read phase with smart quotes on | `tests/fixtures/sphinx_smartquotes_differential.json` | 114 | `tools/gen_smartquotes_fixture.py --variant` (rerun after appending Sphinx cases) | `tests/sphinx_smartquotes_differential.rs` |
| docutils smart quotes (`educate_quotes`, `educate_tokens`, quote sets, tag normalization) | `tests/fixtures/smartquotes_units.json`; generated `src/transforms/smartquotes/tables.rs` | 2,292 entries | `tools/gen_smartquotes_fixture.py --units`, `--tables` | `src/transforms/smartquotes/` unit tests |
| Python formatting (`str.format`, `format_map`, `%`, `int()`, `float()`, float `repr`, `chr`) | `tests/fixtures/pyformat_units.json` | 4,879 entries, CPython 3.12.2 | `tools/gen_pyformat_fixture.py` | `src/pyformat.rs` unit tests |
| docutils snippets under Sphinx (post-read and dummy-resolved doctrees) | `tests/fixtures/sphinx_docutils_doctree_differential.json` | 829 (the HTML oracle's runnable docutils cases) | `tools/gen_sphinx_fixture.py --corpus html-oracle-docutils` | `tests/sphinx_doctree_differential.rs` |
| Read state (ids, registries, final position, warnings) | `tests/fixtures/read_state_differential.json` | 100 | `tools/gen_read_state_fixture.py` | `tests/read_state_differential.rs` |
| Build environment | `tests/fixtures/env_differential.json` | 50 projects, 139 documents, 17 compared keys each | `tools/gen_env_fixture.py` | `tests/env_differential.rs` |
| Pattern matching | `tests/fixtures/pattern_differential.json` | 881 | `tools/gen_pattern_fixture.py` | `tests/pattern_differential.rs` |
| `objects.inv` | `tests/fixtures/inventories/*.inv` | 12 (4 written by sphinx-build, 8 handcrafted incl. 5 malformed) | `tools/gen_inventory_fixture.py` | `tests/inventory_roundtrip.rs`, `src/intersphinx/tests.rs` |
| English search terms | `tests/fixtures/search_english.tsv` | 25,000 words | `tools/gen_search_english_fixture.py` | `src/search.rs` unit tests |
| HTML output, `core` profile | `tests/fixtures/html_oracle/core/` | 1,691 (1,687 built, 3 reference crashes, 1 build error) | `tools/gen_html_oracle.py` | `tests/html_differential.rs` |
| HTML output, `local_needs` profile | `tests/fixtures/html_oracle/local_needs/` | 142 sphinx-needs projects (87 built, 49 need PlantUML, 3 need network, 2 build errors, 1 reference crash) | same, `--profile local_needs` | same |
| Jinja2 as Sphinx sets it up | `tests/fixtures/jinja_compat.json` | 487 templates | `tools/gen_jinja_compat_fixture.py` | `src/html/jinja/` unit tests |
| Template contexts of real Sphinx builds | `tests/fixtures/html_context_capture.json` | 17 builds | `tools/gen_html_context_fixture.py` | `src/html/` unit tests |
| HTML configuration (literals, defaults, config-time rewrites, asset tags) | `tests/fixtures/html_config_units.json` | 98 defaults and 8 further sections | `tools/gen_html_config_fixture.py` | `src/html/`, `src/config.rs` unit tests |
| Python text functions (`str`, `repr`, `json.dumps`, `html.escape`, `html.unescape`, MarkupSafe) | `tests/fixtures/pytext_units.json` | 238 | `tools/gen_pytext_fixture.py` | `src/html/pytext.rs` unit tests |
| Sphinx's configuration values: registry, type check, `-D` conversion | `tests/fixtures/confval_units.json`; generated `src/confval_registry.rs` | 3,575 checks, 1,422 overrides | `tools/gen_confval_registry.py` | `src/config.rs` unit tests |
| Toctree calls of a page (local toc, sidebar) | `tests/fixtures/toctree_adapters.json` | 6 projects | `tools/gen_toctree_adapter_fixture.py` | `src/env/toctree.rs` unit tests |
| Image sizes (imagesize 2.0.1, docutils' `image_size`) | `tests/fixtures/imagesize_units.json`, `image_attrs.json` | 321 files, 701 SVG lengths, 117 option sets | `tools/gen_imagesize_fixture.py` | `src/html/imagesize.rs` unit tests |
| HTML entity tables | `src/html/entities.rs` | generated source | `tools/gen_html_entities.py` | compiled in |
| Theme files, Pygments style sheets, licence texts | `vendor/` | 57 files and `PROVENANCE.json` | `tools/gen_pygments_styles.py`, then `tools/vendor_theme_files.py` | embedded; hashes checked by a unit test |
| Unicode tables | `src/rst/digits.rs`, `src/rst/punctuation.rs` | generated source | `tools/gen_digit_tables.py`, `tools/gen_punctuation_tables.py` | compiled in |
| Pygments lexer aliases | `src/rst/pygments_aliases.rs` | generated source | `tools/gen_pygments_aliases.py` | compiled in |
| Pygments and Sphinx's `PygmentsBridge` (token streams, formatted HTML, whole calls with their warnings and exceptions) | `tests/fixtures/pygments_differential.json` | 977 (464 token streams, 142 formatter calls, 371 bridge calls), CPython 3.12.2 | `tools/gen_pygments_fixture.py` | `src/highlight/differential.rs` |
| Pygments' token types and the rules of its Python, console, traceback and C lexers | `src/highlight/tokens.rs`, `src/highlight/generated.rs` | generated source | `tools/gen_pygments_lexers.py tokens`, `tables` | compiled in |
| Pygments over the source files of the locked environment | `tests/fixtures/pygments_corpus_digests.tsv` | 1,019 files, two digests each | `tools/gen_pygments_corpus_digests.py` | an ignored test of `src/highlight/differential.rs` ([above](#running-the-suite)) |

### Exemption tables

Every known gap is pinned in a strict, self-cleaning table: a listed case
that stops diverging fails the test, and so does an unlisted case that
diverges, so the tables are an accurate list of what is left. A row owned by
a finished task is refused too. At the end of M2 wave 5b:

| Table | Rows | Owner |
|---|---|---|
| `KNOWN_AUX_GAPS` (`tests/html_differential.rs`): warning stream, exit status, `objects.inv`, `searchindex.js` of the 1,688 runnable core HTML-oracle cases, and warning stream, exit status and files of the 3 that crash Sphinx | 3 | the C and C++ domains (M5) |
| `tests/html_page_gaps.tsv` (`tests/html_differential.rs`): every other output file of the 1,687 built core cases, one row per case and part of the output (page body, page frame, index pages, `_sources/`, images and downloads) | 1, a page body | the Ruby lexer, which no wave plans yet. The row excuses only the token spans of code in a language without a lexer here: the text of that code and the rest of the page are compared |
| `KNOWN_READ_STATE_GAPS` (`tests/read_state_differential.rs`) | 0 | — |
| `KNOWN_POST_READ_GAPS`, `KNOWN_RESOLVED_STANDALONE_GAPS` (`tests/sphinx_doctree_differential.rs`) | 0 | — |
| `KNOWN_TOC_GAPS`, `KNOWN_STD_GAPS`, `KNOWN_WARNING_GAPS`, `KNOWN_RESOLVED_GAPS`, `KNOWN_INERT_CONF` (`tests/env_differential.rs`) | 0 | — |

Each table's ignored census test prints its current rows (the page table's
writes `target/html-oracle/page-census.tsv`), and
`exemption_arithmetic_matches_the_documented_numbers` holds the environment
oracle's documented counts (`DOCUMENTED_*`) to the tables and the fixture.

## Regenerating fixtures

Regenerate only when a pin or the case corpus changes, never to make
sphinx-ultra pass. `PYTHONNOUSERSITE=1` is not optional: `uv run` keeps the
user site-packages on `sys.path`, and a user-site Pygments silently changes
every `code::` case.

Every generator but the digit tables runs from the locked core profile
(`uv sync --locked --python 3.12.2 --project tools/oracle_profiles/core`
creates it):

```bash
run() { PYTHONNOUSERSITE=1 uv run --locked --python 3.12.2 --project tools/oracle_profiles/core python "$@"; }
run tools/gen_doctree_fixture.py
run tools/gen_sphinx_fixture.py
run tools/gen_sphinx_fixture.py --corpus html-oracle-docutils
run tools/gen_smartquotes_fixture.py --variant    # after appending Sphinx cases
run tools/gen_smartquotes_fixture.py --units
run tools/gen_smartquotes_fixture.py --tables && cargo fmt --all
run tools/gen_pyformat_fixture.py
run tools/gen_read_state_fixture.py
run tools/gen_env_fixture.py
run tools/gen_inventory_fixture.py
run tools/gen_pattern_fixture.py
run tools/gen_search_english_fixture.py
run tools/gen_punctuation_tables.py && cargo fmt --all
run tools/gen_pygments_aliases.py && cargo fmt --all
run tools/gen_jinja_compat_fixture.py --out tests/fixtures/jinja_compat.json
run tools/gen_html_context_fixture.py --out tests/fixtures/html_context_capture.json
run tools/gen_html_config_fixture.py --out tests/fixtures/html_config_units.json
run tools/gen_pytext_fixture.py
run tools/gen_html_entities.py
run tools/gen_pygments_styles.py && run tools/vendor_theme_files.py
run tools/gen_confval_registry.py --out
run tools/gen_toctree_adapter_fixture.py --out tests/fixtures/toctree_adapters.json
run tools/gen_imagesize_fixture.py
run tools/gen_pygments_lexers.py tokens
run tools/gen_pygments_lexers.py tables
run tools/gen_pygments_fixture.py
run tools/gen_pygments_corpus_digests.py
PYTHONNOUSERSITE=1 uv run --python 3.12.2 python tools/gen_digit_tables.py && cargo fmt --all
```

Each generator's module docstring is the authoritative command and explains
the held-out cases.

`python3 tools/check_generators.py` checks that every committed file is what
its generator writes, and hashes the licence texts. It reads
`tools/generators.list`, one check per line (`--only NAME` runs some of them),
leaves the tree as it was, and takes about two minutes on eight cores. The CI job
`Generators and licences` runs it. Two checks are left out, with the reason in
the list: the English search terms and the `local_needs` profile of the HTML
oracle. A new generator adds its line to the list. Files under `vendor/` are
exact copies: never edit one.

`gen_pygments_lexers.py tables` translates Pygments' patterns into the syntax of the
`regex` crate. Patterns with look-around are rewritten by hand in
`tools/pygments_tables.py`, and the generator tries out that each rewrite matches
what the original matches before it writes a file. After a change to a rewrite, run
the longer proof as well; it takes about half a minute and writes nothing if the
committed table is up to date:

```bash
run tools/gen_pygments_lexers.py tables --prove
```

### The HTML oracle corpus

The corpus is generated on Linux only (paths and separators would otherwise
leak into the references) by the manual `HTML oracle` workflow
(`.github/workflows/html-oracle.yml`), which syncs both locked profiles under
`tools/oracle_profiles/`, runs the generator's own pytest, generates and
verifies both profiles, and uploads the result as an artifact. Two
regenerations must be byte-identical; check with
`git diff --exit-code tests/fixtures/html_oracle`. The `.claude/skills/html-oracle/SKILL.md`
file documents the generator's determinism shims and gotchas.

## Running the HTML differential

Every test run on Linux and macOS already builds the runnable core cases once
and compares them under two strict gates (the references spell POSIX paths, so
Windows skips them): `html_oracle_page_gate` (every output file) and
`html_oracle_aux_gate` (the warning stream, exit status, `objects.inv` and
`searchindex.js`). They fail on any difference their tables do not list, and
on any row that no longer differs.

The exhaustive comparison runs every runnable case through the real binary and
writes a report. It is `#[ignore]`d because it takes long in a debug build and
writes much. Over the core profile it passes: 1,684 of the 1,688 runnable cases
are equal to Sphinx in everything, and the 4 others are the cases of the two tables,
which it counts as allowed. **A failure there is a regression.** Without a filter it
also runs the sphinx-needs profile, whose 89 cases fail until that extension is
supported, so the run as a whole ends with an error:

```bash
HTML_ORACLE_FILTER=core/ cargo test --release --test html_differential html_oracle_exhaustive -- --ignored --nocapture
cargo test --release --test html_differential html_oracle_exhaustive -- --ignored --nocapture    # with sphinx-needs
HTML_ORACLE_FILTER=core/sphinx_read_snippets/<case> cargo test --release --test html_differential html_oracle_exhaustive -- --ignored --nocapture
HTML_ORACLE_ULTRA_BIN=/path/to/sphinx-ultra ...     # compare a binary built elsewhere
HTML_ORACLE_KEEP=all ...                            # keep run directories of passing cases too
```

`target/html-oracle/report.md` (and `report.json`) lists per-source-set
counts of equal, allowed and failed cases, the mismatches shared by the most cases, the most common
first divergences, and a rerun filter per case (in `report.json` each case has an
`outcome`); each failing case leaves
`expected/` and `actual/` trees under `target/html-oracle/runs/` for a plain
`diff -r`.

## Continuous integration

`.github/workflows/ci.yml` runs on every push and pull request:

| Job | What it runs |
|---|---|
| Test (ubuntu/windows/macos × stable, plus beta on ubuntu) | `cargo fmt --check`, `cargo clippy --all-targets --all-features -D warnings` (stable only), `cargo test --locked --all-features` |
| MSRV (1.85) | `cargo check --locked --all-targets` on the declared minimum |
| Generators and licences | `python3 tools/check_generators.py`, and the tests of that script |
| Musl build | `cross build --locked --target x86_64-unknown-linux-musl` |
| Benchmark | `cargo bench --locked --no-run` (compile only) |
| Security audit | `cargo audit` on the lockfile; `cargo deny check` for licenses, bans and sources |
| Code coverage | `cargo llvm-cov` uploaded to Codecov |

## Benchmarks

`benches/builder_benchmark.rs` compiles but its first group hands the parser a
`test.rst` path that does not exist, so `cargo bench` panics on the first
iteration; CI only compiles it. The benchmarks are rewritten in M2 wave 5c
(ROADMAP M2 wave 5 and M7).
