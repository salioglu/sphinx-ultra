# Sphinx Ultra Roadmap

**This is the canonical roadmap.** It supersedes the planning content in
[VALIDATION_FEATURES_PLAN.md](archive/VALIDATION_FEATURES_PLAN.md) (now archived) and the
scattered status/priority sections that previously lived in the README and
[IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md). Statuses here were
established by a full code audit (call-graph traced from `src/main.rs`, behavior
verified by running the binary and differentially compared against Sphinx 9.1.0) in
August 2026.

## 1. Mission

**sphinx-ultra 1.0 is a production-grade, drop-in replacement for `sphinx-build -b html`,
with sphinx-needs built in as a first-class feature, at 10–100× the speed.**

Scope principles:

- **No feature exclusions.** Every Sphinx feature and every sphinx-needs feature is in
  scope. Nothing is "deliberately excluded" anymore — the previous validation-only
  scoping (which excluded search, theming, and templating) is retired. Features are
  *phased*, never *excluded*.
- **Compatibility is verified, not claimed.** Every "Sphinx-compatible" statement must be
  backed by a differential test against real Sphinx output or source. (This roadmap
  exists partly because the previous "100% Sphinx-compatible patterns" claim was
  falsified by differential testing — see §10.)
- **Production-ready workflows.** CI users must be able to trust exit codes, releases
  must be reproducible, and the binary must install and run on every advertised
  platform with no undocumented dependencies.
- **Parity targets:** Sphinx **9.1.x** (Python ≥3.12, docutils ≥0.21) and sphinx-needs
  **8.5.x** (the HTML oracle pins sphinx-needs 8.5.0; the research inventories were
  written against 8.3), tracked as upstream moves.

## 2. Where we actually are (verified baseline, 2026-10)

The single most important fact changed with M2 wave 5b-2: **`sphinx-ultra build`
now renders documentation.** Every page is Sphinx's for the `alabaster` and `basic`
themes, and since wave 5b-3 (2026-12) its code is highlighted in Python, Python
console sessions and tracebacks, C and plain text; other languages are plain text
until their lexers are ported. What is behind the page: M2
waves 1–3 replaced the line-scanner with a docutils-fidelity parser, wave 4
(2026-08-31) made the read → merge → resolve → write pipeline real — a serialized
`BuildEnvironment`, the toctree graph, numbering, the std domain, genindex data,
`objects.inv`, and intersphinx — and wave 4.5 (2026-09-04) added the **Python
domain** (all fourteen `py:*` directives with a real signature grammar, object
registration, py cross-reference resolution, `py-modindex` data) and the
**file-inserting directives** (`include`/`literalinclude`, on a new per-line
provenance layer), each pinned against a real `sphinx-build` 9.1.0 oracle. The M1 write-side
stack that `sphinx-ultra build` never called, the `HTMLBuilder` and the
`TemplateEngine`, was deleted in M2 wave 5b-1 (U4, §M2), which vendors Sphinx 9.1.0's
`basic` and alabaster 1.0.0, renders their templates through minijinja and writes
the `_static/` tree; wave 5b-2 renders the pages. M2 wave 5a-1 (2026-11) added the read side's last layer: docutils' and
Sphinx's read transforms, the reporter channel and the citation and math domains.
M2 wave 5a-2 (2026-12, PR #89) completed read-side parity: smart quotes, Sphinx's
roles and custom roles, `rst_prolog`/`rst_epilog`, `source_suffix` discovery, the
structure directives and Sphinx's extra directives, and exit 2 on every input that
crashes Sphinx 9.1.0.

| Subsystem | Status | Reality check |
|---|---|---|
| File discovery & patterns | **Working, verified** | `**` → `.*` and class emission now match Sphinx 9.1 exactly (2026-08); zero divergence across a committed 881-case differential suite generated against `sphinx.util.matching`. Since wave 5a-2 discovery is Sphinx's `Project.discover`: documents are the files that end with a `source_suffix` (default `.rst`), and exactly `find_files`' exclusions apply (`exclude_patterns`, `templates_path`, `html_static_path`, `html_extra_path`, `**/_sources`, `.#*`, `**/.#*`, `*.lproj/**`; the native subcommand adds its own on top); an empty include list matches nothing. |
| Parallel orchestration | **Working** | Rayon pool, `-j`; per-file failures collected as error reports, build continues (fixed 2026-08). |
| Incremental cache | **Working (dependency-driven)** | M1: hits write output, `--clean --incremental` safe, size/expiry knobs plumbed, config-change invalidation, warm-rebuild deadlock fixed, eviction honestly named. M2 wave 4 replaced mtime-only staleness with Sphinx's env-level outdated computation (`BuildEnvironment::get_outdated_files`): added/changed/removed documents plus per-document file dependencies (`src/env/dependencies.rs`, Sphinx's `relfn2path` + asset-collector `note_dependency`). Wave 4.5 ended the images-only limitation: `include` and `literalinclude` record their member files as dependencies, and `env.included` tracks the inclusion graph, so touching an included fragment re-reads the documents that include it. Persisted doctrees carry a magic+version header, so a blob written by an older format is an honest cache miss instead of a silently mis-decoded doctree (bincode has no self-description). Warm-equals-cold is asserted, not assumed — but narrowly: hand-written tests in `tests/env_differential.rs` rebuild their own two- and three-document projects over their own cache and require the warm build's std-domain registries, toctree graph, resolved doctrees and warnings to equal the cold build's. The 50-project oracle corpus is not in that loop; it is built once, cold. **Both cache formats were bumped in wave 4.5** (`DOCTREE_FORMAT_VERSION` 1→2, `ENV_VERSION` 2→3) **and again in wave 5a-1** (2→5 and 3→6); wave 5a-2 moved `ENV_VERSION` to 7 and changes every configuration fingerprint, and wave 5b-3 stands at 7 and 8, so the first build after upgrading is a cold one. Wave 5a-1 also made read-phase records incremental-aware: a document that is not re-read re-emits none of them, and consistency and resolve-pass records are recomputed on every build — a documented divergence from `-b html`'s write set until wave 5c. |
| RST parser | **Working (docutils-fidelity, wired)** | M2 wave 3 (2026-08-13): the binary runs the docutils-fidelity parser (`src/rst/`, sphinx mode); the M1 line-scanner is deleted. Full block+inline grammar (waves 1–2), docutils-exact directive machinery with typed option converters, the docutils built-in directive set, and substitution definitions — zero divergence across a committed 830-case parse-layer differential fixture vs docutils 0.22.4 (`tools/gen_doctree_fixture.py`). Sphinx set (toctree, versionmodified family, seealso, code-block/highlight, only, rst-class, math, index, hlist, glossary, xref + pep/rfc/cve/cwe roles) verified against a second oracle vs a real sphinx-build 9.1.0 read phase (`tools/gen_sphinx_fixture.py`). Wave 4 (2026-08-31) added the std-domain directives — `program`/`option` (incl. `[=value]` and multi-name forms), `envvar`, `confval` with `:type:`/`:default:`, `describe`/`object`, `default-domain` — on a generic **object-description anatomy** (`desc`/`desc_signature`/`desc_name`/`desc_addname`/`desc_annotation`/`desc_content`, the `:no-index:` option family, `PropagateDescDomain`), plus glossary-term ids through Sphinx's `make_id` and index entries following `process_index_entry`. Wave 4.5 (2026-09-04) added the **py domain's fourteen directives** (`py:module`/`currentmodule`/`function`/`class`/`exception`/`method`/`classmethod`/`staticmethod`/`attribute`/`property`/`data`/`decorator`/`decoratormethod`/`type`) with a real signature grammar — a Python expression parser and `ast.unparse` port for defaults and annotations, `pseudo_parse_arglist` for what falls outside that subset, PEP 695 type-parameter lists, and the `DocFieldTransformer` port that renders `:param:`/`:type:`/`:raises:`/`:returns:`/`:rtype:` (which turned out to run for the std kinds too, so an `envvar`'s `:param x:` renders as `Param x` exactly as Sphinx does) — plus **`include` and `literalinclude`** over a new per-line provenance layer: the whole docutils `Include` option set and sphinx's literalinclude reader filter chain (`:lines:`, `:start-after:`/`:end-before:`/`:start-at:`/`:end-at:`, `:pyobject:` via a `DefinitionFinder` tokenizer port, `:prepend:`/`:append:`, `:dedent:`, `:diff:`, `:emphasize-lines:`, `:lineno-match:`, `:tab-width:`, `:encoding:`). The same wave ported `Glossary.run`'s line state machine, so its three misformat diagnostics are recorded in the doctree (printed since wave 5a-1). **Wave 5a-1 (2026-11)** added the read transforms — docutils' and Sphinx's, in Sphinx's `(priority, serial)` order, the document-local ones in the parallel read and the environment-touching ones in sorted docname order — so the persisted doctree is Sphinx's post-read tree; routed the bare object-description spellings through `primary_domain`; and made the parse export its document state (ids, names, node registries, pending transforms, the reporter log). **Wave 5a-2 (2026-12)** added smart quotes, Sphinx's role functions, `.. role::`/`.. default-role::`/`default_role`, `rst_prolog`/`rst_epilog`, the structure directives (`contents`, `sectnum`, `target-notes`, `header`, `footer`, `meta`, `title`) with their transforms, and Sphinx's extra directives (`productionlist`, `tabularcolumns`, `centered`, `acks`, the author directives, …). The read-phase fixture now stands at **791 cases, zero divergence on the post-read tree**, with a 114-case smart-quotes variant, beside the HTML oracle's 829 docutils snippets compared post-read and dummy-resolved (zero divergence) and a 100-case read-state oracle (no row open). ifconfig waits for the extensions. |
| BuildEnvironment & resolution | **Working** | M2 wave 4 (2026-08-31). The build is a real read → merge → resolve → write pipeline over a serialized `BuildEnvironment` (bincode, `ENV_VERSION`-stamped, per-document doctrees under the `-d` dir). Live: the global toctree graph with relations (parents/prev/next) and Sphinx's consistency warnings (nonexisting/excluded entries, self-reference, circular toctrees, orphans, "document isn't included in any toctree"); section + figure numbering (`numfig`, `numfig_secnum_depth`, `numfig_format`, `:numbered:`); the **std domain** — label/term/option/envvar/confval/program collection and `ref`/`numref`/`doc`/`term`/`option`/`envvar` resolution with Sphinx's duplicate-label and dangling-reference warnings; `nitpick_ignore`/`nitpick_ignore_regex`. Wave 4.5 (2026-09-04) added the **py domain**: object and module registration into `domaindata['py']` (insertion-ordered, with aliased entries, `duplicate object description of …` and `more than one target found for cross-reference …` warnings), py cross-reference resolution for `:py:func:`/`:py:class:`/`:py:meth:`/`:py:mod:`/… — which **re-scoped the nitpicky skip notice** (its python-domain population is gone; it survives as `N cross-domain reference(s) not validated` for the `c`/`cpp`/`js`/`rst` domains M5 adds) — `:any:` resolution as the domainless role it actually is, the `builtin_resolver` fallback, and toc object entries. Evidence: an environment-layer differential oracle (`tools/gen_env_fixture.py`, `tests/env_differential.rs`) that builds **50 multi-document projects** (139 documents) with a real `sphinx-build` 9.1.0 and compares every recorded key — `tocs`, `toc_num_entries`, `toctree_includes`, `files_to_rebuild`, relations, `toc_secnumbers`/`toc_fignumbers`, the std registries, index entries, genindex, the whole warning stream, and each document's fully cross-reference-resolved doctree — at **zero divergence** over one cold build per project (warm-equals-cold is the separate, narrower claim above). **Since wave 5a-1 every exemption table is empty**: all 50 projects' warning streams and all 139 documents' resolved doctrees match byte-for-byte (the arithmetic is computed from the tables and asserted by the test itself). Wave 4.5 had left 24 of 29 warning streams and 35 of 84 resolved doctrees byte-exact; the read transforms, the image collector, the citation and math domains, `HighlightLanguageTransform` (whose `KNOWN_HIGHLIGHT_STAMP_GAPS` table went with it) and body toctree resolution closed the rest. An exemption whose project *stops* diverging fails the test, so the tables shrank on their own. Wave 5a-1 also added the citation and math domains (duplicate citations and equations, `:eq:`, `Citation [X] is not referenced.`). |
| genindex & domain indices | **Working (data)** | M2 wave 4: `index` directive/role entries are collected per Sphinx's `IndexDomain.process_doc` (incl. the `invalid … index entry` warning) and assembled by a port of `IndexEntries.create_index` — single/pair/triple/see/seealso, `!main` promotion, Symbols/`_` grouping, sub-entry ordering, and the "dropped index entry" notice. Pinned by the env oracle's `genindex` key across the corpus and by `src/env/genindex.rs`'s own tests. `genindex.html` is written since wave 5b-2. Wave 4.5 added the **py-modindex** data — `PythonModuleIndex.generate`'s grouping, `modindex_common_prefix` stripping, the collapse/deprecated/platform/synopsis columns — recorded by the env oracle, with its page since wave 5b-2. |
| Markdown parser | **Prototype** | pulldown-cmark events discarded except text. Since wave 5a-2 a `.md` file is a document only when `source_suffix` names it, and then the build stops with a configuration error naming it, before any read. |
| HTML rendering | **Working for the built-in themes** | Wave 5b-2: a port of docutils' and Sphinx's HTML translators over the resolved doctree, Sphinx's page context, the sidebar toctree, relations, index pages, images and downloads. Every output file of the 1,688 runnable core oracle cases is gated on every test run: 1 page body differs, inside a Ruby block (`tests/html_page_gaps.tsv`), and 3 warning streams, of the C and C++ domains (`KNOWN_AUX_GAPS`); 1,684 cases are equal in everything. The warm-build write set is wave 5c's. |
| Highlighting | **Working for five lexers** | Wave 5b-3: a port of Pygments 2.21.0's lexers for Python, Python console sessions, Python tracebacks, C and plain text, of its HTML formatter and of Sphinx's `PygmentsBridge`, with `highlight_options`, line numbers and both lexer warnings. The rules are generated from Pygments (`tools/gen_pygments_lexers.py`); 977 cases and the 1,019 source files of the locked environment pin the port. Any other language is plain text with a notice; its lexer is work after wave 5b, without a wave yet. |
| Themes and static files | **Partial** | Waves 5b-1 and 5b-2: `alabaster` and `basic` are vendored; every build writes their `_static/` files and copies `html_static_path` (templates rendered), `html_extra_path`, logo and favicon as Sphinx does, with no difference on the oracle. Any other `html_theme` is built with alabaster, with a notice. The template engine renders every page, a project's own templates included. |
| Search | **Working (artifact)** | 0.6.0: `searchindex.js` in Sphinx 9.1's `Search.setIndex` schema — a port of `IndexBuilder` over the resolved doctrees (toctree expansion, every `title`, `:nosearch:`, comments/raw blocks, index entries, domain objects, `json.dumps(sort_keys=True)` layout) with a Snowball English stemmer and Sphinx's stopword rules, pinned by a 25,000-word fixture from the locked oracle profile. `searchtools.js` and `language_data.js` are written since wave 5b-1, `search.html` since wave 5b-2. Not yet: other languages (M3). |
| objects.inv | **Working (reader + writer)** | M2 wave 4 rewrote both halves bytewise. The reader is binary-safe end to end (the M1 reader lossily UTF-8-converted the zlib payload and then split it on `str::lines`, corrupting any inventory whose compressed bytes contained a stray `\r`/`\n` or non-UTF-8 sequence — a property real inventories have); it handles v1 and v2, `$`-suffix anchor expansion, `-` dispname expansion, and reproduces Sphinx's own `ValueError` texts verbatim. The writer mirrors `InventoryFile.dump` (header escaping, zlib level 9, alphabetical domain order, sorted `get_objects()`, suffix compression). Evidence: `tests/fixtures/inventories/` — 12 committed `.inv` files (4 written by a real `sphinx-build` 9.1.0, 3 handcrafted-valid, 5 handcrafted-malformed) whose expectations are whatever Sphinx's own `InventoryFile.loads` returns or raises, checked by `tests/inventory_roundtrip.rs`. **The writer has no production call site**: nothing writes an `objects.inv` into a build output until the wave-5 HTML writer's finish task. The reader is live — intersphinx is its consumer. **0.6.0: the writer is live** — every build writes `objects.inv` from the `get_objects()` port (`src/env/objects.rs`), records matching `sphinx-build` for every HTML fixture. |
| intersphinx | **Working** | M2 wave 4: `intersphinx_mapping` (named and unnamed, with Sphinx's `ConfigError` texts for malformed entries), inventory loading with the on-disk cache and its refresh semantics, `intersphinx_disabled_reftypes`, the `:external:`/`:external+inv:` role family, the missing-reference hook, and the shared HTTP configuration group (`tls_verify`, `tls_cacerts`, `user_agent`, `intersphinx_timeout`). Verified **offline**: 60 tests across `src/intersphinx/` and `src/env/resolve/intersphinx_tests.rs`, driving the real code over the committed `.inv` fixtures through an injected fetcher. Remote fetching is implemented (`src/intersphinx/fetch.rs`, `ureq` + rustls) and deliberately has **no test that touches the network** — the seam is a trait so the suite stays hermetic. |
| Extensions | **Stub** | Loading any extension stores an inert record and logs one line at debug level (since M2 wave 5a-1; shown by `-vv` in sphinx-build mode and `--verbose` in the native CLI). Zero behavioral effect. (The never-used pyo3 dependency was removed 2026-08.) |
| Validation systems | **Two of three live** | Directive/role validation runs in every native `build` (default on, false-positive heuristics fixed/demoted, Unknown silent); since wave 5a-1 it is off in sphinx-build mode, where docutils' and Sphinx's own diagnostics are printed instead. Wave 4.5 audited every built-in validator against the parser's own probe-verified `option_spec` tables, in both directions, and fixed six drifts between the two: four of them invented `Unknown option '…'` warnings Sphinx has no counterpart for — the class of bug that fails `-W` on a project `sphinx-build` accepts — one (`include`'s) was latent, because that validator never consults its own option list, and one (`figure`'s missing `figname`) was a gap in the PARSER's table that the audit compared against. Two mechanical tests now hold the two lists together for all ten validators. Cross-reference validation is no longer the M1 heuristic scanner: wave 4 replaced it with the std domain + Sphinx's own resolution pass, and with it Sphinx's `warn_dangling` semantics — **all seven `warn_dangling` std reftypes now warn about broken targets without `-n`**: `ref`, `numref`, `doc`, `term`, `keyword`, `option`, `confval` (`domains/std/__init__.py:748-766`), with `-n`/`nitpicky` reserved for everything else. Wave 4.5 added the py domain's resolution and **re-scoped the "skipping python-domain references" notice** (it survives as `N cross-domain reference(s) not validated` for the `c`/`cpp`/`js`/`rst` domains M5 adds): `:py:*:` roles, `:any:`, duplicate object descriptions and ambiguous cross-references all warn now, `-n` included. That is a behavior change for existing projects (see CHANGELOG). The M1 `src/domains/` module was deleted once nothing called it. Constraint engine stays library-only until sphinx-needs items exist (M4) — no `ContentItem` producer yet; its always-success placeholder trait impls were deleted so future wiring can't silently no-op. |
| Build-path validation | **Working** | Toctree entry, glob, self-reference, circular, multi-parent and orphan checks, plus "document isn't included in any toctree", now come from the real toctree graph with Sphinx's exact texts, categories (`[toc.not_readable]`, `[ref.ref]`, …) and **locations** — a toctree warning is reported at the `.. toctree::` directive line, as Sphinx reports it, not at the offending entry's line. Std-domain cross-reference resolution runs on every build (directive/role validation on every native build); `-n`/nitpicky widens resolution warnings to the non-`warn_dangling` reftypes. All findings flow through the `-W`/`-w` pipeline, and since wave 5a-1 so does every docutils reporter record, with Sphinx's record grammar and order. |
| conf.py support | **Working (declarative subset)** | Multi-line lists/dicts/tuples, string concat, triple quotes parsed (2026-08); a dropped construct prints a notice with its line. Wave 5a-2: CPython 3.12's string escapes and number grammar, annotated and `;`-joined assignments, `def`/`class` scope; `rst_prolog`, `rst_epilog` and `source_suffix` must evaluate, or the build stops with a configuration error (exit 2; 1 in the native subcommand) that `-D` rescues in sphinx-build mode, except where conf.py sets the key as an attribute, as an item of an object other than `globals()`, `vars()` or `locals()`, or with `setattr` (7 of 9 measured corpora that set a prolog or epilog need the `-D`). Top-level conditional blocks are read last-wins and `+=`/`.append()`/`del` on other keys are dropped. Dynamic values await the M5 sidecar. |
| YAML/JSON config | **Working** | Serde defaults added 2026-08; partial configs load, both shipped YAML examples verified by tests. `--config` also accepts conf.py now. |
| CLI | **sphinx-build compatible** | Native `build/clean/stats` plus a full `sphinx-build` argument mode (2026-08): positional dirs, `-b html`, `-M html/clean`, `-D`/`-A`, `-d`, `-n`, `-q`, `-E`, `-a`, `-T`, `-t`, `-c`, `-j auto`, `-W`/`--keep-going`/`-w`, repeatable `-v`; pre-set `RUST_LOG` respected. Exit codes: 1 on errors/`-W`, 2 on usage/unsupported-builder/config errors (measured against sphinx-build 9.1.0); since wave 5a-1 a docutils reporter record never changes the exit status (Sphinx's rule), and sphinx-build mode's stderr carries the bare warning records; since wave 5a-2 every input that crashes Sphinx 9.1.0 exits 2, in both CLI modes, after the records Sphinx prints first. |
| CI/release | **Working** | The MSRV and beta legs test their claimed toolchains since #54 (2026-09). 2026-10: actions pinned to commit SHAs, `cargo deny` + dependency review + scheduled audit + OpenSSF Scorecard, release-please automation (release PR → tag → binaries with checksums and build-provenance attestations → crates.io), `scripts/install.sh` verifying checksums. |
| Dependencies | **Pruned 2026-08** | 16 zero-call-site deps removed (incl. pyo3/pythonize, which carried two RUSTSEC advisories and linked libpython into every build). Wave 4 added two with real call sites: `bincode` (environment + doctree persistence) and `ureq` with rustls (intersphinx inventory fetching; `resolver = "3"` keeps MSRV-incompatible versions out). minijinja/flate2 remain — flate2 is now live in the `objects.inv` reader; minijinja renders Sphinx's templates since wave 5b-1 (which also dropped `pathdiff`). 2026-10: lockfile refreshed past RUSTSEC-2026-0346/0347/0348/0349 (rustls), 0381 (webpki-roots), 0382 (rustls-webpki) and 0386 (tokio); `bincode` and `serde_yaml`'s `unsafe-libyaml` stay under documented exceptions in `deny.toml` (the safe-Rust YAML crate needs MSRV 1.89). |

**Update, 2026-10 (v0.6.0).** Three of the write-side artifacts are no longer dead
code: every build now writes `searchindex.js` (a port of Sphinx 9.1's `IndexBuilder`
fed from the resolved doctrees, with a Snowball English stemmer pinned by a
25,000-word fixture), `objects.inv` (the writer is live, from one `get_objects()`
port the search index shares) and `.buildinfo` (`stable_hash` over the `conf.py`
literals), each checked against real `sphinx-build` output (PRs #61, #62, #68,
@johnml1135). The same work added the **HTML differential oracle** (#63, #69):
1,264 core and 142 sphinx-needs reference builds by real Sphinx 9.1.0 /
sphinx-needs 8.5.0, compared file by file against the binary by an `#[ignore]`d
test that is red by design — 0 cases passed in 0.6.0, because **the page body was the
escaped-source placeholder**. That placeholder, `genindex.html`, `py-modindex.html`,
`search.html` and the reporter channel (docutils `system_message`s were recorded but
never printed, so a missing `include` file left `-W` green) are what M2 wave 5 is.

**Update, 2026-11 (M2 wave 5a-1, PR #83).** Wave 5 now ships in three stages
(U1, §M2), and the first PR of the first stage closes the reporter channel and the
read side: docutils' and Sphinx's read transforms run in Sphinx's order, so every
document's persisted doctree is Sphinx's post-read tree; every reporter record is
printed with Sphinx's record grammar and order (in sphinx-build mode as bare lines
on stderr and in the `-w` file; a record never changes the exit status, as in
Sphinx); the
citation and math domains, `only` evaluation and body toctree resolution joined the
resolve pass. The environment oracle is byte-exact on all 31 projects and 89
documents of that wave, and a strict gate compares the warning stream, exit class, `objects.inv`
and `searchindex.js` of all 1,261 runnable core HTML-oracle cases on every test run
(three image-scale warning streams open, owned by the writer).

**Update, 2026-12 (M2 wave 5a-2, PR #89).** The second PR completes read-side
parity: smart quotes, Sphinx's roles and custom roles, `rst_prolog`/`rst_epilog`,
`source_suffix` discovery with Sphinx's exclusions, root check and `contents`
fallback, Python's formatting of the numbering and man-page formats, the structure
directives and their transforms, Sphinx's extra directives, and exit 2 on every
input that crashes Sphinx 9.1.0. The environment oracle is byte-exact on 50
projects and 139 documents, the read-phase oracle on 765 cases, and no strict table
holds a 5a row. Still open in wave 5: the writer and alabaster (5b), and the
builders and multi-document chrome (5c). Open divergences are listed by owner in
[IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md#known-divergences-from-sphinx-910-m2-wave-5a-2).

**Update, 2026-12 (M2 wave 5b-1, PR #92).** The first of three pull requests of the
HTML writer. The M1 HTML stack is gone; Sphinx's `basic` theme and alabaster are
vendored verbatim with their notices; the template engine, the theme options, the
HTML configuration with Sphinx's records and errors, and the static files are ports
held to Sphinx 9.1.0's output. The HTML oracle's core profile was regenerated (1,691
cases) and a second strict gate compares every output file. Document pages stayed
the placeholder until wave 5b-2, and a project with another theme than alabaster or
`basic` is built with alabaster and prints a notice. What a user notices and what
is open:
[IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md#known-divergences-from-sphinx-910-m2-wave-5b).

**Update, 2026-12 (M2 wave 5b-2).** The second pull request of the HTML writer renders
the pages: document pages, `genindex.html`, `search.html`, the domain index pages,
`_sources/`, `_images/` and `_downloads/`, with the sidebar's toctree and the relations.
1,595 of the 1,688 runnable core oracle cases are equal to Sphinx in every file and in
the warning stream; the page gate's table went from 6,751 rows to 89. Sphinx's type
check and `-D` conversion cover every value it registers, a CI job runs the generator
checks, and `build --clean` can no longer delete a project's sources.

**Update, 2026-12 (M2 wave 5b-3).** The third pull request highlights code and so
finishes wave 5b. Pygments' lexers for Python, Python console sessions, Python
tracebacks, C and plain text, its HTML formatter and Sphinx's use of them are ported;
`highlight_options`, line numbers, emphasized lines and Sphinx's two lexer warnings
work, and an empty `language` ends the build as in Sphinx. 1,684 of the 1,688 runnable
core oracle cases are equal to Sphinx in every file and in the warning stream; one Ruby
block and three warnings of the C and C++ domains are left. What comes after:

- **5c**: the write set (which pages a build writes, `.buildinfo.bak`, modification
  times of copied files), `dirhtml` and `dummy`, building single documents, the
  benchmarks and the golden corpus.
- **More lexers**, without a wave yet: every other language, `guess`, and the options
  that belong to those lexers. Until then such code is plain text with a notice, and
  Sphinx's warnings about errors in it are missing.
- **M5**: the C and C++ domains, with the three warnings that are left.

What a user notices and what is open:
[IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md#known-divergences-from-sphinx-910-m2-wave-5b).

Full evidence (file:line per finding) lives in [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md).

## 3. Architecture blueprint (the spine everything hangs on)

The critical path is a **real doctree pipeline**. Themes, search, extensions,
sphinx-needs, and every output format hang off it. M1 left a built-but-unwired
stack beside it (`HTMLBuilder`, `TemplateEngine`, `SearchIndex`, `InventoryFile`,
`BuildEnvironment`, domain/directive validation), and M2 has wired or replaced all
of it except the write side: `src/env/` replaced `BuildEnvironment` and the domain
layer, `searchindex.js` and `objects.inv` are written by ports of Sphinx's own
code, and directive validation runs in the native `build` subcommand. The write
side was not revived: it is Sphinx's own. Since wave 5b-2 pages are rendered with Sphinx 9.1.0's
`basic` and alabaster 1.0.0 templates, vendored verbatim and run by minijinja
through a compatibility layer; wave 5b-1 landed that layer and deleted the M1
`HTMLBuilder`, `TemplateEngine`, `templates/` and `static/` (U4, §M2).

```
sources (.rst/.md) ──► Parsers (docutils-fidelity RST, MyST Markdown)
                          │  emit: typed doctree IR + source spans
                          ▼
                   Read phase (parallel)
                          │  per-doc: doctree, titles, TOC, labels, targets,
                          │  domain objects, needs, index entries, dependencies
                          ▼
                   BuildEnvironment (serialized cache, bincode)
                          │  merge → global toctree, relations (prev/next/parents),
                          │  numfig numbering, cross-ref resolution (domains +
                          │  intersphinx), transforms & post-transforms, events
                          ▼
                   Write phase (parallel)
                          │  doctree → HTML via theme templates (minijinja)
                          ▼
        outputs: pages, _static/_sources/_images/_downloads, genindex,
        domain indices, searchindex.js, objects.inv, .buildinfo, sitemap …
```

Load-bearing decisions:

1. **Typed doctree IR with docutils-equivalent node semantics** and source spans on
   every node. This is what `add_node`/transforms/i18n/needs all operate on.
2. **Two-phase build (read → resolve → write)** with an event bus mirroring Sphinx's
   events (`source-read`, `doctree-read`, `env-updated`, `doctree-resolved`,
   `html-page-context`, `build-finished`, …). Native extensions subscribe to the same
   lifecycle Python extensions expect — this is what makes the ecosystem portable.
3. **Extension ABI, native-first with an optional Python bridge.** Native Rust trait
   (`add_directive/add_role/add_transform/add_css_file/connect(event)`, plus an
   `html-collect-pages` equivalent so extensions can contribute non-doctree output
   pages — viewcode's `_modules/` needs it) for
   everything that doesn't need Python; a **sidecar CPython process in the project's
   venv** (JSON-RPC) for autodoc-class extensions. pyo3-in-process is *not* the plan:
   the sidecar isolates crashes, uses the project's venv, and keeps the core binary
   Python-free.
4. **`pyo3` stays out of the default build** *(removed 2026-08 — it linked libpython
   into every build with zero call sites, broke musl, and made Python an
   undocumented build dependency)*. The Python bridge arrives as an explicitly
   separate mechanism (sidecar process in M5), not a link-time dependency.
5. **conf.py strategy, two tiers.** Tier 1 (native): a real Python *parser* (not
   executor) handling the declarative 95% — multi-line lists, dicts, tuples, string
   concat, f-strings with literal parts — with **warnings for every dropped
   construct** (silent dropping is banned). Tier 2 (bridge): when the sidecar is
   available, execute conf.py in the venv exactly like Sphinx and serialize the
   namespace. `sphinx-ultra.toml/yaml` remains the native config path.
6. **Theme engine = minijinja + vendored theme packs.** Parse `theme.conf`/`theme.toml`,
   resolve inheritance chains across packages (`book → pydata → basic`), implement the
   Sphinx template contract (`pathto`, `toctree()`, `hasdoc`, sidebars, `css_tag`/
   `js_tag`, `theme_*` flattening, `html_context` passthrough), add `tobool`/`toint`
   filters, a `{% trans %}` → `gettext()` preprocessing pass, and the `_t` static-file
   templating pipeline. Vendor built assets from released wheels with a consolidated
   THIRD-PARTY-NOTICES file (all five target themes are MIT/BSD — verified viable).
7. **Byte-format compatibility at the seams**: `searchindex.js` (`Search.setIndex`
   schema + Snowball-equivalent stemming), `objects.inv` v2 (4-line header +
   zlib-compressed payload, emit **and** consume), needs.json (versioned schema with
   `field_type` annotations), anchor/permalink slugs (docutils id normalization).
   These formats are what let sphinx-ultra output interoperate with the ecosystem
   (themes' search UIs, intersphinx consumers, ubCode/needs tooling, deep links).

## 4. Milestones

Each milestone has acceptance criteria; a milestone is done when its criteria pass in
CI, not when its code merges. Versions are indicative; semver discipline starts at 1.0.
The version labels on the headings are the original estimates: 0.6.0 (2026-10-14)
shipped M2's search/inventory/`.buildinfo` artifacts and the HTML oracle rather than
M3, so M3 and later will release as 0.7 and up. release-please derives each version
from the commits since the last release (see [RELEASING.md](RELEASING.md)).

### M1 — v0.4 "Honest, solid core" (foundation repair)

The goal is that everything that *exists* works, everything that's *claimed* is true,
and CI can be trusted.

- **Correctness fixes** (all verified findings from the 2026-08 audit):
  - ✅ *(done 2026-08)* Relative `--source` crash; `[!seq]` classes (`[^/seq]`, Sphinx
    semantics); leading `^` in classes now literal (Sphinx semantics); Sphinx-parity
    directory pruning.
  - ✅ *(done 2026-08)* Pattern parity: `**` → Sphinx's `.*` semantics (no
    directory-boundary special case); class emission byte-identical to
    `_translate_pattern`; discovery suffix-filters after matching like
    `Project.discover`. Verified by a committed 881-case differential suite
    generated against `sphinx.util.matching` 9.1.0 — zero divergence.
  - ✅ *(done 2026-08)* Incremental cache: cache rendered output, never skip
    writing on hit, fix `--clean --incremental`, plumb
    `max_cache_size_mb`/`cache_expiration_hours`, honest eviction naming,
    config-change invalidation. (Also fixed in passing: warm-cache rebuilds
    deadlocked on a DashMap guard held across `alter` — caught by the E2E
    suite the moment `--incremental` got its first end-to-end test.)
  - ✅ *(done 2026-08)* Error pipeline: per-file failures become
    `BuildErrorReport`s (build continues), **non-zero exit code on errors**
    (sphinx-build parity: 1/2), real line numbers in toctree warnings, fix
    toctree false positives (captions, `Title <doc>`, `:glob:`,
    document-relative resolution).
  - ✅ *(done 2026-08)* Parser crash fixes: tab-indent panic, hyphenated directive
    names, `=`-underline title levels (docutils order-of-first-use).
  - ✅ *(done 2026-08)* Fix the two latent correctness defects in library code:
    reference-parser target/display inversion; constraint-engine `'static`
    transmute (templates now owned by the minijinja environment).
- **Repo & release hygiene:**
  - ✅ *(done 2026-08)* Commit `Cargo.lock`; `--locked` in CI/release. Delete
    `Cargo.toml.new`, `Cargo.lock.template`, `.packagename` after merging the useful
    metadata (`rust-version`, `keywords`, `categories`, `exclude`) into `Cargo.toml`.
  - ✅ *(done 2026-08)* Remove `pyo3`/`pythonize` (two RUSTSEC advisories, unblocks
    musl, drops the undocumented Python build dependency) and prune the other 14
    unused dependencies (syntect does not return: M2 wave 5b ports Pygments for
    highlighting, U3).
  - ✅ *(done 2026-08)* Gate `publish-crate` on `needs: [validate-version,
    build-release]`; add checksums (emitted per artifact, verified by install.sh);
    build the advertised `aarch64-unknown-linux-gnu` artifact.
  - ✅ *(done 2026-08)* MSRV: `rust-version = "1.85"` + MSRV CI job. Vacuous
    `integration_test.rs` step deleted, replaced by the E2E harness. Dependabot
    bumps applied in-repo (actions/cache 5, actions/checkout 6, criterion 0.7).
  - ✅ *(done 2026-08)* Fix `dev.sh serve` / `build.sh` references to the nonexistent
    `serve` command; backfill CHANGELOG entries for 0.2.0/0.3.0; update SECURITY.md
    (supported versions; delete claims about nonexistent subsystems).
- **Config loading that works:** ✅ *(done 2026-08)* `#[serde(default)]` across
  `BuildConfig` (partial YAML/JSON loads — verified on the repo's own examples);
  ✅ *(done 2026-08)* `--config conf.py` routed to the conf.py parser;
  ✅ *(done 2026-08)* conf.py parser upgraded to multi-line lists/dicts **with
  warnings on anything dropped**.
- ✅ *(done 2026-08)* **CLI foundation:** `sphinx-build`-compatible argument mode
  (positional `SOURCEDIR OUTPUTDIR`, `-b html` gate, `-M` make-mode — what
  quickstart Makefiles invoke — `-D key=value`, `-A key=value`, `-d doctreedir`,
  `-n`, `-q`, `-E`, `-a`, `-T`, `-t`, `-c`, `-j auto`, `--keep-going`, repeatable
  `-v`), global `--verbose`/`--config` (usable before or after the native
  subcommand), pre-set `RUST_LOG` respected. Parity measured against real sphinx-build
  9.1.0 (exit codes incl. `-W`'s collect-then-exit-1, `-M` output layout,
  message shapes). Companion executables: `sphinx-apidoc`/the 8.2+ `apidoc`
  extension ride M5 (autodoc bridge); `sphinx-autogen` is subsumed by M5
  autosummary stub generation; `sphinx-quickstart`-style scaffolding
  (`sphinx-ultra init`) lands in M7.
- ✅ *(done 2026-08)* **Wire the existing validation systems into the build**:
  directive/role validation on by default (`validate_directives`; Unknown stays
  silent; the `.. note:: inline` false-positive class fixed at parser+validator
  level, over-aggressive heuristics demoted) and `-n`/nitpicky cross-reference
  validation via the domain registry (`unknown document:`/`undefined label:`
  with line numbers; python-domain refs reported once as unvalidatable until
  the M5 sidecar). All findings flow through the standard warning pipeline so
  `-W`/`-w` see them. The constraint engine deliberately stays library-only
  until sphinx-needs items exist (M4) — nothing can produce `ContentItem`s yet.
- ✅ *(done 2026-08)* **End-to-end test harness** (the piece whose absence let the
  relative-path crash ship): `tests/e2e_cli.rs` runs the actual binary against
  fixture projects, asserting exit codes, warnings, and output tree. The
  commented-out `integration_test.rs` is deleted. (Grows with every subsequent
  M1 item.)

**Acceptance:** every command in README/getting-started works as written; both shipped
YAML examples load; `cargo test` includes E2E; pattern behavior matches Sphinx 9.1 in
a generated differential suite; releases are reproducible (`--locked`) and the publish
job cannot outrun validation; building requires no Python.

### M2 — v0.5 "A real doctree" (the parser milestone)

- **RST parser, docutils fidelity** (recursive descent, spans on every node):
  sections by adornment order (over/underline), transitions, paragraphs; **inline
  parser** (emphasis/strong/literal, roles incl. domain-qualified `:py:func:`,
  `~`/`.`/`!` modifiers, targets, references incl. anonymous/phrase, substitutions,
  footnote/citation refs, standalone links, escaping rules); bullet/enumerated/
  definition/field/option lists; grid + simple tables; literal blocks (incl. quoted,
  with the introducing paragraph kept), doctest and line blocks, block quotes with
  attribution; footnotes/citations with backlinks; hyperlink targets (internal,
  external, indirect, anonymous); substitution definitions incl. `|release|` etc.;
  comments; directive machinery with real option specs (typed conversion, content
  re-parsing, nesting) replacing the regex scanner.
- **Sphinx directives/roles on the new parser:** full `toctree` semantics (maxdepth/
  numbered/glob/hidden/includehidden/caption/titlesonly/reversed, `Title <doc>`,
  external URLs, `self`), `code-block`/`sourcecode`/`code` and `literalinclude`
  (all options; `:pyobject:` deferred to bridge), the `highlight` directive
  (`:linenothreshold:`/`:force:`) with `highlight_language`'s `default`
  fallback-guessing semantics and `pygments_style`, `include` (with `include-read`
  dependency tracking), admonitions incl. `:collapsible:` (8.2+) + `seealso` +
  `versionadded/changed/deprecated/removed` (+ dashed 9.x aliases), `only`/
  `ifconfig` tag expressions, `glossary`+`term`, `index` directive/role + genindex
  data, `math` + numbering + `eq`, `rst-class`, `hlist`, `rubric`, external-link
  roles (`pep`/`rfc`/`cve`/`cwe`), file-wide metadata (`:orphan:`, `:tocdepth:`,
  `:nosearch:`, `:nocomments:`), object-description anatomy incl. the no-index
  option family (`:no-index:`/`:no-index-entry:`/`:no-contents-entry:`/
  `:no-typesetting:` plus the legacy `:noindex:` spelling), `rst_prolog`/
  `rst_epilog` injection and `default_role`/`primary_domain`, `image`/`figure`
  with copying and `_images/` collision handling, `csv-table`/`list-table`/`table`.
- **Markdown (MyST core)** on markdown-it-compatible tokens: CommonMark + GFM tables,
  ```` ```{directive} ```` fences, `{role}` syntax, `(name)=` targets, front-matter,
  colon fences, and the common extension set (deflist, dollarmath, tasklist,
  substitution, attrs); shares the directive/role registries with RST.
- **Environment & resolution:** `BuildEnvironment` becomes real and serialized
  (bincode): global toctree graph → relations (parents/prev/next), numfig numbering,
  std domain (labels, `ref`/`numref`/`doc`/`term`/`option`/`envvar` roles plus the
  std directives — `program`/`option` with program-scoping and unscoped-fallback
  lookup, `envvar`, `confval` (7.4+, `:type:`/`:default:`), `describe`/`object`,
  `default-domain` — and duplicate-label warnings), py domain object registration
  from `py:*` directives with the object-signature config family
  (`maximum_signature_line_length` + per-domain variants, `toc_object_entries(_show_parents)`,
  `add_function_parentheses`), genindex + domain indices data, dependency-driven
  incremental invalidation (includes, images, literalinclude files, templates,
  config `rebuild` classes).
- **objects.inv:** byte-correct reader (binary-safe zlib) + writer; **intersphinx**
  resolution with cache, `intersphinx_mapping`, `:external:` roles,
  disabled-reftypes, and the shared HTTP config group (`tls_verify`/`tls_cacerts`/
  `user_agent`, also used by linkcheck in M3).
- **HTML writer v1:** doctree → HTML through Sphinx 9.1.0's `basic` and alabaster
  1.0.0 templates, vendored verbatim and rendered by minijinja through a
  compatibility layer (the M1 `HTMLBuilder`/`TemplateEngine` are deleted, not
  revived — U4): real pages with title, headerlinks/permalinks (docutils-compatible
  slugs), local TOC, relbar prev/next, genindex, `_sources` copies, `.buildinfo`
  (Sphinx's config+tags-hash format, byte-verified in the differential harness),
  `objects.inv`, canonical URLs. Syntax highlighting through a port of Pygments
  2.21.0 (U3).
- Builders: `html`, `dirhtml`, `dummy`.

**Sequencing amendment (recorded 2026-08-31, M2 wave 4).** Scope is unchanged; the
order inside M2 is not. Wave 4 delivered the environment, resolution, `objects.inv`
and intersphinx bullets above, but **py-domain object registration moved to a new
wave 4.5**, together with everything that depends on it:

- py-domain object registration from `py:*` directives, and the object-signature
  config family (`maximum_signature_line_length` + per-domain variants,
  `toc_object_entries`/`toc_object_entries_show_parents`,
  `add_function_parentheses`);
- domain indices — `py-modindex`;
- `include`/`literalinclude`, deferred by wave 3 (both need per-line provenance),
  which are also the remaining file-dependency sources for incremental rebuilds.

Reason: wave 3 deferred object descriptions, so entering wave 4 there was no doctree
substrate to register *from* — `.. py:function::` was an unknown-directive error, and
registration with nothing to register is untestable. Wave 4 built the generic
object-description anatomy and proved it on the std domain's directives (`option`,
`envvar`, `confval`, `describe`, `program`); wave 4.5 puts the py domain on top of it.
**Wave 4.5 delivered 2026-09-04**, all three bullets: the py domain (fourteen
directives with a real signature grammar, registration, cross-reference resolution)
and the ten-key object-signature config family; `py-modindex` data; and
`include`/`literalinclude` over a new per-line provenance layer, which ends the
images-only limitation on incremental rebuilds. The consequences this amendment
listed are gone: the nitpicky skip notice no longer covers Python references (it
survives only for the `c`/`cpp`/`js`/`rst` domains M5 adds), and file dependencies
now include every included file. Evidence: the environment oracle at 29 projects /
84 documents and the read-phase doctree oracle at 489 cases, both zero divergence
(31 projects / 89 documents, every exemption table empty, and 493 cases on the
post-read tree after wave 5a-1; 50 projects / 139 documents and 765 cases after
wave 5a-2; 791 cases after wave 5b-1).

**Wave 4.75 (0.6.0, 2026-09-22 → 2026-10-13, @johnml1135 with review fixes by Claude).**
Delivered ahead of wave 5 from the write-side bullets above: the Sphinx-format
`searchindex.js` (`IndexBuilder` port + Snowball English, `resolve_toctree`),
`objects.inv` written by the live build, `.buildinfo` with Sphinx's hashes computed
from the `conf.py` literals, and the HTML/needs.json differential oracle with its
generator, locked uv profiles, manual regeneration workflow and report. Wave 5 is
therefore exactly the HTML writer, the three index/search pages, the asset pipeline
and the reporter channel.

**Wave 5 amendment (recorded 2026-11-22, U1–U4).** Research into the writer showed
that the read transforms gate it (without them it would see `refname` references,
unnumbered footnotes and leaked `system_message`s) and that byte parity needs Sphinx's
own theme and Pygments' own token stream. So:

- **U1. Wave 5 ships in three stages.** **5a, read-side parity** (two PRs: 5a-1 the
  read transforms, the reporter channel, the citation and math domains and body
  toctree resolution — delivered 2026-11, PR #83; 5a-2 smart quotes, Sphinx's generic
  roles and read-side config including `rst_prolog`/`rst_epilog`, and the structure
  directives — delivered 2026-12, PR #89); **5b, the HTML writer and the default theme** (single-document page
  parity); **5c, builders, multi-document chrome, performance and the golden corpus**
  (`dirhtml`/`dummy` oracle cases, the bench rewrite with regression gates, Sphinx's
  warm-build write set). The acceptance oracle is the HTML oracle's core profile
  (1,688 runnable cases since wave 5b-1, 1,261 before); 5a is accepted on the warning stream,
  exit class, `objects.inv` and `searchindex.js`, 5b on the pages.
- **U2. Alabaster 1.0.0 moves from M3 into wave 5b**: every oracle page is rendered
  with Sphinx 9.1.0's default theme, so body-only parity would turn no case green.
- **U3. Highlighting is a port of Pygments 2.21.0** (the Python, Python console, text
  and C lexers and `HtmlFormatter`), not syntect: byte parity needs Pygments' token
  stream, and a prototype matched Pygments on 7.67M tokens. Wave 5b.
- **U4. Templates are Sphinx 9.1.0 `basic` + alabaster 1.0.0, vendored verbatim and
  rendered by minijinja through a compatibility layer** (blocks hoisted out of
  macros, a `{% trans %}` rewrite, markupsafe escaping, Python's entity table for
  `striptags`, Sphinx's filters and globals). The M1 `HTMLBuilder`,
  `TemplateEngine`, `templates/` and `static/` are deleted in wave 5b, not revived
  (done in wave 5b-1).

**Wave 5b amendment (recorded 2026-12-22; decided 2026-12-15, on the design of
wave 5b).** It changes U1, U4 and two decisions on the oracle (U6, U8) that were
not listed here before:

- **Wave 5b ships in three pull requests**: 5b-1 templates and static files (PR #92,
  done), 5b-2 the pages (PR #94, done), 5b-3 highlighted code and the rest (done).
- **U1, and U7 (what wave 5c owns)**: the sidebar's toctree and the relations between
  pages (previous, next, parents) are part of 5b, not 5c, because every alabaster page
  shows them. 5c keeps the `dirhtml`/`dummy` cases, the golden corpus, the benchmarks
  and Sphinx's warm-build write set.
- **U4**: where a macro holds a `{% block %}`, which minijinja does not accept, the
  whole macro becomes a block. This replaces U4's "blocks hoisted out of macros".
- **U6 (acceptance)**: the denominator is the number of runnable cases of the
  regenerated core profile, **1,688**, not 1,261. The 3 cases that crash Sphinx are held
  to the exit status and the warning stream; their files are never compared.
- **U8 (regeneration)**: the core profile was regenerated once, on Linux, with
  `SOURCE_DATE_EPOCH=1700000000` exported; the harness exports the same value. The
  sphinx-needs profile keeps its older references and runs without it.
- **Themes**: `alabaster` and `basic` only. Decided on 2026-12-22: another theme is built
  with alabaster, prints a notice, and its `html_theme_options` are ignored. This replaces
  the two rows of the wave 5b design under which such a theme ended the build with an
  error.
- **Highlighting**: one Ruby block of the oracle stays different after 5b, because only
  the lexers of U3 are ported, and the one for Python tracebacks, which wave 5b-3
  added. The markup docutils itself gives the tokens of `include` with `:code:` was
  left out.
- **Licences**: the crate's expression names the licences of the vendored and ported
  parts, with their texts in `vendor/LICENSES/`.

**Acceptance:** a golden-corpus differential harness (§10) builds a set of real-world
Sphinx projects with both `sphinx-build` and `sphinx-ultra` and diffs normalized
doctree/HTML output; corpus includes at least one nontrivial OSS project's docs
building with zero missing constructs; toctree/numfig/xref behavior matches Sphinx on
the corpus; anchors byte-match Sphinx for the corpus pages.

### M3 — v0.6 "Themes & search"

- **Theme engine** per §3.6: theme.conf/theme.toml, cross-package inheritance,
  options merging with unknown-option warnings, structured option values, user
  `templates_path` overrides with `!`-prefix parent lookup, `_t`/`.jinja` static
  templating, per-theme Pygments styles incl. dark variants, and loading of vendored
  theme `locale/` catalogs backing `_()`/`gettext` (sphinx-rtd-theme's chrome is
  translated; without this, non-English builds render English chrome).
- **Theme wave 1:** `basic` + **alabaster** (bootstraps the machinery; moved into
  M2 wave 5b, U2) → **sphinx-rtd-theme** (pure Jinja, biggest installed base; exact
  `wy-*` DOM) →
  **furo** (small native shim: nav-tree checkbox injection, CSS-variable emission,
  source-link synthesis).
- **Search, byte-compatible:** `searchindex.js` in `Search.setIndex` schema
  (docnames/docurls/filenames/titles/terms/titleterms/alltitles/indexentries/objects/
  objtypes/objnames/envversion) — **delivered in 0.6.0** for English: the index side
  ports Sphinx's own `SearchEnglish` (Snowball English, as `snowballstemmer` stems it),
  pinned by a 25,000-word fixture. Remaining: Snowball for da/de/es/fi/fr/hu/it/nl/no/
  pt/ro/ru/sv/tr with the same generated parity mechanism, and a verified match
  between the indexed terms and the stemmer in the shipped `searchtools.js` (Sphinx's
  JS side), since the two must agree or search breaks. CJK segmentation (ja MeCab/TinySegmenter-class, zh jieba-class) is deferred
  to M7. Ship working `searchtools.js`/`language_data.js`/`sphinx_highlight.js`/
  `documentation_options.js`, render `search.html`/`genindex.html`/domain indices
  from real templates.
- **Asset pipeline:** `html_static_path`/`html_extra_path`, `html_css_files`/
  `html_js_files` with priorities and attribute tuples, `html_logo`/`html_favicon`,
  real (not shim) core JS, `html_baseurl`, OpenSearch emission.
- Builders: `singlehtml`, `linkcheck` (full `linkcheck_*` config), `text`.
- **`sphinx-ultra serve`**: watch (notify crate, debounced/coalesced, output-dir +
  user `--ignore` rules) + in-process incremental rebuild + websocket live-reload
  **injected into pages as served, never written into the build output** (per-page
  reload when the dirty set is small) + structured error overlay + sphinx-autobuild
  ergonomics parity (`--port` incl. 0, `--host`, `--open-browser`, `--pre-build`).
  Post-M5: also watch bridged-extension inputs (autodoc'd Python modules) with a
  kept-warm sidecar. This is the sphinx-autobuild replacement and the headline DX
  win (millisecond no-op rebuilds; see
  [research/extensions.md](research/extensions.md)).

**Acceptance:** the five wave-1/2 themes render the differential corpus with correct
navigation (collapse/current classes), working client-side search (query parity spot
checks vs Sphinx-built sites), theme options honored; a visual-regression suite
(screenshot diff) covers key pages per theme; `serve` sub-100ms incremental rebuild
on a 1k-file corpus.

### M4 — v0.7 "Extensions wave 1 (native)"

Native implementations on the extension ABI (each with per-extension conformance
tests against upstream output). Ordered by leverage:

1. `sphinx.ext.mathjax` (S) — node visitors + conditional asset injection
2. **sphinx-copybutton** (S) — first third-party: assets + config-templated JS
3. `sphinx.ext.extlinks` (S) — config-defined roles + hardcoded-link detection
4. `sphinx.ext.autosectionlabel` (S) — resolver pass + dup-label semantics
5. `sphinx.ext.todo` (S) — *the collector-pattern proving ground* (custom node, env
   storage, `doctree-resolved` aggregation, parallel merge)
6. `sphinx.ext.ifconfig`, `sphinx.ext.duration`, `sphinx.ext.githubpages` (S each)
7. **sphinx-sitemap** (S) + **sphinxext-opengraph** (S/M) + **sphinx-notfound-page**
   (S) + **sphinx-favicon** (S) — the RTD SEO plumbing set
8. `sphinx.ext.graphviz` (M) — `dot` subprocess, content-hash caching, svg/png+maps
9. **sphinxcontrib-mermaid** (S/M) — raw client-side mode first, `mmdc` later
10. **sphinx-design** (L) — grids/cards/dropdowns/tabs/badges/icons; ships the
    sphinx-tabs compat shim
11. `sphinx.ext.napoleon` (M) — pure text transform, Google+NumPy grammars (runs
    against docstrings from the bridge later; useful immediately for `py:*` content)
12. **myst-parser extended surface** — remaining MyST extensions to full parity
13. **sphinx-togglebutton**, **sphinx-last-updated-by-git** (S each)
14. `sphinx.ext.viewcode` HTML side (`_modules` pages) behind a static source-path
    provider (full fidelity arrives with the bridge)
15. **pydata-sphinx-theme** + **sphinx-book-theme** (theme wave 2; the `generate_*`
    helper family implemented natively against our toctree model)

**Acceptance:** a curated corpus of real projects using these extensions builds with
output parity; the "classic stack minus autodoc" (napoleon+intersphinx+myst+
copybutton+design) is green end-to-end.

### M5 — v0.8 "Python bridge (autodoc et al.)"

- **Sidecar protocol:** `sphinx-ultra-bridge` — a small Python package installed in
  the project's venv; JSON-RPC over stdio; warm process reused across rebuilds;
  crash-isolated; parallel-safe.
- **`sphinx.ext.autodoc`** (XL): documenter RPC (module → members/signatures/
  docstrings/source locations), all `auto*` directives, `autodoc_*` config,
  `autodoc-process-docstring`/`-signature`/`-skip-member` event parity (napoleon and
  typehints hook these — ours run natively on the returned docstrings); generated-rST
  re-parsing with source mapping; `autodoc_mock_imports`.
- **`sphinx.ext.autosummary`** (L): stub generation via minijinja from sidecar member
  trees; derived-artifact tracking in incremental builds.
- **sphinx-autodoc-typehints** (M) + core `autodoc_typehints=description` parity.
- **`sphinx.ext.viewcode`** full fidelity; **`sphinx.ext.linkcode`**;
  `sphinx.ext.inheritance_diagram` (bridge introspection + native graphviz).
- **nbsphinx/myst-nb native subset** (M): parse `.ipynb` JSON, render pre-executed
  outputs natively (covers the execute-in-CI workflow); kernel execution via sidecar
  later (XL tail).
- **conf.py tier-2**: execute conf.py in the venv via the sidecar; `setup(app)`
  inline-extension shim for the events/APIs we expose.
- Optional static-analysis fallback (griffe-style, no imports) as an opt-in fast
  path, clearly labeled not-bug-compatible.

**Acceptance:** a real Python library's docs (autodoc+napoleon+typehints+viewcode+
intersphinx) build with API pages at parity with Sphinx on the differential harness;
the sidecar survives module import errors without killing the build; a warm rebuild
after a docstring change is <500ms on the corpus project.

### M6 — v0.9 "sphinx-needs, first-class"

Target: sphinx-needs **8.3** semantics (verified inventory:
[research/sphinx-needs.md](research/sphinx-needs.md)), with
legacy 7.x spellings accepted-and-warned. Order of attack:

1. **Core need objects:** `needs_types`-driven directive synthesis, all need options,
   hash-identical ID generation (projects diff needs.json — byte fidelity matters),
   parts (`:np:`), nested needs, `needs_fields` typed fields (+ legacy
   `needs_extra_options`/`needs_global_options` translation), templates/
   `jinja_content` via minijinja, `list2need`.
2. **Filter engine:** Python-expression evaluator with CPython semantics (the
   load-bearing subsystem — reuse/replace the existing `ExpressionEvaluator`, which
   handles only `==`/`!=`/`in`/`and`/`or`/`not` today), the 8.1 fast-path optimizer,
   filter caching, `c.this_doc()`, `var.*` variants, filter-code/`filter_func` gated
   behind the sidecar.
3. **Presentation:** `needtable` (+DataTables assets), `needlist`, `needflow`
   (PlantUML **and** Graphviz engines), `needpie`/`needbar` (native chart renderer —
   plotters or SVG generation), `needgantt`/`needsequence`, `needuml`/`needarch`
   (Jinja-templated PlantUML with `flow/ref/uml/import` context), `needextract`,
   `needreport`, `if` directive.
4. **Data flow:** `needextend`, `needimport` (file/URL), `needs_external_needs`,
   **needs.json import/export at full fidelity** (versions, `needs_schema`,
   `field_type`, reproducible mode, per-id files, `needs` builder + `needs_build_json`),
   `needumls`/`:save:` export, permalinks. **Incremental-build correctness is a
   MUST here:** needs data persists in the serialized `BuildEnvironment`, changes to
   any need invalidate dependent filters/tables/flows, and `-E` re-fetches remote
   `needimport`/external sources (normal incremental builds reuse them).
5. **Links:** `needs_links` config, all link-type fields + backlinks, conditional
   links `ID[expr]`, dead-link handling, `needs_string_links`, `:need:`/
   `:need_outgoing:`/`:need_incoming:`/`:need_count:` roles with Jinja role
   templates (8.3), the 8.2 variant system (`needs_variant_data(_file)`, `var.*`
   filters, the `:variant:` role, per-field `parse_variants` `[variant]:value`
   option parsing, legacy `needs_variants` accept-and-warn).
6. **Dynamic functions:** `[[...]]`/`:ndf:` with the built-in set (`copy`,
   `check_linked_values`, `calc_sum`, `links_from_content`, …); custom Python
   functions via sidecar.
7. **Constraints & schema validation:** wire the (fixed) constraint engine to real
   needs with `needs_constraints` parsed from config; the 6.0+ JSON-schema system
   (`needs_schema_definitions`, local/network/network_back, severities,
   `schema_violations.json`) on a Rust JSON-schema engine — the one place we should
   handily beat upstream's jsonschema-rs numbers.
8. **Layouts/styles:** grid renderer, `<<meta()>>` layout-function mini-language,
   built-in layouts/styles, three CSS themes, Feather icons; `needs_warnings`.
9. **Services** (github, custom via sidecar) — last; open-needs is gone upstream.
10. **API surface:** a Rust equivalent of `sphinx_needs.api`
    (`add_need_type`/`add_field`/`add_dynamic_function`/`add_warning`, runtime
    `add_need`/`add_external_need`/`del_need`/`get_needs_view`) plus a sidecar shim
    mirroring it for Python extensions — third-party extensions calling
    `sphinx_needs.api` are the main ecosystem-compat risk.

**Pipeline ordering contract** (semantics-bearing, per upstream): collect →
`needextend` → dynamic functions → backlink computation → constraints/schema/
warnings → render. Getting this order wrong silently changes needextend/dynamic-
function/backlink results.

**Acceptance:** the sphinx-needs official demo/docs project builds with matching
needs.json (normalized diff), matching filter results, and rendered needs/tables/
flows; a corpus case exercises the needextend + dynamic-functions + backlinks
interaction; an incremental rebuild after editing one need correctly refreshes
dependent tables/flows; ubCode consumes our needs.json without complaint; schema
validation throughput ≥ upstream jsonschema-rs baseline.

### M7 — v1.0 "Production"

- **i18n:** `gettext` builder (`.pot` emission), `.po/.mo` consumption with
  doctree-level replacement, `locale_dirs`, Sphinx UI-string catalogs, sphinx-intl
  interop, `figure_language_filename`, translation-progress classes.
- Builders: `latex` (+`latexpdf`), `man`, `epub`, `texinfo`, `gettext`, `xml`/
  `pseudoxml`, `json` — `latex`/`man` to real-world quality, the rest to conformance.
- c/cpp/js/rst domains (cpp is compiler-frontend-sized; scope: parse-and-link parity
  for common declarations, documented limitations beyond).
- `doctest`/`coverage` builders via sidecar; `imgmath` + `sphinx.ext.imgconverter`
  (ImageMagick fallback, pairs with per-builder image candidates);
  `sphinxcontrib-plantuml` parity (shared with needs); **breathe-alternative**:
  native Doxygen-XML reader targeting breathe's directives (strategic C++
  audience); CJK search segmentation (ja/zh); legacy built-in themes (classic,
  nature, sphinxdoc, …) vendored to conformance (not pixel) quality;
  `sphinx-ultra init` project scaffolding (sphinx-quickstart equivalent).
- **Multi-version builds** as a first-class CLI feature (`sphinx-ultra multiversion`)
  rather than extension compat (the salvaged idea from the discarded `--all-projects`
  patch, redesigned: proper flag passthrough, error propagation, non-zero exits,
  isolated outputs).
- **Performance targets, enforced in CI:** 10k-file corpus full build < 10 s;
  incremental single-file rebuild < 100 ms; peak RSS < 1 GB on the 10k corpus;
  benchmark regression gate (criterion + tracked baselines).
- **Stability guarantees:** semver policy, MSRV policy (N-2), extension-ABI stability
  statement, deprecation policy, fuzzing (parser + patterns) in CI, `cargo audit`/
  `cargo deny` gates, signed releases + SBOM, PyPI wheels (`pip install sphinx-ultra`
  via maturin) alongside crates.io/binaries/Homebrew.
- **Dogfood:** this repo's documentation site is built and published by sphinx-ultra
  (closes [#16](https://github.com/salioglu/sphinx-ultra/issues/16)), using a wave-1
  theme, search, needs pages, and the differential harness as a public compat report.

**Acceptance ("1.0 gate"):** ≥ 25-project public compatibility corpus (incl. CPython
devguide-class, an RTD-theme project, a furo project, a pydata project, a needs
project) building at parity with published diff reports; zero known
correctness-class bugs older than one release; all production workflows (§9) green
for three consecutive releases.

### Post-1.0

`htmlhelp`/`qthelp`/`applehelp`/`devhelp` shells, `sphinx-gallery` (bridge),
`sphinxcontrib-spelling`-equivalent native lint, MyST-NB kernel execution,
sphinx-multiversion extension shim, ablog (works if directive/domain API parity
holds — harness-tracked), WASM plugin ABI for sandboxed third-party extensions,
incremental search-index updates, KaTeX/typst server-side math option, a shibuya
theme pack, and sphinx-immaterial (needs a bespoke strategy beyond vendored
templates — deep Python coupling; explicitly out of scope for the standard
JinjaTheme path).

## 5. Theme support matrix

Verified popularity (pypistats/GitHub, 2026-08); strategies from the theme research
(all licenses verified vendoring-compatible; assets vendored from released wheels,
never git trees):

| # | Theme | DL/mo | Strategy | Native shim required | Milestone |
|---|---|---:|---|---|---|
| 1 | **alabaster** (default) | 29.8M¹ | Vendor + minijinja | `_t` static templating; Pygments style table | M2 wave 5b (U2) |
| 2 | **sphinx-rtd-theme** | 14.5M | Vendor + minijinja (pure Jinja) | none (needs exact toctree HTML, `toint`/`tobool`, and vendored jQuery from sphinxcontrib-jquery — a separate package from the theme wheel) | M3 |
| 3 | **furo** | 1.1M² | Vendor (furo + basic-ng) + shim | nav-tree checkbox rewrite; CSS-variable emission; source links (~300 lines) | M3 |
| 4 | **pydata-sphinx-theme** | 4.7M | Vendor + largest shim | `generate_header_nav_html`/`generate_toctree_html`/`generate_toc_html`, edit-URL provider, version switcher | M4 |
| 5 | **sphinx-book-theme** | 1.2M | Delta on pydata | launch/repo button URL synthesis | M4 |
| 6 | shibuya (stretch) | 0.2M | Vendor + minijinja | none expected | post-1.0 |

¹ inflated (hard dep of Sphinx) — still mandatory as the default theme.
² furo's mindshare (default for pip/attrs/urllib3-class projects) far exceeds its raw downloads.

Cross-cutting theme contract (built once, in M3): theme resolution/inheritance,
template context + `toctree()` callable with exact `toctree-l1 current` DOM, Jinja
dialect additions, byte-compatible search stack, wheel-based asset vendoring with
THIRD-PARTY-NOTICES. Unvendored third-party themes load best-effort through the same
path with a "Python hooks won't run" warning.

## 6. Extension support matrix

The 16-extension support target (verified downloads 2026-08; NATIVE = pure Rust,
BRIDGE = Python sidecar, HYBRID = split):

| # | Extension | DL/mo | Strategy | Size | Milestone |
|---|---|---:|---|---|---|
| 1 | sphinx.ext.**autodoc** | built-in | BRIDGE | XL | M5 |
| 2 | sphinx.ext.**autosummary** | built-in | BRIDGE | L | M5 |
| 3 | sphinx.ext.**napoleon** | built-in | NATIVE (text transform) | M | M4 |
| 4 | **sphinx-autodoc-typehints** | 9.1M | BRIDGE (thin, on autodoc) | M | M5 |
| 5 | sphinx.ext.**intersphinx** | built-in | NATIVE | M | M2 |
| 6 | sphinx.ext.**viewcode** | built-in | HYBRID | M | M4/M5 |
| 7 | **myst-parser** | 8.1M | NATIVE (second parser front-end) | XL | M2 (core) / M4 (full) |
| 8 | **sphinx-copybutton** | 7.6M | NATIVE | S | M4 |
| 9 | **sphinx-design** | 10.1M | NATIVE (+sphinx-tabs shim) | L | M4 |
| 10 | sphinx.ext.**mathjax** | built-in | NATIVE | S | M4 |
| 11 | **sphinxcontrib-mermaid** | 6.4M | NATIVE (raw mode; `mmdc` later) | S–M | M4 |
| 12 | sphinx.ext.**graphviz** | built-in | NATIVE (subprocess) | M | M4 |
| 13 | sphinx.ext.**extlinks** | built-in | NATIVE | S | M4 |
| 14 | sphinx.ext.**autosectionlabel** | built-in | NATIVE | S | M4 |
| 15 | sphinx.ext.**todo** | built-in | NATIVE (collector prototype) | S | M4 |
| 16 | **nbsphinx / myst-nb** | 1.9M/0.9M | HYBRID (native pre-executed; kernel via bridge) | XL | M5 |

Plus **sphinx-autobuild** (5.7M) — replaced by first-class `sphinx-ultra serve` (M3),
and **sphinx-needs** — first-class core (M6), not an extension.

Runners-up tracked in-roadmap: sitemap/opengraph/notfound-page/favicon/togglebutton/
last-updated-by-git/githubpages/ifconfig/duration (all NATIVE S, folded into M4);
plantuml (M, with needs); doctest/linkcode/inheritance_diagram (bridge, M5/M7);
breathe → native Doxygen-XML reader (M7); spelling (native lint, post-1.0);
sphinx-gallery (bridge, post-1.0); sphinx-hoverxref (skip — archived upstream,
absorbed by RTD Addons); sphinx-tabs (compat shim over sphinx-design).

## 7. Sphinx feature coverage commitments

The full inventory (verified against Sphinx 9.1 in August 2026) lives in
[research/sphinx-features.md](research/sphinx-features.md) (companions:
[themes](research/themes.md), [extensions](research/extensions.md),
[sphinx-needs](research/sphinx-needs.md)) and will be encoded into the
differential harness; tier roll-up:

- **Tier 0 — required for the drop-in claim** (M1–M3): full docutils RST; toctree
  semantics; std+py domains; all cross-reference and semantic roles; conf.py strategy;
  html/dirhtml; theming contract incl. `basic` lineage; searchindex.js + searchtools;
  objects.inv emit+consume; intersphinx; nitpicky + `suppress_warnings`; genindex +
  py-modindex; permalink/anchor-slug byte compatibility; numfig; incremental
  semantics (`rebuild` classes, `-E`, `-a`); event bus + `add_*` extension API;
  `_sources`/`_static`/`_images`/`_downloads` layout; `.buildinfo`; exit codes.
- **Tier 1 — most real projects** (M4–M7): MyST full surface; autodoc/napoleon/
  autosummary/typehints; linkcheck; gettext/i18n; latex + man; viewcode/extlinks/
  todo/graphviz/autosectionlabel; c/cpp/js domains; dark-mode Pygments; sitemap/404/
  OGP; parallel read+write; `-W --keep-going`; `html_sidebars`/`html_additional_pages`;
  `source-read`/`include-read` hooks; image candidates by builder (smartquotes
  landed in M2 wave 5a-2).
- **Tier 2 — long tail** (M7+): epub/texinfo/text/xml/changes; help builders;
  doctest/coverage; the rst domain (`productionlist` landed in M2 wave 5a-2);
  imgmath; `template_bridge`;
  serialized-HTML builders.

Anything not listed is still in scope (no exclusions) — unlisted items default to
Tier 2 and get a tier assignment when the differential harness first encounters them.

## 8. sphinx-needs coverage commitments

Parity target sphinx-needs 8.3 (see M6 for sequencing). MUST-level items:
need-directive family with typed `needs_fields`, hash-identical IDs, parts/nesting;
the Python-semantics filter engine with 8.1 fast paths; needtable/needlist/needflow
(both engines)/needpie/needuml; needextend/needimport/external needs; needs.json
byte-fidelity both directions; full link model incl. backlinks and conditional links;
dynamic functions; constraints + 6.0 schema validation with `schema_violations.json`;
layout grid system + styles + CSS themes; `needs_warnings`; `needs_from_toml`
(ubproject.toml ecosystem). Python callables in conf.py (custom dynamic functions,
callable `needs_warnings` entries, services, `filter_func`, and the
`sphinx_needs.api` shim) ride the sidecar; this is the only sphinx-needs area whose
fidelity is contingent on the bridge — and it is scoped, not excluded. As with §7,
any sphinx-needs item not named here defaults to a scheduled (never excluded) slot
and gets an explicit milestone when the M6 harness first encounters it.

## 9. Production-readiness workstream (continuous, starts in M1)

| Area | Commitment |
|---|---|
| CI | 3-OS matrix + MSRV job + `--locked`; fmt/clippy `-D warnings`; cargo-audit + cargo-deny; coverage gate; benchmark regression gate; E2E suite; differential-corpus job (nightly); fuzzing (parser, patterns) |
| Releases | release-please PR → tag→version validation → build (6 targets incl. aarch64-linux and musl) → SHA-256 checksums + build-provenance attestations → gated crates.io publish; reproducible with committed Cargo.lock; CHANGELOG enforced by release script |
| Packaging | crates.io (clean metadata, exclude list), GitHub binaries, PyPI wheels via maturin (post-M5), Homebrew tap; install.sh target list generated from the release matrix; checksum-verified installs |
| Runtime deps | Core binary: zero (no Python, static musl build); bridge features degrade gracefully with actionable messages |
| Exit codes & CI trust | Errors → non-zero always; `-W` semantics; `--keep-going`; structured warning categories with `suppress_warnings` |
| Docs honesty | Every capability claim in README/docs backed by a test; performance numbers only from the benchmark suite with corpus + hardware stated; IMPLEMENTATION_STATUS regenerated from the audit, updated per merge |
| Governance | semver from 1.0; MSRV N-2; deprecation windows ≥ 2 minors; SECURITY.md kept truthful; issue templates already in place |

## 10. Testing strategy

1. **Unit tests** per module (exists; extend to the new parser node-by-node).
2. **E2E CLI tests**: run the binary on fixture projects; assert exit codes, warning
   text, output tree (new in M1 — this is the class of test whose absence shipped the
   relative-path crash and the unloadable YAML examples).
3. **Differential harness** (the backbone, M2+): build a corpus with real
   `sphinx-build` (pinned 9.1.0 in locked `uv` profiles under `tools/oracle_profiles/`,
   generated on Linux by the manual `html-oracle.yml` workflow) and sphinx-ultra;
   compare the whole output tree, `searchindex.js`, `objects.inv`, `needs.json`,
   warnings and exit class. **Exists since 0.6.0** (`tests/html_differential.rs`,
   1,691 core + 142 sphinx-needs cases since M2 wave 5b-1); its exhaustive run over
   the core cases passes since wave 5b-3 (1,684 of 1,688 equal, the other 4 listed in the
   exemption tables), and its report is the per-case compat ledger. Two
   strict gates hold every output of the core cases on each test run. Every compatibility claim in docs links to
   a green harness run.
4. **Generated parity tests**: pattern matching and anchor slugs generated
   directly against `sphinx.util.matching`/docutils id rules (catches the `**`-class
   divergences mechanically).
5. **Visual regression** per theme (M3+): headless screenshots of corpus pages.
6. **Property tests** (proptest, already a dev-dep): parser never panics on arbitrary
   input (the tab-indent panic class); pattern translate/match round-trips.
7. **Performance benchmarks** with regression gates; the current bench suite is
   rewritten with the HTML writer (it still hands the parser a nonexistent `test.rst`
   and panics; CI only compiles it).
8. **Fuzzing** (cargo-fuzz) for the RST/MyST parsers and objects.inv reader.

## 11. Risks

| Risk | Mitigation |
|---|---|
| RST parser fidelity is a long tail (docutils has 20 years of edge cases) | Differential harness from day one; corpus-driven prioritization; property/fuzz testing; treat docutils source as the spec |
| conf.py is arbitrary Python | Two-tier strategy (native parser with loud warnings + sidecar execution); corpus telemetry on which constructs actually appear |
| cpp domain is compiler-frontend-sized | Scoped parity (common declarations), documented limits, breathe-XML alternative for serious C++ users |
| Python-bridge complexity (venv discovery, version skew) | Sidecar protocol versioned; bridge package published to PyPI; graceful degradation with actionable errors |
| Upstream moves (Sphinx 10, needs 9) | Track in the harness against pinned + latest; parity target updated per minor |
| Theme asset drift (wheels update) | Vendored packs pinned + hash-locked; CI job diffs against newest wheel to flag drift |
| Scope weight vs. maintainer bandwidth | Milestones are strictly ordered; each is shippable alone; matrices define "done" so partial credit is visible; CONTRIBUTING points newcomers at S-sized matrix rows |

## 12. How this roadmap is maintained

- This file is the single source of truth for scope and sequencing. PRs that change
  feature status must update §2 (and IMPLEMENTATION_STATUS) in the same change.
- Statuses use: **done / in progress / planned-M*n* / post-1.0**. Nothing is ever
  marked "excluded".
- The milestone acceptance criteria are the release gates; version numbers may shift,
  criteria may not weaken without a documented decision here.
