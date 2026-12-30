# Implementation Status

**Audit-verified status as of 2026-10-27** (v0.6.0: M2 waves 1–4.5, plus the Sphinx-format `searchindex.js` / `objects.inv` / `.buildinfo` writers and the HTML differential oracle that 0.6.0 added — PRs #61, #62, #63, #68, #69). Re-audited for 0.6.0 by tracing the binary's call graph and running it against the fixture projects.
**Updated 2026-11-24 for M2 wave 5a-1** (PR #83, read-side parity): docutils' and Sphinx's read transforms, the reporter channel with Sphinx's warning-record grammar, the citation and math domains, `only` evaluation and body toctree resolution in the resolve pass. The rows and the divergence list below say what changed; [the wave 5a-1 divergence list](#known-divergences-from-sphinx-910-m2-wave-5a-1) records that wave's state.
**Updated 2026-12-15 for M2 wave 5a-2** (PR #89, real-project reads): smart quotes, Sphinx's roles and custom roles, `rst_prolog`/`rst_epilog`, `source_suffix` discovery with Sphinx's exclusions and root check, Python's formatting of the numbering and man-page formats, the structure directives and their transforms, Sphinx's extra directives, and every input that crashes Sphinx 9.1.0 failing the build with exit 2. [The wave 5a-2 divergence list](#known-divergences-from-sphinx-910-m2-wave-5a-2) collects what is still open, by owner.
**Updated 2026-12-22 for M2 wave 5b-1** (PR #92, templates and static files): the M1 HTML stack is deleted; every build writes Sphinx's `_static/` tree for the `alabaster` and `basic` themes and copies the project's static and extra files; the template engine renders Sphinx's own templates, with no page using it yet; the HTML configuration follows Sphinx's defaults, checks and errors; the HTML oracle was regenerated and every output file is held to it by a strict gate. Document pages were still the placeholder at that point. [The wave 5b section](#known-divergences-from-sphinx-910-m2-wave-5b) covers all three parts of the wave.
**Updated 2026-12-24 for M2 wave 5b-2** (document pages): every build writes Sphinx's pages, `genindex.html`, `search.html`, the domain index pages, `_sources/`, `_images/` and `_downloads/` for the `alabaster` and `basic` themes, rendered from the resolved doctree; 1,595 of the 1,688 runnable core oracle cases are equal to Sphinx in every output file and in the warning stream. What still differed at that point was highlighted code (89 pages) and five warning streams. `build --clean` can no longer delete a project's sources.
**Updated 2026-12-24 for the read-side change after M2 wave 5b-2**: five faults of the read that the wave's probes found are closed (a toctree entry with two `<`, labelled equations, the toctree option `:class:`, docutils' `Mismatch` warning, a directive's line in a table cell); `DOCTREE_FORMAT_VERSION` went to 6, `ENV_VERSION` stayed 7.
**Updated 2026-12-30 for M2 wave 5b-3** (highlighted code): a port of Pygments 2.21.0 highlights Python, Python console sessions and tracebacks, C and plain text as Sphinx does, with line numbers, emphasized lines, `highlight_options` and Sphinx's two warnings about lexers; code in another language is plain text, with a notice. 1,684 of the 1,688 runnable core oracle cases are equal to Sphinx in every output file and in the warning stream; the other four are one Ruby block and three warnings of the C and C++ domains. `DOCTREE_FORMAT_VERSION` is 7 and `ENV_VERSION` 8. [The wave 5b section](#known-divergences-from-sphinx-910-m2-wave-5b) says what a user notices and what is open.
Method: every status below was established by tracing call graphs from the binary's
entry point (`src/main.rs` → `SphinxBuilder::build`), running the built binary
against fixture projects, and — for compatibility claims — differential comparison
against real Sphinx 9.1.0. Statuses describe **what `sphinx-ultra build` actually
executes**, not what modules exist.

Note on the word "wave": rows dated 2026-08 and marked "(wave *n*)" without a
milestone refer to **M1** waves; M2 waves are always written out as "M2 wave *n*".

Status legend:

- ✅ **working** — implemented and exercised by the binary's execution path
- 🟡 **partial** — some paths work; documented gaps
- 🧩 **built-not-wired** — real, tested library code with **zero call sites** in the
  build path (runs only from `examples/` or unit tests)
- 🔴 **stub** — placeholder that does nothing useful
- ❌ **broken** — exists but incorrect (verified)
- ⬜ **missing** — not implemented

The plan to move everything to ✅ is [ROADMAP.md](ROADMAP.md).

## Core build pipeline

| Feature | Status | Evidence / gaps |
|---|---|---|
| File discovery w/ include/exclude patterns | ✅ (differentially verified) | `src/builder.rs` `discover_source_files`, `src/matching.rs`. `**` now translates to `.*` exactly like Sphinx 9.1 (wave 4); character-class emission is byte-identical to `sphinx.util.matching._translate_pattern` (incl. backslash doubling, `[]a]`/`[!]a]` edge cases). Verified by a committed 881-case differential fixture generated against sphinx 9.1.0 (`tools/gen_pattern_fixture.py`, `tests/pattern_differential.rs`) — zero divergence. Since M2 wave 5a-2 discovery is Sphinx's `Project.discover`: a document is a file whose name ends with a `source_suffix` (default `.rst`), and the walk excludes exactly what `find_files` excludes — `exclude_patterns`, `templates_path`, for the HTML builder `html_static_path` and `html_extra_path`, and `**/_sources`, `.#*`, `**/.#*`, `*.lproj/**` — so sphinx-build mode no longer skips `_build/`, hidden or VCS directories (the native subcommand keeps its own built-in exclusions on top). One exception since M2 wave 5b-2: a link to a directory the walk is inside is not followed, with a notice. An empty include list matches nothing; character classes read as Python's `re` reads them, toctree `:glob:` included; docnames and pattern matching use the NFC form of a file name; an unreadable document or directory is skipped with Sphinx's `Ignored unreadable document` warning. Earlier 2026-08 fixes: `[!…]` → `[^/…]`, literal leading `^`, directory pruning. |
| Parallel orchestration | ✅ | rayon pool sized by `-j`/config. Per-file failures become `BuildErrorReport`s and the build continues (2026-08). |
| Incremental cache | ✅ | Fixed 2026-08: warm-cache rebuilds no longer deadlock (DashMap guard held across `alter` — found by the new E2E suite); hits write the rendered page; `--clean --incremental` produces a full tree (clean clears the cache); `max_cache_size_mb`/`cache_expiration_hours` plumbed; config changes invalidate via blake3 fingerprint; eviction honestly named least-accessed (LFU-style). M2 wave 4: staleness is now Sphinx's env-level computation, not mtime alone (below). **M2 wave 5a-1** bumped both persisted formats (`DOCTREE_FORMAT_VERSION` 2→5, `ENV_VERSION` 3→6) and the document-cache entry shape, so the first build after upgrading is a cold one. **M2 wave 5a-2** bumped `ENV_VERSION` to 7 (`env.dlfiles`) and adds thirteen keys to the configuration fingerprint, so its first build is cold too ([persisted formats](#persisted-formats)). M2 wave 5b-2 changed neither version; a cache entry no longer holds a rendered page, and every page is written on every build. The read-side change after it brought `DOCTREE_FORMAT_VERSION` 6, and **M2 wave 5b-3** brought 7 and `ENV_VERSION` 8 (nodes and saved warnings carry the locations docutils gives them), so the first build with each is cold. A configuration change or `-E` empties the cache only once the set-up succeeded, only of the entries the cache wrote, and never the intersphinx inventory cache; a failed build removes `env.bin`. A document that is not re-read re-emits none of its read-phase records; one that is re-read emits all of them, in the cold build's order. Consistency and resolve-pass records are recomputed for every document on every build, and some warm builds re-read documents Sphinx keeps (decision 6, see the [divergence list](#known-divergences-from-sphinx-910-m2-wave-5a-1)). |
| Dependency graph / outdated computation | ✅ (M2 wave 4) | `build_dependency_graph`'s empty-vec TODO is gone. `BuildEnvironment::get_outdated_files` (`src/env/mod.rs`) is a port of Sphinx's: added ∪ changed ∪ removed documents, where "changed" consults `env.dependencies[docname]` — a dependency that is missing or newer than the document's read time makes the document outdated. `src/env/dependencies.rs` ports `note_dependency` and `relfn2path`. **M2 wave 4.5 ended the images-only limitation**: `include` and `literalinclude` call `note_dependency` on every member file they read, and `env.included` records the inclusion graph, so touching an included fragment re-reads the documents that include it. `docutils.conf` and gettext catalogs are still unmodelled. One deliberate non-dependency: a docutils **standard include** (`.. include:: <isonum.txt>`) records nothing, because sphinx's `Include.run` bypasses the path rewrite entirely for `<…>` targets (`other.py:410-412`) — the files are vendored, so there is nothing on disk to watch. That is unit-tested; the env oracle cannot reach it. Fixture `tests/fixtures/deps_image/` + `tests/e2e_cli.rs` cover the touch-an-image-and-rebuild path. Config-class (`rebuild='env'`) narrowing is deliberately not done: the whole-config `.config-fingerprint` wipes the cache on *any* config change, a strict superset that cannot under-rebuild. |
| RST parsing | ✅ (docutils-fidelity, wired) | **M2 wave 3 (2026-08-13): the binary runs the new parser** — `Parser::parse` → `src/rst/parse_rst_full` (sphinx mode); the M1 line-scanner is deleted. `src/doctree/` generic-node IR with byte-parity `pformat`; `src/rst/` block + inline grammar (waves 1–2) plus docutils-exact directive machinery (typed option converters with docutils-verbatim error texts, options-before-arguments evaluation order, rawsource literals, as-written names), the docutils built-in directive set (admonitions/topic/sidebar/rubric/quote-family/compound/container/parsed-literal/image/figure/code/math/raw/line-block/class/table/csv-table/list-table) and substitution definitions (replace/unicode/date, embedded directives, duplicate dupname semantics). Zero divergence on a committed 830-case fixture vs docutils 0.22.4 parse layer (`tests/doctree_differential.rs`). Sphinx-mode set (toctree, versionmodified family, seealso, code-block/sourcecode + highlight state, only, rst-class, math + equation targets, index, hlist, glossary, xref pending_xref anatomy, pep/rfc/cve/cwe) verified against a real sphinx-build 9.1.0 read-phase oracle (`tests/sphinx_doctree_differential.rs`). Document now derives title/toc (docutils `make_id` anchors)/labels/toctree entries/directive+role records from the doctree; the three builder raw-source re-scanners are gone. **M2 wave 4** added generic object-description anatomy (`desc`/`desc_signature`/`desc_name`/`desc_addname`/`desc_annotation`/`desc_content`, the `:no-index:`/`:no-index-entry:`/`:no-contents-entry:`/`:no-typesetting:` family, the `PropagateDescDomain` transform) and the std-domain directives on top of it — `program`, `option` (incl. `[=value]` and comma-separated multi-name forms), `envvar`, `confval` with `:type:`/`:default:`, `describe`/`object`, `default-domain`; plus glossary terms taking their ids from Sphinx's `make_id` (not docutils') and index entries following `process_index_entry` onto a list-valued attribute. **M2 wave 4.5** added the py domain's fourteen directives on that anatomy, the `include`/`literalinclude` family (see their own rows below), and a faithful port of `Glossary.run`'s line state machine — which fixed the entry split (terms separated by a blank line share one `definition_list_item`; a `.. ` comment does not split a multi-term entry) and made its three misformat diagnostics appear in the doctree (printed since M2 wave 5a-1). **M2 wave 5a-1** routed the bare object-description spellings through `primary_domain` (`.. function::` is `py:function`, `.. class::` the py domain's class), parses `only`, object-description and `py:module` content with titles allowed (`nested_parse_to_nodes(..., allow_section_headings=True)`), and makes the parse export its document state — ids, names, docutils' node registries, pending transforms and the reporter log with each message's creation-time text — for the read transforms (next row). **M2 wave 5a-2** added Sphinx's role functions, `.. role::`/`.. default-role::`/`default_role`, `rst_prolog`/`rst_epilog`, nested-parsed version-change content, the structure directives (`contents`, `sectnum`, `target-notes`, `header`, `footer`, `meta`, `title`, and docutils' `restructuredtext-test-directive`) and Sphinx's extra directives (`cssclass`, the `version-*` spellings, the author directives, `tabularcolumns`, `centered`, `acks`, `productionlist`). The sphinx oracle now stands at **791 cases, zero divergence**, compared on the post-read doctree; nothing of the read phase is deferred to a later wave. |
| Read transforms | ✅ (M2 wave 5a-1) | `src/transforms/` applies docutils' and Sphinx's read transforms in Sphinx's `(priority, serial)` order over an arena of the doctree (`TxTree`): the document-local ones in the parallel read (stage R: `PropagateTargets`, the anonymous, indirect, external and internal target transforms, substitutions, footnotes and citations, `AutoNumbering`, `ClassAttribute`, `DocInfo`, transitions, `DoctestTransform`, `GlossarySorter`, the dangling-reference check, …) and the environment-touching ones sequentially in sorted docname order (stage M: the domains, the collectors including images, `FilterSystemMessages` with `keep_warnings`). The persisted doctree is Sphinx's post-read tree. Since M2 wave 5a-2 they include docutils' `SmartQuotes` (Sphinx's subclass, on by default), `SectNum`, `Contents` and `TargetNotes`. Evidence: the 791-case Sphinx read oracle and the 114-case smart-quotes variant of it; the 829 docutils snippets of the HTML oracle read under its own `conf.py`, post-read and dummy-resolved (`tests/sphinx_doctree_differential.rs`, both zero divergence, `KNOWN_POST_READ_GAPS` and `KNOWN_RESOLVED_STANDALONE_GAPS` empty); and a 100-case read-state oracle (`tests/read_state_differential.rs`, `tools/gen_read_state_fixture.py`) that pins every id `set_id` hands out with the transform that asked for it, the node registries after the parse, the final state-machine position and the warning stream — `KNOWN_READ_STATE_GAPS` is empty since M2 wave 5a-2. The resolve pass adds `OnlyNodeTransform` (tags: `-t`, the builder's `html`/`format_html`/`builder_html`), `HighlightLanguageTransform`, `TrimDoctestFlags` and body toctree resolution (the `html` builder's real URIs since M2 wave 5b-1). `RefOnlyBulletListTransform` runs when `html_compact_lists` is false (M2 wave 5b-1). |
| Python domain (directives, registration, resolution) | ✅ (M2 wave 4.5) | All fourteen `py:*` directives (`module`, `currentmodule`, `function`, `class`, `exception`, `method`, `classmethod`, `staticmethod`, `attribute`, `property`, `data`, `decorator`, `decoratormethod`, `type`) on wave 4's object-description anatomy, with a real signature grammar: `src/py/expr.rs` is a Python expression parser plus an `ast.unparse` port (CPython 3.12 `_Unparser`'s precedence table and paren placement) for annotations (parameter defaults go through a port of `sphinx.pycode.ast.unparse` instead, which keeps a literal's source text — `0x10` stays `0x10` — a split `src/py/arglist.rs`'s header calls a trap), `src/py/arglist.rs` ports `_parse_arglist` / `_parse_type_list` / `pseudo_parse_arglist` (PEP 695 type-parameter lists included), and `src/py/annotations.rs` ports `_parse_annotation` / `type_to_xref` / `parse_reftarget`. Registration into `domaindata['py']` (`src/env/py_domain.rs`): insertion-ordered objects and modules, aliased entries, `duplicate object description of %s, other instance in %s, use :no-index: for one of them`, `more than one target found for cross-reference %r: %s`, and the `any`-role variant. Resolution (`src/env/resolve.rs`) covers `:py:func:`/`:py:class:`/`:py:meth:`/`:py:mod:`/`:py:attr:`/`:py:data:`/`:py:exc:`/`:py:obj:`/`:py:const:`/`:py:deco:` with sphinx's `refspecific` search order, the `builtin_resolver` fallback at priority 900, and `:any:` as the domainless role it actually is. Evidence: the sphinx doctree oracle's `py`/`pysig`/`pyconf` families (125 cases) and the env oracle's py projects, both zero divergence. The bare `.. function::`/`.. class::`/… spellings that Sphinx's default `primary_domain = 'py'` accepts reach the domain since M2 wave 5a-1 (`primary_domain` is a real key). |
| Object-signature config family | ✅ (M2 wave 4.5) | Nine keys, plumbed from `conf.py`/YAML/`-D` into the parser as `PySigConfig` (`src/py/mod.rs`): `maximum_signature_line_length`, `python_maximum_signature_line_length`, `python_trailing_comma_in_multi_line_signatures`, `python_display_short_literal_types`, `python_use_unqualified_type_names`, `toc_object_entries`, `toc_object_entries_show_parents`, `add_function_parentheses`, `add_module_names` (plus `strip_signature_backslash`). Pinned by 33 `pyconf` oracle cases carrying per-case `confoverrides`, and by `toc_object_entries_match_the_probe_for_all_five_config_variants` in the env suite. One deliberate divergence: an out-of-enum `toc_object_entries_show_parents` is accepted with a warning whose candidate list is in registration order, because sphinx's own list comes out of a hash-ordered set and is therefore not byte-reproducible. Panel fix round B added the `check_confval_types` check for the two `int \| None` keys (`maximum_signature_line_length`, `python_maximum_signature_line_length`): a `-D …=20` — a *string* under Sphinx, because `convert_overrides` never coerces a `None`-default key — or a mistyped `conf.py` literal warns ``The config value `…' has type `str'; expected `NoneType' or `int'.`` byte-exactly, in Sphinx's registration order, and leaves the key unset; Sphinx warns identically and then crashes on the first signature. |
| `include` / `literalinclude` | ✅ (M2 wave 4.5) | Built on a new per-line provenance layer (`SourceTable` + `SpliceRequest`, `src/rst/block.rs` + `src/rst/lines.rs`): every line carries the source it came from, so a warning inside an included file points into that file. `include` covers the whole docutils option set (`:literal:`, `:code:`, `:number-lines:`, `:encoding:`, `:tab-width:`, `:start-line:`/`:end-line:`/`:start-after:`/`:end-before:`, `:class:`/`:name:`), the sphinx path rewrite (a leading `/` is srcdir-relative), circular-inclusion detection with sphinx's multi-line chain message, and the 35 vendored docutils standard include files (byte-identical to the pinned wheel). `literalinclude` ports sphinx's reader filter chain in order — `:lines:`, `:start-after:`/`:end-before:`/`:start-at:`/`:end-at:`, `:pyobject:`, `:prepend:`/`:append:`, `:dedent:`, `:diff:` (a difflib port), `:emphasize-lines:`, `:lineno-match:`/`:linenos:`/`:lineno-start:`, `:tab-width:`, `:encoding:`, `:caption:`/`:name:`/`:class:`/`:language:`/`:force:` — with every reader error funnelled into the single reporter warning sphinx emits. `:pyobject:` is a port of `sphinx.pycode`'s `DefinitionFinder` tokenizer, checked differentially against the real one over 1200 real modules (24,903 tags, 0 mismatches). `source_encoding` (default `utf-8-sig`) is a real key and the default `:encoding:` of both directives (panel fix round B) — and only that: this crate's own `.rst` sources are still decoded as UTF-8, where Sphinx passes the key to docutils as `settings.input_encoding` for the document read too. The diagnostics both directives raise — a missing or unreadable file, the refused `:parser:`, a circular inclusion — are docutils reporter messages, and since M2 wave 5a-1 they are printed on stderr and in the `-w` file like every other reporter record (a SEVERE prints as `CRITICAL`), so `-W` fails on a broken include path as `sphinx-build -W` does. `csv-table` and `raw` `:file:` arguments are recorded as dependencies too. |
| Markdown parsing | ❌ | Since M2 wave 5a-2 a `.md` file is a document only when `source_suffix` names `.md`, and then, mapped to `markdown`, the build stops with a configuration error naming the first such document (exit 2; 1 in the native subcommand) before any document is read. The pulldown-cmark path behind it keeps only `Event::Text`. MyST's core is M2 wave 6. |
| HTML rendering | ✅ for the two built-in themes (M2 waves 5b-2, 5b-3) | Pages come from the resolved doctree. `src/html/translator/` is a port of docutils' `html5_polyglot` writer and Sphinx's `HTML5Translator`: one row per node kind, a visitor for each kind a read can produce. `src/html/page.rs` and `src/html/context.rs` build Sphinx's page context (relations, sidebar toctree, local toc, source link) and render it through the theme's templates on a thread with a 16 MiB stack; `src/html/indices.rs` writes the index pages. Code blocks, doctest blocks, `literalinclude` and the `code` role go through `src/highlight/` (next row). Pages are written one after another, all of them on every build. Evidence: the HTML differential oracle (`tests/html_differential.rs`, 1,691 core + 142 sphinx-needs reference builds by real Sphinx 9.1.0). Two strict gates run on every test run on Linux and macOS: `html_oracle_page_gate` compares every output file with `tests/html_page_gaps.tsv` (1 row, a page with a Ruby block), and `html_oracle_aux_gate` compares the warning stream, the exit status, `objects.inv` and `searchindex.js` with `KNOWN_AUX_GAPS` (3 rows, warnings of the C and C++ domains). The exhaustive run, `#[ignore]`d, reports 1,684 of the 1,688 runnable core cases as equal in everything. |
| Code highlighting | 🟡 (M2 wave 5b-3; five lexers) | `src/highlight/` is a port of Pygments 2.21.0 and of Sphinx's `PygmentsBridge`: the lexers for Python, Python console sessions, Python tracebacks, C and plain text, the HTML formatter with line numbers and emphasized lines, `highlight_options`, and Sphinx's two warnings (an unknown lexer name, code its lexer finds an error in). The rules are tables generated from Pygments (`tools/gen_pygments_lexers.py`) and run by an engine on the `regex` crate. Any other language, `guess` included, is plain text in Sphinx's wrapper, with one notice per language. Evidence: 977 cases against Pygments and Sphinx (`tests/fixtures/pygments_differential.json`), the token streams of 1,019 source files of the locked environment (an ignored test), and every code block of the HTML oracle but one in Ruby. Further lexers have no wave yet. |
| Templates and themes | 🟡 (M2 waves 5b-1, 5b-2) | `src/html/`: Sphinx 9.1.0's `basic` and alabaster 1.0.0 are vendored verbatim under `vendor/` (hash-checked, embedded) and rendered by minijinja through a compatibility layer (`src/html/jinja/`: blocks hoisted out of macros, the `{% trans %}` rewrite, markupsafe escaping, Sphinx's filters and globals, its template search order). Evidence: 487 small templates against Jinja2 3.1.6, and the pages and static files of 17 captured Sphinx builds rendered byte for byte from the contexts Sphinx passed; since M2 wave 5b-2 every page of a build goes through it, a project's own `templates_path` included. A template with a construct the engine lacks ends the build with an error that names it. `alabaster` and `basic` are the only themes: another `html_theme` is built with alabaster, with a notice. |
| HTML configuration | ✅ (M2 wave 5b-1) | `HtmlConfig` (`src/html/config.rs`) holds Sphinx's default for each value the project does not set, pinned against Sphinx; Sphinx's `config-inited` rewrites, records and errors for the HTML keys run in its order; one NOTICE outside the warning stream for each value that is unsupported or cannot be evaluated. Since M2 wave 5b-2 `src/confval_registry.rs` (generated) holds the 237 values Sphinx registers and those of the `sphinx.ext` modules; `-D` converts by it and Sphinx's type check runs over all of them, for the values `conf.py` binds by a top-level literal. |
| BuildEnvironment (read → merge → resolve → write) | ✅ (M2 wave 4) | `src/env/` replaces the never-constructed `src/environment.rs`. The build is now four phases over a real environment: a parallel read producing per-document doctrees (persisted as bincode under the `-d` dir, behind a `SUDT`+version header so an older format is an honest miss, `src/builder.rs`), a merge into a serialized `BuildEnvironment` (bincode, `ENV_VERSION`-stamped, `env.save`/`load`), a resolve pass per document over a *copy* of its doctree in docname order (mirroring Sphinx's `get_and_resolve_doctree` and therefore its warning order), and the write phase. Modules: `toctree.rs` (graph, `tocs`, `toctree_includes`, `files_to_rebuild`, relations, consistency warnings), `numbers.rs` (`toc_secnumbers`/`toc_fignumbers`), `std_domain.rs`, `genindex.rs`, `metadata.rs`, `dependencies.rs`, `resolve.rs`. |
| Environment differential oracle | ✅ (M2 wave 4; byte-exact since M2 wave 5a-1) | **Since M2 wave 5a-1 every exemption table is empty**: all 50 projects' warning streams and all 139 documents' resolved doctrees match byte-for-byte (31 and 89 at the end of wave 5a-1) (`DOCUMENTED_*` in `tests/env_differential.rs`; `KNOWN_HIGHLIGHT_STAMP_GAPS` was deleted with the transform it waited for). The history below describes the wave-4.5 state. `tools/gen_env_fixture.py` builds 29 projects (84 documents; 31 and 89 since wave 5a-1) with a real `SphinxTestApp` + `app.build()` on sphinx 9.1.0 and records the post-build environment; `tests/env_differential.rs` (63 tests since M2 wave 5a-2) replays each project through this crate and compares every key: `tocs`, `toc_num_entries`, `toctree_includes`, `files_to_rebuild`, `relations`, `toc_secnumbers`, `toc_fignumbers`, the std registries, index entries, genindex, the full warning stream, and each document's resolved-doctree pseudo-XML — **zero divergence**. Each corpus project is built exactly **once, cold** (`build_project` makes a fresh tempdir, never calls `enable_incremental`, and every corpus-wide assertion reads that single build); warm-equals-cold is a separate claim, asserted by hand-written tests in the same file over their own two- and three-document projects. Wave 4.5 added five compare keys (the py registries, `py_modindex`, `included`, and the file dependencies) and the py-domain and file-inclusion projects. Strict, self-cleaning exemption tables (`KNOWN_WARNING_GAPS`, `KNOWN_RESOLVED_GAPS`, `KNOWN_HIGHLIGHT_STAMP_GAPS`, `KNOWN_INERT_CONF`; `KNOWN_TOC_GAPS` and `KNOWN_STD_GAPS` are empty) name what is not yet compared and why: 24/29 projects' warning streams match byte-for-byte (3 differ only by `image file not readable`, 1 by the write-phase circular-toctree warning, 1 — `inc_basic` — because its whole oracle warning set is docutils *reporter* output that this crate keeps in-tree rather than streaming to stderr), and 35/84 resolved doctrees match byte-for-byte: 43 are skipped wholesale by `KNOWN_RESOLVED_GAPS` (an unresolved `toctree` node — wave 5's `_resolve_toctree` — an image without `candidates`, an unapplied `PropagateTargets`, or the `orphan` docinfo field list Sphinx removes) and 6 are compared in full except for the highlight stamp. Those figures are computed from the tables and the fixture by `exemption_arithmetic_matches_the_documented_numbers`, which first proves each table names a fixture document exactly once and the two document tables disjoint, so this sentence can no longer drift from the code (panel fix round B — the previous hand count was wrong in both directions). `KNOWN_HIGHLIGHT_STAMP_GAPS` is narrower than the others by construction: it still compares the entire tree and forgives nothing but the *presence* of a `HighlightLanguageTransform` attribute (`language`/`force`/`linenos` on a `literal_block`) that we do not emit at all — and never a `linenos="1"`, which in this corpus is directive-set by construction (the transform only ever stamps `"0"`; `inc_basic/b`'s `:lineno-match:` carries one). The `inc_highlight` project, in neither table, compares `language`/`force`/`linenos` set by `:language:`/`:linenos:`/`:lineno-start:`/`:force:` at full strength. Listing a project that has *stopped* diverging fails the test, so exemptions cannot outlive their cause; wave 4.5 also added the one-directional soundness rule that an exempted project's warnings must stay a SUBSET of the oracle's, so an exemption for a MISSING warning can never quietly cover an INVENTED one. |
| Toctree graph, relations, consistency warnings | ✅ (M2 wave 4) | Sphinx docname resolution (document-relative, `/`-absolute, `.`/`..`), `Title <doc>`, captions, URLs, `self`, `:glob:` with the dead-pattern warning, `:numbered:`/`:maxdepth:`/`:titlesonly:`/`:hidden:`/`:includehidden:`/`:reversed:`. The graph feeds `relations` (parents/prev/next, incl. Sphinx's quirk that a first child's `prev` is its parent) and the consistency warnings: nonexisting vs excluded entries, self-reference, circular toctrees, multiple parents (an *information* notice, not a warning), and `document isn't included in any toctree`. **Behavior change vs M1:** a toctree warning is now located at the `.. toctree::` directive line, as Sphinx locates it, not at the offending entry's line, and carries Sphinx's category suffix (`[toc.not_readable]`). Both changes are pinned by the env oracle and by `tests/e2e_cli.rs`. **M2 wave 5a-1** ported Sphinx's `_resolve_toctree`/`_toctree_entry` for body toctrees (`src/env/toctree.rs`): the resolve pass replaces each `toctree` node as Sphinx's dummy builder does, with `circular toctree references detected`, the excluded/nonexisting entry warnings and `only` evaluation inside tocs, which closed the 2026-10-27 gaps (the circular-toctree warning and the self-reference wording) and emptied `KNOWN_WARNING_GAPS`. Real URIs landed with M2 wave 5b-1; the sidebar's global toctree, `collapse` and the relations (previous, next, parents) with M2 wave 5b-2. |
| Directive/role validation in the build | ✅ (native `build` only since M2 wave 5a-1) | **M2 wave 5a-1 turned it off in sphinx-build mode** (`validate_directives` is forced false there), because the reporter channel now prints docutils' and Sphinx's own diagnostics — `Unknown directive type`, `Unknown interpreted text role`, the option errors — and the M1 validators would add warnings `sphinx-build` never prints. The native `build` subcommand keeps them. Wired wave 4: runs on every native build (`validate_directives`, default on; a YAML or JSON file can turn it off. The native subcommand takes no `-D`, and in sphinx-build mode the name is unknown). Findings surface as warnings with file:line through the standard `-W`/`-w` pipeline. In native mode unknown directives/roles stay silent (10+10 validators cover a fraction of Sphinx). False-positive heuristics fixed/demoted: `.. note:: inline` is content not arguments; bare `code-block`, spaces/uppercase in `:ref:` labels, relative `:doc:` paths, kbd/menuselection styles all accepted. **M2 wave 4.5** audited all ten validators against the parser's own probe-verified `option_spec` tables, in both directions, after the env oracle caught one drift in the wild (`Unknown option 'lines'` on a `literalinclude`). Six more were found and fixed. Four invented warnings on markup `sphinx-build` accepts: `code-block`'s `force` and `class`, `figure`'s `figwidth`/`figclass` and `figname` (which warned under the *image* directive's name), and `image`/`figure`'s `loading`. One was latent — `include`'s `parser`/`class`/`name` were missing from a list nothing on the build path reads (`IncludeValidator::validate` checks only that an argument is present and non-empty — the file-extension heuristic beside it was itself a fabricated diagnostic, deleted in panel fix round B; the sole `valid_options()` consumer is the default `get_suggestions`, reached from `examples/` alone) — and one, `figure`'s `figname`, was a hole in the PARSER's own table that the audit compares against, closed in review round 1 (docutils `images.py:125`). Plus `literalinclude`'s `start-line`/`end-line`, which it advertised although sphinx's `LiteralInclude` has neither. Each list is now one shared const, and two mechanical tests keep the lists and the `validate` match in step for every validator. Panel fix round B removed four *fabricated* diagnostics on top of that (`Unusual file extension for include:`, the `… must be a positive integer` arms for `lineno-start`/`tab-width`/`dedent`, `Code-block directive has no content`, and `toctree`'s `maxdepth` range check — `-1` is the documented "unlimited"), widened the drift audit to negative and zero values, and pinned a probe-clean Sphinx project end-to-end to earn no validation warning. |
| std domain + cross-reference resolution | ✅ (M2 wave 4) | `src/env/std_domain.rs` collects labels (explicit targets, section/figure/table/code-block anchors with their titles), glossary terms, `option`s with program scoping and unscoped fallback, `envvar`s, and `confval`s; `src/env/resolve.rs` is a port of `ReferencesResolver` + `StandardDomain.resolve_xref` for `:ref:`, `:numref:`, `:doc:`, `:term:`, `:option:`, `:envvar:`, `:keyword:`, `:token:`. Warnings are Sphinx's own texts and categories — `duplicate label …, other instance in …`, `undefined label:`, `unknown document:`, `term not in glossary:`, `unknown option:`, `numfig is disabled. :numref: is ignored.`, `no number is assigned for …`, `the link has no caption: …`. **Behavior change:** these follow Sphinx's `warn_dangling` flags, which are set on seven std reftypes — `ref`, `numref`, `doc`, `term`, `keyword`, `option`, `confval` (`domains/std/__init__.py:748-766`) — regardless of `-n`, so a broken reference of any of those seven now warns in a default build; `-n`/`nitpicky` widens the warning to the remaining reftypes. `nitpick_ignore`/`nitpick_ignore_regex` are honored. **M2 wave 4.5 re-scoped the "skipping python-domain references" notice**: its python-domain population is gone (py references now resolve and warn), and the notice survives as `N cross-domain reference(s) not validated (domain not implemented until M5)`, printed for `:c:`/`:cpp:`/`:js:`/`:rst:` references, which remain unvalidated until those domains land (see *Diagnostics* under the known divergences). The old wording said "python-domain" but always counted every non-std domain. **M2 wave 5a-1** added the **citation** and **math** domains (`src/env/citation.rs`, `src/env/math.rs`: duplicate citations and equations, `:eq:` resolution, `Citation [X] is not referenced.`) and removed the M1 carve-out that exempted a URL-shaped `:doc:` target from `unknown document:`, which Sphinx does not have. |
| Section & figure numbering (`numfig`) | ✅ (M2 wave 4) | `src/env/numbers.rs`: section numbers from `:numbered:` toctrees respecting `numfig_secnum_depth`, then figure/table/code-block/`displaymath` numbering scoped by them, in Sphinx's order and with its alphabetical-domain `get_figtype` dispatch. `:numref:` renders through `numfig_format` and an explicit title as Python's `str.format`/`%` render them (conversions, specs, `%` flags; since M2 wave 5a-2), and a format Python rejects fails the build with exit 2 where Sphinx crashes; `math_eqref_format` likewise. Pinned by the env oracle's `toc_secnumbers`/`toc_fignumbers` keys and by the corpus's numfig projects. |
| Warning pipeline (`-W`, `-w`) | ✅ | Toctree, directive/role, environment and resolution warnings all flow through it; `-W` exits 1 with sphinx-build 9.1's exact behavior (collect-all; keep-going is the default since Sphinx 8.1). M2 wave 4 added Sphinx's warning **categories**: a warning logged with a `type` renders a ` [type.subtype]` suffix (`show_warning_types`, on by default since Sphinx 8.3); a `subtype`-only warning prints bare, like Sphinx's. **M2 wave 5a-1** made it one diagnostics stream with Sphinx's record grammar (`src/diagnostics.rs`): docutils reporter records print as Sphinx's `WarningStream` logs them (`source:line: LEVEL: text [docutils]`, a SEVERE as `CRITICAL`), with the creation-time text and docutils' own location for the node; each document's records are ordered by `(priority, serial, seq)` and documents in sorted docname order, the same at `-j 1` and `-j N`. In sphinx-build mode stderr carries the bytes of the `-w` file (no log prefix, no progress lines without `-v`), plus notices of this crate's own that are not records — not in `-w`, not counted by `-W`: the `NOTICE:` lines (a construct the `conf.py` reader dropped, a `docutils.conf`, and since M2 wave 5b-1 unsupported or unevaluable HTML values, themes and directories the copy leaves out); `suppress_warnings` drops a record before it is printed or counted, and `show_warning_types` gates the suffix. |
| Error pipeline | ✅ | Per-file failures are collected as `BuildErrorReport`s while the build continues; `-W`+warnings exits 1, usage errors exit 2 via clap (2026-08). Since M2 wave 5a-2 an unreadable document is skipped with Sphinx's `Ignored unreadable document` warning (exit 0, as in Sphinx); an undecodable one (a byte that is not UTF-8) prints `ERROR: stream did not contain valid UTF-8` and exits 1, where Sphinx 9.1.0 crashes (`Encoding error!`, exit 2): a [documented divergence](#known-divergences-from-sphinx-910-m2-wave-5a-2). Every input that crashes Sphinx 9.1.0 exits 2 after the records Sphinx prints first. **Since M2 wave 5a-1 docutils reporter records never change the exit status**, as in Sphinx: an ERROR or CRITICAL record exits 0 without `-W` and 1 with it (it counts as a warning there). |
| Static asset copying | ✅ (M2 wave 5b-1) | `src/html/static_files.rs`: `_static/` holds the theme's files (templated ones rendered, `pygments.css` for the chosen style, the English search language data), then the files of `html_static_path` (with `.jinja`/`_t` templates rendered), `html_logo` and `html_favicon`; `html_extra_path` goes to the output root. Validation, exclusion rules, order and warnings are Sphinx's; a `_static` directory no key names is not copied, `_templates` never. Evidence: the page gate has no row for a static or extra file. Since M2 wave 5b-2 the images a page shows are copied to `_images/`, the targets of the `download` role to `_downloads/`, and the sources to `_sources/`; a name that would lead out of the output directory ends the build, and a named pipe or a device is not copied. Deliberate differences: the four places the copy does not enter ([wave 5b](#known-divergences-from-sphinx-910-m2-wave-5b)). |
| genindex data | ✅ (M2 wave 4) | `src/env/genindex.rs` ports `IndexDomain.process_doc` (5-tuple entries, `split_index_msg` validation with Sphinx's `invalid {type} index entry {value!r}` warning and node removal) and `IndexEntries.create_index` (single/pair/triple/see/seealso, `!main` promotion, Symbols and `_` grouping, insertion-ordered sub-entries, the dropped-entry notice). Compared against the oracle's `genindex` key for every corpus project. M2 wave 4.5 added the **py-modindex** data (`PythonModuleIndex.generate`: first-letter grouping after `modindex_common_prefix` stripping, the collapse flag, and the synopsis/platform/deprecated columns), compared against the oracle's `py_modindex` key. Both have their pages since M2 wave 5b-2. |
| `searchindex.js` | ✅ (0.6.0) | Every build writes a Sphinx 9.1-format `Search.setIndex(...)` payload: `SphinxIndexBuilder` (`src/search.rs`) is a port of `IndexBuilder`, fed from each *resolved* doctree with the toctree expanded as Sphinx expands it (`resolve_toctree` in `src/env/toctree.rs`: maxdepth, titlesonly, tocdepth, hidden, URL/`self` entries), every `title` node, `:nosearch:`, comments and raw blocks, `split_index_msg` index entries, the `get_objects()` rows, and `json.dumps(sort_keys=True, ensure_ascii=True)` byte layout. English terms go through a port of Snowball's English stemmer with Sphinx's stopword and "stemmer must not remove words" rules, pinned by a 25,000-word fixture generated from the locked oracle profile (`tests/fixtures/search_english.tsv`). Since M2 wave 5a-1 it is fed the post-read trees with `only` evaluated, and it matches `sphinx-build` for all 1,688 runnable core HTML-oracle cases (`html_oracle_aux_gate`). `_static/searchtools.js` and `language_data.js` are Sphinx's since M2 wave 5b-1, `search.html` since M2 wave 5b-2, which also names the loaded ones of Sphinx's three extensions with an `env_version` (`intersphinx`, `todo`, `viewcode`) in `envversion`. Still missing: non-English languages. PRs #61, #62, #68 (@johnml1135). |
| `objects.inv` in the output tree | ✅ (0.6.0) | `generate_indices` writes a v2 inventory through `InventoryFile::dump` from the one `get_objects()` port (`src/env/objects.rs`) the search index also reads: every document as `std:doc`, the virtual `genindex`/`modindex`/`py-modindex`/`search` labels, std objects (labels, terms, options, envvars, confvals) and py objects, with Sphinx's `searchprio` table, glossary terms at priority `-1`, and percent-encoded `docname.html#anchor` targets. Records match real `sphinx-build` for every HTML fixture. A project without a name is `Project name not set`, as in Sphinx (M2 wave 5b-1). |
| `.buildinfo` | ✅ (0.6.0) | Sphinx's layout with `config:` and `tags:` hashes from a port of `sphinx.util._serialise.stable_hash` over every html-category key — as the `conf.py` literal (`BuildConfig::conf_values`) or Sphinx's default — and `builder_html`/`format_html`/`html` plus `-t` tags. conf.py numbers enter the hash as Python reads and prints them, and `-A` values that `int()` reads as numbers (M2 wave 5a-2). Byte-identical to `sphinx-build` for every HTML fixture incl. `-t custom`; fifteen single-setting `conf.py` variants pinned by a unit test. Nothing reads it back (Sphinx keeps the old one as `.buildinfo.bak` after a configuration change and warns about a broken one; neither happens here); the incremental decision uses `.config-fingerprint` and `env.bin`. The hash does not cover the `html` values `sphinx.ext.imgmath`, `todo`, `autosummary`, `graphviz` and `inheritance_diagram` register, so it differs for a project that loads one of them. The 87 built sphinx-needs oracle cases still differ on the `config:` line, because the extension's config-time contributions are not modelled. |
| `genindex.html` / `py-modindex.html` / `search.html` | ✅ (M2 wave 5b-2) | `src/html/indices.rs`; `html_use_index` and `html_domain_indices` select them. The page gate has no row for them. Not supported, with a notice: `html_split_index`, `html_use_opensearch`, `html_additional_pages`. |
| Extension loading | 🔴 | Loading any extension fabricates a stub record and logs one line (at debug level since M2 wave 5a-1, so sphinx-build mode's stdout stays Sphinx's). Zero behavioral effect: an extension's directives and roles print docutils' `Unknown directive type`/`Unknown interpreted text role` ERRORs. (The never-used pyo3 dependency was removed 2026-08; Python interop arrives as a sidecar in ROADMAP M5.) |
| Build stats | 🟡 | `files_skipped` hardcoded 0; cache hits only counted under `--incremental` (default-on in sphinx-build mode). |
| `clean` / `stats` commands | ✅ | `stats` cross-ref count is naive substring counting. |

## Built-but-not-wired stack (the "second codebase")

These were real modules with passing tests, exported from `lib.rs`, with **no
call sites in the binary**. M2 wave 4 shrank the list, and M2 wave 5b-1 deleted
its write side, the M1 `HTMLBuilder`, `TemplateEngine`, `templates/` and
`static/` (roadmap decision U4). What is left unwired is the constraint engine
and the M1 directive registry; the other rows record where each module went.

| Module | Status | Notes |
|---|---|---|
| `html_builder.rs` (Sphinx `StandaloneHTMLBuilder` mirror, 800 lines) | ✅ deleted (M2 wave 5b-1) | Never on the CLI path. Replaced by `src/html/`. |
| `template.rs` (minijinja engine + templates/) | ✅ deleted (M2 wave 5b-1) | Replaced by `src/html/jinja/`, which renders Sphinx's own templates (pipeline table). |
| `search.rs` (in-memory index) | ✅ wired | The live path is a port of Sphinx 9.1's `IndexBuilder`, fed from each resolved doctree with the toctree expanded as Sphinx expands it (`maxdepth`, `titlesonly`, `tocdepth`, hidden toctrees, URL/`self`/virtual entries): every title node, `:nosearch:`, comments and raw blocks, the Snowball English stemmer with Sphinx's "stemmer must not remove words" fallback, `split_index_msg` index entries, and `json.dumps(sort_keys=True)` byte layout. The M1 half of the module (`SearchIndex` and its builder) was deleted in M2 wave 5b-1. Still differing from Sphinx: `html_search_language` other than English, and domains outside `std`/`py` (`only` nodes are evaluated since M2 wave 5a-1). |
| `inventory.rs` reader | ✅ wired (M2 wave 4) | Rewritten binary-safe (the old reader lossily UTF-8-converted the zlib payload and then split it on `str::lines`, corrupting real inventories); v1 + v2, `$`/`-` expansion, Sphinx's own `ValueError` texts. Live: intersphinx is the consumer. |
| `inventory.rs` writer (`InventoryFile::dump`) | ✅ wired | Every build writes `objects.inv` through this Sphinx-compatible writer, from the one `get_objects()` port (`env/objects.rs`) the search index also reads. As in Sphinx 9.1, glossary `term` records are written at priority `-1` (unsearchable, still resolvable), aliased Python objects likewise, and docnames are percent-encoded in their URIs; unsupported domains remain out of scope. |
| `environment.rs` (BuildEnvironment) | ✅ deleted (M2 wave 4) | 500 lines that were never constructed in the binary, with a `collect_relations` that returned an empty TODO. Replaced by `src/env/`, which the build actually runs (see the pipeline table). |
| `domains/` (Python + RST domain validation) | ✅ deleted (M2 wave 4) | The M1 heuristic layer: a regex reference scanner, a `DomainRegistry` of hand-registered names, fuzzy suggestions. Its live surface was replaced by the std domain (`src/env/std_domain.rs`) and Sphinx's resolution pass (`src/env/resolve.rs`), both oracle-pinned; the module then had zero call sites and went, along with `docs/DOMAIN_SYSTEM.md`, which documented only it. |
| `directives/validation/` (10+10 validators) | ✅ wired (wave 4) | Runs on every native `build` (see pipeline table); off in sphinx-build mode since M2 wave 5a-1. The `.. note:: inline text` false-positive class is fixed at the parser+validator level. |
| `validation/` (constraint engine) | 🧩 | Deliberately **not** wired in M1: nothing can produce `ContentItem`s until sphinx-needs item extraction exists (M4/M5) — wiring it now would validate an empty set. The always-success placeholder trait impls were deleted (wave 4) so future wiring can't silently no-op through the trait-method collision. Remaining: expression evaluator supports only `==`/`!=`/`in list`/`and`/`or`/`not`; no way to declare constraints in any config file. **Kept deliberately**: unlike `domains/`, nothing has replaced it — it is waiting for a producer, not for a rewrite. |
| `directives.rs` (HTML processor registry) | 🧩 | ~40 processors registered, 28 are stubs emitting HTML comments; `process_directive` has zero call sites (the never-used registry field was removed from `Parser` in wave 4); name-collides with the validation `DirectiveRegistry`. |
| `roles.rs` | ✅ deleted (M1 wave 4) | Was never declared in any module tree — 291 lines the compiler never saw. Role rendering arrives with the real pipeline in M2/M3. |

**Deletion policy**: a module is deleted when something else has taken over its
job and it has zero call sites. `domains/` and `environment.rs` were both
superseded by `src/env/`, `template.rs` and `html_builder.rs` by `src/html/`;
`validation/` has no replacement yet and waits for its producer.

## Configuration

| Feature | Status | Evidence / gaps |
|---|---|---|
| conf.py parsing | ✅ (declarative subset) | Rewritten 2026-08: logical-statement scanner + Python literal parser handles multi-line lists/dicts/tuples, nesting, string concatenation, triple-quoted strings, comments. **Every dropped construct warns** with `conf.py:line` — on stderr, outside the warning stream: not in `-w`, not counted by `-W`. Dynamic values (env vars, calls) still require the M5 sidecar. M2 wave 5a-2: string literals follow CPython 3.12's escapes (bytes and raw prefixes included) and numbers its decimal grammar; annotated assignments and `;`-joined statements are read; a `def` or `class` body binds locally unless it declares the name `global`; a leading byte order mark is skipped; literals nest to 200 levels. `rst_prolog`, `rst_epilog` and `source_suffix` must evaluate: a value the reader cannot evaluate stops the build with a configuration error naming the key, the line and the `-D` rescue (exit 2; 1 in the native subcommand). A file that raises or does not parse builds with what the reader understands, exit 0, where Sphinx exits 2; since M2 wave 5b-2 a notice says so in nine recognized shapes ([what is recognized](configuration.md#confpy-parsed-not-executed)). M2 wave 5b-1: a chained assignment of a literal sets every name, and a value the HTML build follows that cannot be evaluated prints a NOTICE saying what is used instead. Two blind spots a real conf.py meets: assignments in a top-level `if`/`try`/`else` block are read as unconditional (the last wins), and `+=`/`.append()`/`del` on other keys are dropped ([wave 5a-2 divergences](#known-divergences-from-sphinx-910-m2-wave-5a-2)). Keys with no consumer (`latex_*`, `epub_*`, …) are still declared but not populated. |
| YAML/JSON config | ✅ | Serde defaults across all config structs (2026-08): partial configs load; both shipped YAML examples verified by a unit test. Since M2 wave 5b-1 a top-level key with the name of a Sphinx value is read as conf.py's (it configures the HTML build and enters the `.buildinfo` hash); each key of the `output`, `theme` and `optimization` tables prints a NOTICE that it is not read; a repeated key in a YAML file is an error; a dict in a JSON file is read in sorted order. |
| Config auto-detection order | ✅ | conf.py → yaml → yml → json → default. |
| `--config` flag | ✅ | Routes `conf.py`/`.py` to the Python config parser (2026-08); YAML/JSON as before. |
| Config knobs actually consumed | 🟡 | Consumed now: `max_cache_size_mb`, `cache_expiration_hours` (M1 wave 3); `nitpicky`, `validate_directives`, `doctree_dir`, `fail_on_warning`, `include/exclude_patterns`, `parallel_jobs` (M1 wave 4); `root_doc`/`master_doc`, `numfig`, `numfig_format`, `numfig_secnum_depth`, `nitpick_ignore`, `nitpick_ignore_regex`, `intersphinx_mapping`, `intersphinx_disabled_reftypes`, `intersphinx_resolve_self`, `intersphinx_cache_limit`, `intersphinx_timeout`, `tls_verify`, `tls_cacerts`, `user_agent` (M2 wave 4 — each with the same conf.py/YAML/`-D` plumbing and, for the intersphinx ones, Sphinx's own `ConfigError` texts on malformed input); `suppress_warnings`, `show_warning_types`, `keep_warnings`, `primary_domain`, `highlight_language`, `trim_doctest_flags`, `today`, `today_fmt` and `language` (image variants, `\|today\|`) (M2 wave 5a-1); `smartquotes`, `smartquotes_action`, `smartquotes_excludes`, `default_role`, `manpages_url`, `math_number_all`, `math_eqref_format`, `math_numfig`, `math_numsep`, `rst_prolog`, `rst_epilog`, `source_suffix` and `html_extra_path`, and `html_static_path`/`templates_path` as discovery exclusions (M2 wave 5a-2); `html_theme`, `html_theme_options`, `html_static_path`, `html_extra_path`, `html_logo`, `html_favicon`, `pygments_style`, `templates_path` and `html_context` (for static templates) (M2 wave 5b-1); the keys that shape a page, listed in [configuration.md](configuration.md#keys-that-shape-a-page) (M2 wave 5b-2); `highlight_options` and the effect of `html_codeblock_linenos_style` (M2 wave 5b-3). A `docutils.conf` beside `conf.py` is not read; its presence prints one NOTICE line on stderr. Not read at all, with a NOTICE per key: `theme.*`, `output.*`, `optimization.*`. |
| `-D key=value` overrides | ✅ | Wave 4: typed coercion against the field's existing type, unknown keys warn with sphinx-build's message and count toward `-W`/the `-w` file. M2 wave 5a-2 follows Sphinx's `convert_overrides`: a dotted key reaches an item of a dict setting only (`-D html_context.name=value` keeps the text; `-D output.html_theme=furo` is ignored, as in Sphinx), a dict setting given whole warns `cannot override dictionary config setting`, a list value splits on `,` untrimmed, a bool key takes `0`/`1` only, and an `-A` value `int()` reads is a number. `-D rst_prolog=…`, `-D rst_epilog=…` and `-D source_suffix=…` (one suffix) replace a conf.py value the reader cannot evaluate. Since M2 wave 5b-2 every name goes through the registry of Sphinx's values and its conversion: the names of Sphinx's other builders are accepted, and this crate's own (`fail_on_warning`, `tags`, `parallel_jobs`, `doctree_dir`, …) are unknown names, ignored with Sphinx's warning. Remaining differences are in the [wave 5b](#known-divergences-from-sphinx-910-m2-wave-5b) and [wave 5a-2](#known-divergences-from-sphinx-910-m2-wave-5a-2) lists. conf.py *reader* notices bypass the `-W` totals. |

## CLI vs sphinx-build

| Capability | Status |
|---|---|
| `build --source/--output`, `-j`, `--clean`, `--incremental`, `-W`, `-w` | ✅ (relative `--source` crash fixed 2026-08) |
| Positional `SOURCEDIR OUTPUTDIR`, `-b html`, `-M html/clean`, `-D`, `-A`, `-n`, `-q`, `-E`, `-a`, `-c`, `-t`, `-T`, `--keep-going`, `-j auto`, repeatable `-v` | ✅ (wave 4) — sphinx-build compatible argument mode; parity measured against real sphinx-build 9.1.0 (exit codes, `-M` output layout, message shapes). Non-html builders and make-mode targets exit 2 with an honest message. Trailing FILENAMES accepted with a not-supported-yet warning. A source dir literally named `build`/`clean`/`stats` needs `./`-prefixing (documented). |
| Non-zero exit on build errors | ✅ exit 1 on build errors and `-W`+warnings (all warnings collected first, sphinx 9.1 behavior), 2 on usage/config/unsupported-builder errors. Since M2 wave 5a-1 a docutils reporter record — ERROR or CRITICAL included — never changes the exit status, as in Sphinx: 0 without `-W`, 1 with it. Since M2 wave 5a-2 exit 2 also for every input that crashes Sphinx 9.1.0 (in both CLI modes) and for an `rst_prolog`, `rst_epilog` or `source_suffix` the reader cannot evaluate (exit 1 in the native subcommand, which reports configuration errors with 1); an unreadable document is skipped with Sphinx's warning, exit 0. One difference remains: an undecodable source exits 1, where Sphinx crashes with exit 2. Both modes refuse an output directory that equals the source directory (exit 2, as in Sphinx; exit 1 under `-M`, as Sphinx's `-M clean`) or contains it (exit 1; Sphinx builds). sphinx-build mode requires a config (exit 2) and names a missing source directory, like sphinx-build. |
| `clean`, `build --clean` | ✅ since M2 wave 5b-2 they remove only an empty directory or one a build wrote, and refuse one that holds a `.git`, a `conf.py` or a source file ([the rule](getting-started.md#cleaning)). Before, `build --clean` removed whatever `--output` named, the sources included. |
| `RUST_LOG` | ✅ pre-set `RUST_LOG` wins over `-v`/`-q` defaults (wave 4; was clobbered at startup) |
| `serve` | ⬜ does not exist (ROADMAP M3) |

## Infrastructure & release

| Area | Status | Notes |
|---|---|---|
| CI (fmt, clippy -D warnings, tests, audit, coverage, 3-OS) | ✅ | The MSRV and beta legs test what they name since PR #54 (2026-09-01: `RUSTUP_TOOLCHAIN` outranks `rust-toolchain.toml`). 2026-10-27: every third-party action pinned to a commit SHA, `Swatinem/rust-cache`, `cargo deny check` (licenses/bans/sources/advisories, exceptions with reasons in `deny.toml`) beside `cargo audit` in the required `Security Audit` job, a dependency-review gate on pull requests, a weekly scheduled audit (`audit.yml`) and an OpenSSF Scorecard run (`scorecard.yml`). The four required status checks keep their names. M2 wave 5b-2 added the job `Generators and licences`: it runs every check of `tools/generators.list` through `tools/check_generators.py` and hashes the licence texts. |
| E2E tests of the binary | ✅ | `tests/e2e_cli.rs` (2026-08): runs the real binary against fixture projects; asserts exit codes, warning text, output tree, `--config` routing. |
| Cargo.lock | ✅ | Committed (2026-08); CI/release/publish all run `--locked`. |
| Release workflow | ✅ | release-please (`release-please.yml`, manifest mode, `release-type: rust`) maintains the release PR from Conventional Commits, bumps `Cargo.toml`/`Cargo.lock`, writes `CHANGELOG.md` and creates the tag and GitHub release; it then calls `release.yml` (`workflow_call`), which validates tag vs `Cargo.toml` and the lockfile, builds six platform archives with `--locked` (musl via `cross`, aarch64 on `ubuntu-24.04-arm`), attaches SHA-256 checksums and a build-provenance attestation to the release, and publishes the crate. Attaching the archives and publishing the crate wait for approval in the `release` environment; a release made by hand runs `release.yml` through `workflow_dispatch`. `scripts/install.sh` verifies the checksum. Process: `docs/RELEASING.md`. |
| pyo3/pythonize | ✅ removed (2026-08) | Had zero call sites while linking libpython into every build (two RUSTSEC advisories, broken musl target, undocumented Python build dependency). Python interop returns as a venv **sidecar process** in ROADMAP M5 — not as a link-time dependency. |
| Unused dependencies | ✅ pruned (2026-08) | Removed: pyo3, pythonize, syntect, cssparser, minifier, tar, bincode, crossbeam, lru, config, glob, walkdir, indexmap, toml, ini, handlebars. Highlighting does not bring syntect back: M2 wave 5b ports Pygments 2.21.0 instead (roadmap decision U3), because byte parity needs Pygments' own token stream. M2 wave 4 re-added **bincode** (this time with call sites: environment + doctree persistence) and added **ureq** with rustls (intersphinx inventory fetching). `resolver = "3"` is set for that second one: edition 2021's default resolver would happily pick a `ureq` whose own `rust-version` exceeds ours, breaking `cargo install` on the MSRV we advertise — for other people, silently. |
| Repo hygiene | ✅ | Scaffold leftovers deleted; metadata (`rust-version = "1.85"`, keywords, categories, exclude) merged into `Cargo.toml`; CHANGELOG backfilled (0.2.0/0.2.1/0.3.0); SECURITY.md describes the real attack surface, including the outbound HTTPS the intersphinx work added (updated M2 wave 4). |

## Testing status

**2,393 tests, all passing** (M2 wave 5b-3, 2026-12-30; wave 5b-2 had 2,281, wave 5b-1 1,961, wave 5a-2 1,719, wave 5a-1
1,371, v0.6.0 1,125): 1,804 lib + 7 bin + 582 integration across fifteen targets, plus 10 `#[ignore]`d (the exhaustive
HTML oracle run and its diagnostics helper, the censuses of the two HTML gates, the post-read and
resolved censuses, the read-state census, and three of the highlighter: the locked source files, hostile
inputs, and the compile time of its tables); **0 of them are doc-tests**.
Every generator below is pinned to sphinx 9.1.0 / docutils 0.22.4 (the HTML oracle's
`local_needs` profile to docutils 0.21.2 and sphinx-needs 8.5.0) and asserts those
versions at runtime; each reproduces its committed output byte-identically. `PYTHONNOUSERSITE=1` is on every *live* regen command — the
generators, the `tests/*.rs` headers, the rows below and the two
emitted Rust headers — as of panel fix round E; the historical plan documents
under `docs/plans/` still quote the un-flagged forms they were
written with. The two *table* generators that emit Rust source
(`tools/gen_digit_tables.py`, `tools/gen_punctuation_tables.py`, and the
headers they write into `src/rst/digits.rs` and `src/rst/punctuation.rs`) were
the last holdouts; round D's note scoped them out rather than fixing them. Both
also need a `cargo fmt --all` after a regen, which their docstrings now say.

| Suite | Status |
|---|---|
| Unit tests (lib + bin) | ✅ 1,811 passing (1,804 lib + 7 bin) |
| Pattern compatibility tests | ✅ 10 passing — assertions encode Sphinx 9.1 semantics (M1 wave 4) |
| Pattern differential suite | ✅ 881 generated cases vs `sphinx.util.matching` 9.1.0, zero divergence; regenerate with `PYTHONNOUSERSITE=1 uv run --locked --python 3.12 --project tools/oracle_profiles/core python tools/gen_pattern_fixture.py` |
| Doctree differential suite (docutils parse layer) | ✅ 830 generated cases vs docutils 0.22.4, zero divergence; regenerate with `PYTHONNOUSERSITE=1 uv run --locked --python 3.12 --project tools/oracle_profiles/core python tools/gen_doctree_fixture.py` (the generator hides Pygments from docutils, so no `code` case is recorded as Pygments tokens, from the profile's Pygments or a user-site one) |
| Sphinx doctree differential suite (real read phase) | ✅ 791 generated cases vs a `sphinx-build` 9.1.0 read phase, compared on the post-read doctree since M2 wave 5a-1, zero divergence; plus the HTML oracle's 829 docutils snippets read under its own `conf.py`, post-read and dummy-resolved, zero divergence (`KNOWN_POST_READ_GAPS` and `KNOWN_RESOLVED_STANDALONE_GAPS` empty); 8 tests + 2 ignored censuses. Regenerate with `PYTHONNOUSERSITE=1 uv run --locked --python 3.12 --project tools/oracle_profiles/core python tools/gen_sphinx_fixture.py` (`--corpus html-oracle-docutils` for the snippets) |
| Read-state differential suite | ✅ (M2 wave 5a-1) 100 cases: the ids `set_id` hands out with the transform that asked, the node registries after the parse, the final state-machine position, the warning stream and the post-read pseudo-XML; `KNOWN_READ_STATE_GAPS` empty since M2 wave 5a-2. `tools/gen_read_state_fixture.py`, same locked-profile command |
| Smart-quotes differential suites (M2 wave 5a-2) | ✅ `tests/sphinx_smartquotes_differential.rs` (1 test): 114 cases of the Sphinx read oracle re-read with smart quotes on (`tests/fixtures/sphinx_smartquotes_differential.json`), zero divergence; lib tests over `tests/fixtures/smartquotes_units.json` (docutils 0.22.4's `educate_quotes` 1,023 rows, `educate_tokens` 1,066, the quote sets of 115 languages, tag normalization, actions, escapes) and the generated `src/transforms/smartquotes/tables.rs`. `tools/gen_smartquotes_fixture.py --units`, `--tables` (then `cargo fmt --all`) and `--variant`, same locked-profile command; rerun `--variant` after appending Sphinx cases |
| Python formatting units (M2 wave 5a-2) | ✅ lib tests over `tests/fixtures/pyformat_units.json`, generated from CPython 3.12.2 by `tools/gen_pyformat_fixture.py` (same locked-profile command): `str.format` 1,729 rows, `format_map` 183, `%` 686, float `repr` 2,077, `float()` 72, `int()` 61, `chr` 38, and seeded random sweeps; the port is `src/pyformat.rs` |
| HTML layer differentials (M2 waves 5b-1, 5b-2) | ✅ lib tests: 487 templates against Jinja2 3.1.6 (`jinja_compat.json`), the pages and static files of 17 captured Sphinx builds (`html_context_capture.json`), Sphinx's defaults, config-time rewrites and asset tags (`html_config_units.json`), Python's text functions and `json.dumps` (`pytext_units.json`, 238 rows), Sphinx's type check and `-D` conversion over its registry (`confval_units.json`, 3,575 and 1,422 rows), the toctree calls of a page (`toctree_adapters.json`), imagesize's readers and docutils' size arithmetic (`imagesize_units.json`, `image_attrs.json`), page fragments of the HTML oracle rendered by the translator, and the hashes of the 57 files `vendor/PROVENANCE.json` lists. Generators and their `--check` modes: `docs/testing.md` |
| Pygments differential (M2 wave 5b-3) | ✅ 977 cases against Pygments 2.21.0 and Sphinx 9.1.0 (`tests/fixtures/pygments_differential.json`), zero divergence: 464 token streams, which reach every rule of the four lexer tables, 142 formatter calls and 371 calls of Sphinx's `PygmentsBridge` with their warnings and exceptions (38 of them in languages without a lexer here, where the fixture holds the plain HTML that is expected instead). An `#[ignore]`d test lexes the 1,019 source files of the locked environment (14.4 MB) and compares each token stream with Pygments' digest (`tests/fixtures/pygments_corpus_digests.tsv`). `tools/gen_pygments_fixture.py`, `tools/gen_pygments_lexers.py` and `tools/gen_pygments_corpus_digests.py`, same locked-profile command |
| Environment differential suite | ✅ 64 tests over 50 projects / 139 documents vs a real `SphinxTestApp` build, zero divergence on every compared key, every exemption table empty since M2 wave 5a-1: 139/139 resolved doctrees and 50/50 warning streams byte-for-byte. The corpus comparison is over one **cold** build per project; warm-equals-cold is asserted by hand-written tests over their own two- and three-document projects. Regenerate with `PYTHONNOUSERSITE=1 uv run --locked --python 3.12 --project tools/oracle_profiles/core python tools/gen_env_fixture.py` |
| Inventory round-trip suite | ✅ 5 tests (3 `#[test]` + 2 `#[tokio::test]`, so a bare `#[test]` grep undercounts it) over 12 committed `.inv` files (4 sphinx-written, 3 handcrafted-valid, 5 handcrafted-malformed), expectations taken from Sphinx's own `InventoryFile.loads`; same locked-profile command with `tools/gen_inventory_fixture.py` |
| English search-term oracle | ✅ 3 lib tests over `tests/fixtures/search_english.tsv` (25,000 words: Snowball stem + the term Sphinx finally indexes, or `-` if dropped), generated from the locked `tools/oracle_profiles/core` profile (sphinx 9.1.0, snowballstemmer 3.1.1) by `tools/gen_search_english_fixture.py`; `rust-stemmers` was rejected because it disagrees with snowballstemmer on 39 of 123,962 words |
| HTML differential oracle (`tests/html_differential.rs` + `tests/support/html_oracle.rs`) | ✅ 108 passing + 4 ignored. Each test run on Linux and macOS runs every runnable core case through the binary once and holds it to two strict gates: `html_oracle_aux_gate` (warning stream, exit status, `objects.inv`, `searchindex.js`; `KNOWN_AUX_GAPS`, 3 rows of the c/cpp domains, M5) and `html_oracle_page_gate` (every other output file; `tests/html_page_gaps.tsv`, 1 row, which waits for a Ruby lexer). The row excuses only the token spans inside code of a language without a lexer: the text of that code and the rest of the page are compared too. Each gate has an ignored census that prints the current set. The other non-ignored tests validate both committed ledgers (`tests/fixtures/html_oracle/{core,local_needs}/index.json`: schema, hashes, pins, discovery, an Ultra-to-Ultra smoke run) and the comparators; `html_oracle_exhaustive` (`#[ignore]`) runs every runnable case through the real binary and writes `target/html-oracle/report.{md,json}`. Over the core profile it passes: 1,684 of 1,688 cases are equal and the other 4 are the rows of the two tables. The sphinx-needs profile fails until that extension is supported. Corpus, regenerated in M2 wave 5b-1: 1,691 core cases (830 docutils + 791 sphinx snippets as one-document projects, 50 env projects, 16 HTML projects, 4 inventory projects; 1,687 built, 3 reference crashes, 1 build error) and 142 sphinx-needs `doc_test` projects (87 built, 49 excluded for PlantUML, 3 for network, 2 build errors, 1 reference crash), generated on Linux by the manual `html-oracle.yml` workflow. See `docs/testing.md` |
| Doctree serde / interner-cap suites | ✅ 4 passing — bincode round-trips of both doctree fixtures and (M2 wave 5a-1) of the node side-car, which keeps `rawsource` and `pending` and drops the read-stage `uid` and an escaped Text's `raw` data; and the interner's bound |
| Property tests (`tests/rst_proptest.rs`) | ✅ 17 passing (M2 wave 5a-2 added the conf.py reader, the smart-quotes read and the Python-formatting sweeps) — the parser never panics on arbitrary, multiline, multibyte or deeply nested input, and (wave 4.5) on arbitrary py and std object signatures, arbitrary annotations through `parse_annotation`, and arbitrary `include`/`literalinclude` option blocks and file arguments against a real scratch srcdir (the file-argument sweep draws control characters, newlines, absolute and `..` paths since panel fix round B, and pins totality only — sphinx reads whatever path `relfn2path` yields, so "never reads outside the project" is not a property either side has). Round 1 widened the std sweep's body generator, whose fixed ASCII lines at three fixed indents could not reach the `glossary` dedent branch that broke totality: it now draws an arbitrary indent over text carrying 2-, 3- and 4-byte characters. Green at `PROPTEST_CASES=2048` in wave 4.5 (14/14, 15.9s) |
| `tests/e2e_cli.rs` | ✅ 362 passing — the real binary against fixture projects: exit codes, warning text, output trees, `--config` routing, sphinx-build mode, incremental/dependency rebuilds, and (0.6.0) the `searchindex.js`/`objects.inv`/`.buildinfo` artifacts incl. `-D`/`-t` effects on the hashes; (M2 wave 5a-1) stderr equal to `-w`, record order at `-j 1` and `-j 4`, `-W` counting reporter and transform records, `suppress_warnings`, a touched document re-emitting its read records, CRLF sources; (M2 wave 5a-2) every input that crashes Sphinx 9.1.0 in both CLI modes, the conf.py reader, `-D`/`-A`, `source_suffix` discovery, the root check and the `contents` fallback, `rst_prolog`/`rst_epilog`, the cache's configuration commit; (M2 wave 5b-1) the theme's and the project's static files, the HTML configuration's records, errors and notices; (M2 wave 5b-2) pages, index pages, images and downloads, the crashes of the page writer, a second build into one directory, what `clean` removes and refuses; (M2 wave 5b-3) highlighted pages, the lexer warnings and their locations in cold and warm builds, `highlight_options`, `language = ''` |
| Benchmarks | ❌ `benches/builder_benchmark.rs` panics at line 69 (`No such file or directory`) — it hands the parser a `test.rst` path that does not exist, so `cargo test --all-targets` and `cargo bench` fail. Pre-existing and outside plain `cargo test`, which is why no wave caught it. The rest were written for the M1 pipeline, and the cache benchmark is `black_box(42)`. The rewrite, with regression gates, is M2 wave 5c's (roadmap decision U7). |

## Known divergences from Sphinx 9.1.0 (M2 wave 5b)

Wave 5b is the HTML writer. It came in three pull requests: 5b-1 (PR #92) the
template engine, the vendored themes, the HTML configuration and the static
files; 5b-2 (PR #94) the pages; 5b-3 highlighted code. This section describes
the state after all three. It says what a user of the CLI notices, what changed
in the library, what differs from Sphinx on purpose, and what is still open.
Each difference was found by building the same input with Sphinx 9.1.0 from the
locked oracle profile. Those a small project can show were built again at the end
of the wave. The wave 5a and wave 4.5 sections below stay valid where they do not
say otherwise.

### What a user notices

**Highlighted code** (new in 5b-3):

- **Code in Python, Python console sessions, Python tracebacks, C and plain
  text is highlighted as Sphinx highlights it**, in code blocks, doctest blocks,
  `literalinclude` and the `code` role. `:linenos:`, `:lineno-start:`,
  `:emphasize-lines:` and `.. highlight::` with `:linenothreshold:` work, in
  every language.
- **Code in any other language is plain text** inside Sphinx's wrapper, so the
  page keeps its layout but loses the colours. A `NOTICE:` line names each such
  language once per build. `guess` counts as such a language: sphinx-ultra does
  not guess. The names are listed in
  [configuration.md](configuration.md#highlighted-languages).
- **Two warnings of Sphinx's are new**: `Pygments lexer name '...' is not known`
  and `Lexing literal_block '...' as "..." resulted in an error at token: '...'`.
  They count for `-W`, so **a `-W` build that passed before can now fail**, as it
  does with Sphinx. Correct the language name or the code, or set
  `suppress_warnings = ['misc.highlighting_failure']`. A section title that holds
  a `code` role prints its warning once more for each page that shows the title.
- **`highlight_options` is read**, with Sphinx's effect. A value Pygments refuses
  ends the build (exit 2), as in Sphinx.
- **`language = ''` ends the build** (exit 2, `ValueError: Empty module name`)
  before any document is read, as in Sphinx.
- **Two warnings point at another line**: one about a node in a cell of a
  `csv-table`, and one about the first paragraph of a `versionadded` or a similar
  directive, now name the line Sphinx names.
- **The first build after the upgrade reads every document again**, because the
  format of the saved doctrees and of the environment changed (doctree format 7,
  environment version 8). Nothing has to be deleted by hand.

**Pages and output files:**

- **Pages are Sphinx's.** Each document has its page, rendered from the
  resolved doctree through the templates of `alabaster` or `basic` and the
  project's `templates_path`, with the sidebar's toctree, the local table of
  contents and the links to the next, previous and parent documents.
  `genindex.html`, `search.html` and `py-modindex.html` are written.
  `_sources/` holds the sources, `_images/` the images the pages show,
  `_downloads/` the targets of the `download` role.
- **`_static/` holds Sphinx's files**: the theme's style sheets and scripts,
  `pygments.css`, `documentation_options.js`, `language_data.js`,
  `searchtools.js`. `jquery.js` and `theme.css` of 0.8.0 and older are no longer
  written, and an old copy stays in an output directory that is not cleaned.
- **A project's own files are copied as Sphinx copies them**:
  `html_static_path` (its `.jinja` and `_t` files rendered), `html_extra_path`,
  `html_logo` and `html_favicon`. A `_static` directory is copied only when
  `html_static_path` names it, also in a project with a YAML file or no
  configuration, and `_templates` is not copied. A missing entry warns, so a
  `-W` build exits 1.
- **Every page is written on every build.** Sphinx writes only the pages that
  changed.
- **A theme other than `alabaster` or `basic` is replaced by alabaster** with
  its default options, be it a theme from a package or from the project
  (`furo`, `sphinx_rtd_theme`), one of the twelve others Sphinx ships
  (`classic`, `sphinxdoc`, …) or a name no theme has, for which Sphinx ends
  the build with a `Theme error!`. A notice says so. `html_theme_options` is
  ignored, without a warning for an option alabaster does not have.
  `.buildinfo` hashes the configured theme and options, as Sphinx does. An empty
  name ends the build, with Sphinx's `Theme error!`. A sidebar only the other
  theme has is left out with a notice, and a project template that extends or
  includes a template of it ends the build.
- **Templates that cannot be rendered end the build** (exit 2; exit 1 in the
  native subcommand) with an error that names the template, the line and the
  construct ([page templates](configuration.md#page-templates)).
- **No output name leads outside the output directory** (a link that already
  exists inside it is written through, as in Sphinx), and a named pipe or a
  device given as an image, a download or a static file is not copied
  ([SECURITY.md](SECURITY.md#file-system)).
- **A UTF-8 byte order mark** at the start of a document is dropped, as in
  Sphinx. It used to hide a label or a field list on the first line.
- **Labels inside content a directive drops** (a rejected `acks` or `hlist`)
  are in `objects.inv` and resolve, as in Sphinx.
- **A project without a name is `Project name not set`**, as in Sphinx, in
  `objects.inv` and `.buildinfo`. Both files change once for such a project;
  `.buildinfo` also changes where its hash moved to Sphinx's (a `copyright`
  with `%Y`, a YAML or JSON file with HTML keys).
- **Five faults of the read are closed** (doctree format 6): a toctree entry
  whose title holds `<` (`My <b> <a>`) names its document, where it was split at
  the first `<` and dropped with two false warnings; a label or an `.. index::`
  directly before a labelled equation keeps its anchor and `:ref:` resolves,
  and a labelled equation in a version change, a `py` field or a substitution
  definition has no id of its own, as in Sphinx; the toctree option `:class:`
  is on the wrapper; a role with a trailing `_` (``:emphasis:`x`_``) is
  docutils' `Mismatch` warning and is not run; and a directive's message in a
  grid- or simple-table cell names the line Sphinx names, one below the
  directive.

**Warnings, notices and exit codes:**

- **New warnings, all Sphinx's**: `a suitable image for html builder not
  found`, `Could not obtain image size. :scale: option is ignored.`, `Cannot
  scale image!`, `Cannot embed image`, `cannot copy image file`, `cannot copy
  downloadable file`, `numfig_format is not defined for <type>`, a page
  that cannot be written, two patterns of `html_sidebars` that match one page,
  `language = None`, an entry of `html_css_files` or `html_js_files` of the
  wrong shape, a `.buildinfo` that cannot be written.
  A toctree warning that depends on the resolved tree prints once more for
  every page whose sidebar shows the entry. With `keep_warnings`, docutils'
  messages stand in the page.
- **Type warnings for every setting Sphinx registers** (`html_title = 5`), so
  a `-W` build with a wrongly typed value fails, as in Sphinx. The check sees
  the values `conf.py` binds by a top-level literal. A value that was set
  before a statement that uses `exec`, `eval`, `compile`, `__import__`,
  `globals` or the like as code (`re.compile(...)` counts) is not checked.
- **Builds that now end with exit 2, as Sphinx's do.** *Settings:* a `project`,
  `version` or `release` that is a number or bytes; a `copyright` that is a number;
  an `author` that is no string; a `language` that is a true value and no string;
  `html_static_path` or `html_extra_path` as `None`, an int or bytes; a string in
  `html_sidebars`; `html4_writer = True`; an unknown `html_math_renderer` or
  `pygments_style`; an `html_last_updated_fmt` with `%U` or `%W`, or one used with
  a `SOURCE_DATE_EPOCH` outside the years 1 to 9999; `-A` over an `html_context`
  that is no dict; an empty `mathjax_path`; `mathjax_inline` or `mathjax_display`
  with fewer than two items; a `mathjax_options` value that is no string; an empty
  name in `html_css_files`. *Documents:* a toctree cycle the root document reaches
  (`Recursion error!`); a `download` role in a section title; an
  `html_secnumber_suffix` with a `%` conversion under `:numbered:`; a
  `numfig_format` entry `%` cannot apply to a caption's number; a table column of
  width zero whose width is written; a size option of an image Python cannot
  compute with; a link inside `:type:` or `:default:` of `confval`; under
  `html_compact_lists = False`, a list of references with an item that opens with
  a target, an index entry or an empty comment. The pages before the failing one
  stay on disk.
- **`NOTICE:` lines**, on stderr only, never in the `-w` file and never counted: a
  language without a lexer and a lexer option that is not applied; a setting that
  is not supported and ignored; a value `conf.py` computes, with what is used
  instead; a statement of `conf.py` that was dropped, and a `conf.py` Sphinx cannot
  load; `language` other than `en`; a Pygments style, a math renderer or a theme
  that is not built in; `html_theme_path`; an `html_output_encoding` other than
  UTF-8; a `-D` of a name an extension may register; the keys of the `output`,
  `theme` and `optimization` tables of a YAML or JSON file; a scaled image in a
  format whose size is not read; a directory the discovery or the copy leaves out.

**Command line:**

- **`build --clean` and `clean` no longer delete what a build did not write.**
  Every release up to 0.8.0 removed the directory `--output` named, whatever
  it held: `build --clean` with an output directory equal to the source
  directory, or above it, deleted the sources. Now only an empty directory or
  one with the marks of a build is removed, and never one that holds a `.git`,
  a `conf.py` or a source file
  ([the rule](getting-started.md#cleaning)).
- **`-D` follows Sphinx's registry for every name.** The names of other
  builders (`epub_*`, `latex_*`, `man_*`) are accepted. A yes/no setting takes
  `0` or `1` only: `-D numfig=true` is an error (exit 2).
  **sphinx-ultra's own names (`fail_on_warning`, `tags`, `parallel_jobs`,
  `doctree_dir`, `validate_directives`, …) used to work under `-D`; they are
  now ignored with Sphinx's `unknown config value` warning**: use `-W`, `-t`,
  `-j` and `-d`.
- sphinx-build mode refuses `-j 0` (the native `build` takes it) and names a
  missing source directory as Sphinx does. An I/O error on `searchindex.js` or
  `objects.inv` names the file, after the build's warnings.

**Package:** the published crate and the release archives carry
`THIRD_PARTY_NOTICES.md` and the licence texts; the licence expression names the
licences of the embedded parts. The constraint error templates of the library list
the fields of an item in sorted order; the order changed from run to run before.

### Library API

**5b-3.** Added: `doctree::Stamped`, the field `doctree::NodeExt::stamped`, and
`Node::stamped` and `Node::set_stamped`. They keep the location docutils gives a
node when it differs from the node's own line. The new field breaks a struct
literal of `NodeExt` that names every field: add `stamped: None`, or end the
literal with `..Default::default()`. `env::ENV_VERSION` is 8.

**5b-2.** Removed: `Document::html` and `Document::set_html` (a page is rendered
when it is written and is no longer part of a read);
`BuildConfig::confval_type_mismatches`,
`BuildConfig::note_confval_type_mismatch` and
`ConfPyConfig::confval_type_mismatches`, replaced by `BuildConfig::conf_types`
and `BuildConfig::check_confval_types`, which returns a `config::ConfvalCheck`.

Added: those three; the fields `BuildConfig::override_notices`,
`BuildConfig::extensions_uncertain` and `ConfPyConfig::raw_types` (the last two
hidden from the docs); `SphinxBuilder::refuse_to_remove`, `refuse_to_clean` and
`clean_before_build`. The new fields break a struct literal that names every
field of `BuildConfig` or `ConfPyConfig`.

Changed: `SphinxBuilder::clean` refuses as the command line does.
`BuildConfig::from_conf_py`, and `from_file` and `auto_detect` for a
`conf.py`, print the reader's dropped lines as `NOTICE:` lines on stderr and
no longer through `log`. `PythonConfigParser::parse_conf_py` followed by
`to_build_config` leaves `unevaluated_html_keys`, `epub_copyright_set` and
`epub_css_files_setting` at their defaults: use `from_conf_py`.
`rst::SphinxCrash::category` can hold `Recursion error`.
`matching::get_matching_files` does not follow a link to a directory it is
inside. `utils::calculate_directory_size` follows no link and never fails.
`BuilderKind::Dummy` writes no page.

**5b-1.** Removed: the modules `html_builder` and `template` with everything in
them (`HTMLBuilder`, `TemplateEngine`, …) and their re-exports;
`search::{SearchIndex, DocumentMatch, ObjectReference, SearchResult,
SearchIndexBuilder}`; `utils::{format_date, ensure_dir, relative_uri,
copy_dir_all, copy_dir_recursive}`.

Added, for the binary: `SphinxBuilder::set_confdir`; on `BuildConfig` the
methods `html_notices`, `html_config_inited`, `correct_copyright_year`,
`define_html_context`, `language_none_record`, `language_crash`,
`project_type_crash` and `release_or_version_type_crash`, and the fields
`conf_literals` (hidden from the docs), `native_table_keys`,
`unevaluated_html_keys`, `epub_copyright_set` and `epub_css_files_setting`;
`config::ConfigInited` and `config::Setting`;
`transforms::sphinx::RefOnlyBulletListTransform`.

Changed: new fields on public structs break a struct literal that names every
field: those above on `BuildConfig`, `ConfPyConfig::raw_literals` (hidden),
`ReadSettings::html_compact_lists`,
`env::std_domain::DocumentSource::dropped` and `ConfigWarning::key`;
`ConfigWarning` is now `#[non_exhaustive]`. The build reads the HTML and path
settings (`project`, `version`, `release`, `copyright`, `templates_path`,
`html_static_path`, `html_extra_path`, …) from `conf_values`: a library
caller sets them with `apply_override`, not through the typed fields.

### Deliberate differences

- **A traceback on which Pygments never ends** hangs Sphinx's build: a `File` line
  with other text after the line number, indented deeper than another line of the
  block, and no later line with a colon. An example is a `pytb` block of the three
  lines `Traceback (most recent call last):`, `  File "a", line 1?` and
  `KeyboardInterrupt`. sphinx-ultra goes on and gives the `File` line without
  styling; for the example it prints the warning about an error in the code.
- **Of the hostile texts measured, one is slower to highlight here than with
  Pygments**: `{a[` repeated thousands of times in a Python string, up to 1.9 times.
  A few other shapes take time with the square of their length in both tools: many
  lines that hold only a space, `/*` or `/* x */` again and again on one line of a C
  macro, `\N{` again and again in a Python string, long traceback text without a
  colon.
- **Tabs are expanded to at most 2^28 spaces in one block**; beyond that the build
  ends with a `MemoryError`. Python stops only when its memory is used up.
- **`clean` and `build --clean` refuse** a directory that does not look like a
  build's output, or that holds a repository or sources. Sphinx's `-M clean`
  refuses only the source directory and a directory around it, and so does
  sphinx-ultra's.
- **An output directory that contains the source directory** is refused (exit 1);
  Sphinx builds. So are `-M html SRC SRC` and `-M html . .`, where Sphinx writes
  into `SRC/html`. Name a directory below the sources, such as `SRC/_build`, or
  beside them. `sphinx-ultra SRC SRC` ends both.
- **An output name with `..`, a root or a drive** (`html_sourcelink_suffix =
  '/../x.txt'`) ends the build, also when it would stay inside the output
  directory; Sphinx writes there. So does a name that ends with `/`
  (`html_sourcelink_suffix = '.txt/'`).
- **A link in the source tree to a directory around it** is not followed.
  Sphinx follows it until the path is too long, or without end for two such
  links, so its document set is larger.
- **The copy of static and extra files never enters** a file-system root, the
  output directory, a directory it is already inside (a link cycle), or a
  place it writes to; Sphinx follows all four and can fill a disk. Each
  prints a notice naming the entry:
  - `... entry '/' is a file-system root and is not copied`
  - `... '<path>' is a link to a file-system root and is not copied`
  - `... '<path>' is the output directory and is not copied`
  - `... '<path>' is a link to a directory that is being copied and is not
    followed`
  - `... '<path>' is where its files are copied to and is not copied`

  A project that links from its output directory back into its sources can
  so miss a file Sphinx copies. An entry with `..` that holds a link to a
  directory is copied under the link's name inside the output, where Sphinx
  leaves it empty (`latest -> v1`) or writes outside the output
  (`link -> ../../other`). The rule is kept per setting: links that cross
  between `html_static_path` and `html_extra_path` still grow the output with
  every build, as in Sphinx.
- **A `conf.py` Sphinx cannot load** builds with a notice; Sphinx exits 2.
- **Template failures** are reported as a `Configuration error!` in this
  crate's words, where Sphinx prints `Theme error!` with Jinja2's.
- **`:loading: embed`** never embeds an image; the page links it, with
  docutils' ERROR.
- **The alt text of a video or a Flash image** is encoded inside the `<video>`
  or `<object>` element, as docutils does since 0.23.1
  ([GHSA-v94f-35v7-v735](https://github.com/advisories/GHSA-v94f-35v7-v735)).
  docutils 0.22.4, the pinned reference, writes it as it stands, so markup in
  an `:alt:` runs in the reader's browser. The URI of the link inside `<video>`
  is encoded too, which docutils 0.23.1 does not do.
- **Math** is written for MathJax, with a notice, when the project uses another
  renderer of Sphinx's own (`imgmath`). For a renderer of an extension from outside
  Sphinx, see the first entry of "Configuration" below.
- **Themes, template bridges, other Pygments styles, math renderers other
  than MathJax, languages other than English, and the settings that print a
  notice** (above) are not supported. A dotted `pygments_style`
  (`pygments.styles.monokai.MonokaiStyle`) is not imported: the theme's style is
  used, with a notice. When its module does not exist, Sphinx ends the build.
- **`html_context['css_files']` and `['script_files']`** are ignored with a
  notice; in Sphinx they replace the style sheets and scripts of a page.
- **The warning stream is the same for every `-j`.** Sphinx's order depends on
  its processes when it writes in parallel.

### Open divergences, by owner

Each entry names its owner at the end or, for a whole group, at the start:

- **post-5b (lexers)**: more of Pygments' lexers, after the HTML writer.
- **M4**: the milestone that brings Sphinx's extensions.
- **M5 (c/cpp domains)**: the milestone that brings the C and C++ domains.
- **5c**: the last part of wave 5, with Sphinx's rule for which pages a build
  writes.
- **read-side follow-up**: a later correction of how `conf.py` or a document is
  read.
- **by design**: no change is planned. Most of these inputs stop Sphinx, or no
  real project was seen with them.

#### Configuration

Owner: by design, where an entry does not name another.

- **Inputs that stop a project Sphinx builds.** Each of these ends the build here
  with exit 2:
  - `source_suffix`, `rst_prolog` or `rst_epilog` bound together with another name:
    `source_suffix = s = '.rst'`, `rst_epilog = version = ''`. Write one statement
    for each name, or set the value with `-D`. Other settings may be chained.
  - An entry of the wrong type that a later statement takes out again:
    `html_static_path = p = [5]`, then `p.clear()`. sphinx-ultra does not run the
    second statement and reports the first value.
  - `release = None`, bound again under a name that `conf.py` computes
    (`sys._getframe().f_globals[k] = '1'`, or `app.config._raw_config[k] = '1'` in
    `setup()`). Set `-D release=1`.
  - `html_math_renderer` that names a renderer of an extension from outside Sphinx:
    the error is `Unknown math_renderer '...' is given.`, because sphinx-ultra loads
    no extension. Without the setting, Sphinx uses such a renderer when it is the
    only one, and ends the build when two are registered; sphinx-ultra writes math
    for MathJax and prints nothing.
  - An integer of 2^128 (39 digits) or more, or below -2^127, in `html_context` with
    which a template computes: `n + 1`, `n - 1`, `n / 2`, `n // 2`, `n % 2`, `n ** 2`,
    `-n`, `n|abs`, `n|round`, `[n, 1]|sum`. Two forms give a wrong number instead,
    without a message: `n * 2` repeats the digits, and `n|int` gives 2^127 - 1, or
    -2^127 for a negative number. Printing the number and comparing it work. From
    2^127 - 1 on, and from -2^127 + 1 down, some of these forms fail too.
- **A wrongly typed value.** Sphinx prints its type warning, if it has one, and then
  ends with exit 2. sphinx-ultra prints a warning or a notice, and goes on: it uses
  the default or leaves the entry out. Such values are:
  - `highlight_options = 5`, `html_last_updated_fmt = 5`,
    `html_domain_indices = 1.5`, `html_additional_pages = None`,
    `html_sidebars = []`, `html_context = b'x'`, `smartquotes_action = 5`,
    `numfig_format = 5`, `locale_dirs = 5`, `html_css_files = None`,
    `copyright = {'a': 1}`, `epub_copyright = 5` or `None`, and
    `html_title = str(5)` with `-D html_title.x=1`;
  - a value the project uses: `highlight_language = 5` with a code block,
    `html_secnumber_suffix = None` with a section number,
    `math_numsep = 5` with a numbered equation, `mathjax_display = 5` with a formula,
    `suppress_warnings = 5` or `None` with any later warning;
  - `html_static_path` or `html_extra_path` as `{1: 2}` or as an integer outside 64
    bits, or with an entry that holds a NUL character or is a link to itself.
- **Values without any message**: `html_sidebars = {'**': 5}`, `{'**': None}` and
  `{'**': ['localtoc.html', 5]}`, `templates_path = [5]` and `[('a',)]`,
  `exclude_patterns = [5]`, `html_domain_indices = 1` and `[[1]]`,
  `html_style = ['a.css', 5]`. Sphinx ends with exit 2; sphinx-ultra builds and says
  nothing. (read-side follow-up)
- **`highlight_language = None`**: Sphinx writes the class `highlight-None` and
  warns `Pygments lexer name None is not known`. sphinx-ultra uses `default` and
  does not warn.
- **`html_codeblock_linenos_style = None` or `['table']`**: Sphinx writes the line
  numbers in a table column, sphinx-ultra before each line. (read-side follow-up)
- **`mathjax_inline = 'ab'`** (a string for a list): Sphinx takes its first two
  characters; sphinx-ultra uses the default. `mathjax_display` is the same.
- **`numfig = 1` or `'yes'`**: Sphinx numbers figures. sphinx-ultra reads it as
  off and prints `numfig is disabled` for each `:numref:`. `math_numfig = 0` or
  `None` numbers an equation `(1)` in Sphinx and `(1.1)` here. A negative
  `numfig_secnum_depth` numbers at every depth in Sphinx and is 0 here. (read-side
  follow-up)
- **The type check sees less than Sphinx's.** A value bound in a block
  (`if True: html_title = 5`), by `+=`, before a statement that could change it, or
  before a statement that only names it gets no type warning here, though Sphinx
  warns. A value that code changes through another name of `getattr` can get a
  warning Sphinx does not print. (read-side follow-up)
- **`bytes`** are read as text.
  - `html_title = b'x'` is `b'x'` on Sphinx's pages and `x` here, and so is a value
    in `html_context`. `.buildinfo` has another hash.
  - These end Sphinx's build and are used as text here: `logo_url`, `html_baseurl`,
    `html_last_updated_fmt`, an entry of `html_static_path`, `templates_path` or
    `exclude_patterns`, and, where a page needs them, a `numfig_format` entry,
    `html_secnumber_suffix`, `mathjax_path`, `mathjax_inline` and a value in
    `mathjax3_config` or `mathjax_options`.
  - `copyright` and `project_copyright` as `b'x'`, or as a list that holds bytes, end
    Sphinx's build and are used here. `copyright = b''` gives Sphinx's page `b''` and
    a type warning; here the page has an empty copyright and no warning is printed.
  - `html_css_files = [b'a.css']` is dropped with a warning in Sphinx and linked here.
- **`numfig_format` as a list of pairs** is a dict for Sphinx and is not read here.
  (read-side follow-up)
- **`needs_sphinx`, `needs_extensions` and an extension that cannot be imported**:
  Sphinx ends with exit 2. sphinx-ultra loads no extension and checks none of them.
- **`.buildinfo` has another hash** with `imgmath`, `todo`, `autosummary`,
  `graphviz` or `inheritance_diagram` loaded, because the HTML settings of these
  extensions are not in it; with the last two, `_static/graphviz.css` and its link
  are missing too. The hash and the `envversion` of `searchindex.js` also differ
  for an extension that `setup()` loads or that is not part of Sphinx.
- **`autosectionlabel`, `githubpages` and `duration`** have no effect here: their
  labels, `.nojekyll` and `sphinx-reading-durations.json` are missing. (M4)
- **MathJax settings.** `mathjax3_config` with a key that is no string, or with
  `2**70`, `1e999` or a set, is not evaluated and gives a notice; a set ends Sphinx's
  build on a page with a formula. `mathjax_config` and `mathjax2_config` that are not
  empty are ignored with a notice. On a page with a formula Sphinx writes them into
  the page (`MathJax.Hub.Config(...)`) and loads MathJax with `async` in place of
  `defer`; with MathJax 4 it also warns that they do nothing. `mathjax_config_path`
  is ignored with a notice; Sphinx writes the text of that file into such a page.
- **`language`**: `'_'` and `'-x'` (`ValueError`) and `'.x'` (`TypeError`) end
  Sphinx's build and build here with a notice. With a language Babel does not know
  and a `html_last_updated_fmt`, Sphinx also warns `Invalid Babel locale`.
- **`language = ''` beside a second fault** ends the build in both tools, but the
  message can be the other fault's: with `release = 5` or `version = 5` Sphinx
  names the language and sphinx-ultra the number; with `html_theme = 'nosuch'` or a
  first document that is not UTF-8 it is the reverse. A document of a type other
  than reStructuredText is reported first here. Sphinx's warning about
  `default_role = 'nosuch'` is missing.
- **`release = 5` or `version = 5`** ends the build before the documents are read,
  where Sphinx prints their warnings first, and for `version` also writes pages.
  Beside `root_doc = 'nope'`, `source_suffix = [5]` or `rst_epilog = 5` Sphinx
  reports that key and sphinx-ultra `release`.
- **Entries of `html_css_files` and `html_js_files`.**
  - These end Sphinx's build and are written or dropped here: a `media` that is a
    number, `{'async': True}`, an attribute named `filename` or `self`, an attribute
    whose key is no string, a `priority` that is a string, a script body that is a
    list or a dict, a name that is a number or bytes (`(5, {})`), and in
    `html_css_files` also `(None, {})`.
  - A priority of `1e400` or NaN drops the whole list, with a notice.
  - `-A css_files=x` links a sheet per character in Sphinx, and `-A css_files=7` ends
    it; both are ignored here. `-A script_files` is the same.
  - `epub_css_files = html_css_files` prints a warning less.
  - A template that prints `{{ css_files }}` as a whole shows memory addresses in
    Sphinx and the names here.
- **How `conf.py` is read.** (M5 replaces the reader with a Python bridge; until then
  by design)
  - `sys.exit()`, a `raise`, a syntax error and an import that fails end Sphinx's
    build and not this one. A file that is not UTF-8 ends both, with other words. A
    coding line that names another encoding is ignored here.
  - `ctx['a'] = 2` after `html_context = ctx = {...}`, or a list changed through its
    other name, keeps the first value.
  - `version = 1.0` ends both, but sphinx-ultra builds when `version += 1`,
    `print(version)` or a block such as `if True: version = 1.0` follows, and for
    `version = '1.0',`. After `version = str(version)` the version is empty here.
  - An integer outside 128 bits is text for a template (see the first entry).
    `10**60` in `html_context` makes the whole setting unreadable, with a notice.
  - Nothing `setup()` does takes effect, and a notice names each statement:
    `app.add_css_file()`, `app.add_directive()`,
    `app.set_html_assets_policy('always')`, which loads MathJax on every page in
    Sphinx.
- **`-D`.**
  - `-D name` and `-D =x` are usage errors here (exit 2) and a warning in Sphinx.
  - `-D extensions=` ends Sphinx's build and not this one.
  - `-D nitpick_ignore_regex=a,b` ends Sphinx's build when the build is nitpicky and
    a reference does not resolve; here the reference is reported.
  - `-D maximum_signature_line_length=5` ends Sphinx's build when a document
    describes a function or another object with a signature; here it has no effect.
  - `-D intersphinx_timeout=5` stops Sphinx from fetching an inventory over HTTP: it
    warns `failed to reach any of the inventories`, and the references into that
    project stay unlinked. sphinx-ultra fetches the inventory and links them. Set the
    number in `conf.py` for both.
  - `-D latex_elements.x=1` lacks Sphinx's warning.
  - An unknown name gives a notice instead of a warning when an extension could
    define it.
  - `-D language.a=b` over `language = None` ends both, with another type in the
    message. `-D copyright.a=b` ends Sphinx's build when no `copyright` is set; here
    it gives a type warning.
- **`exclude_patterns`** such as `_build` do not match below an entry of
  `html_extra_path` or `html_static_path`, as in Sphinx; `**/_build` does. Without
  it, two output directories in one source tree copy each other.
- **`%Z`** in `html_last_updated_fmt`, without `SOURCE_DATE_EPOCH`: a zone with
  offset zero is always `UTC` here, where Sphinx prints `GMT` (London) or `+0000`
  (Lisbon). A zone abbreviated `EST`, `MST` or `HST` (New York, Denver, Honolulu)
  prints its offset, such as `-0500`, where Sphinx prints the abbreviation.
- **Other words for the same end.** In both tools these end the build with exit 2,
  with another message: a tuple as `language` or in `html_static_path`
  (sphinx-ultra calls it a `list`), `language = 5` beside `locale_dirs = 5` or beside
  a `SOURCE_DATE_EPOCH` that is no number, `html_sidebars = {'**': b'x.html'}`,
  `pygments_style = '__init__'`, `-D copyright.a=b` over `copyright = b'x'` or, when
  `project_copyright` is set too, over a tuple, and `-D html4_writer=x` beside a second
  refused yes/no value of the core or of HTML, such as `-D numfig=y`, of which each
  tool names another.
- **Warnings about settings, in another order.** Sphinx lists the choices of
  `html_codeblock_linenos_style` in an order that changes from run to run; here it is
  fixed. The type warnings of two loaded extensions can change places. Sphinx prints
  its warnings about `source_encoding` and `html_css_files` before it refuses a `-D`
  value; here they are missing. `applehelp_codesign_identity = 5` gets no warning
  here when the variable `CODE_SIGN_IDENTITY` is set.
- **A `null` in a YAML or JSON file** is an unset value for some keys
  (`html_title`, `html_theme`, `release`) and an error for others
  (`html_static_path`, `html_css_files`, `html_context`, `exclude_patterns`,
  `templates_path`, `extensions`, `numfig`): leave such a key out.

#### Read side

Owner: read-side follow-up, where an entry does not name another.

- **An overlined title with lines of fewer than four characters** (`===`, `FAQ`,
  `===`), when the title is no longer than its lines, is a section in Sphinx and a
  paragraph here. Write the title with an underline only, or make its lines four
  characters long.
- **An enumerated list in which a blank line stands before an empty item** (`1. a`,
  blank, `2.`, blank, `3. b`, or the same without the second blank line) is one list in
  Sphinx and starts a new list at the empty item here.
- **An enumerated list that starts with a number above 9223372036854775807 or counts
  up to one, and such a `:widths:` value**: Sphinx takes them. Here the list, or the
  rest of it, becomes a paragraph, and the table an ERROR.
- **Locations of warnings.** Sphinx names another line, or none, in the shapes
  below; the text of the warning is the same.

  | Where the fault is | Sphinx | sphinx-ultra |
  |---|---|---|
  | an unknown target (`bad_`) in the text of a `:param a:`, `:returns:`, `:rtype:`, `:var x:` or `:raises E:` field of a Python description | the field's own line, or no line when more content follows the fields | the description's first line |
  | an error in highlighted text in the first paragraph of a `versionadded`, `versionchanged`, `versionremoved` or `deprecated` whose content also holds an `include` | a line further down, counted with the included lines, or `internal padding after <file>` when the `include` ends the document | the directive's line, or no line when a paragraph follows the `include` inside the directive |
  | an error in highlighted text, or an unknown target, in a `:param a:` field of a Python description that also holds an `include` | a line further down, counted with the included lines, or `internal padding after <file>` when the `include` ends the document | line 2 for the highlighted text, the description's first line for the target |
  | an error in highlighted text, or an unknown target, in a `parsed-literal` inside an included file or in a document with an `rst_prolog` | counted from the including document, or with the lines of the prolog | the block's own line |
  | an error in highlighted text, or an unknown target, in `:type:` or `:default:` of `confval` | no line, or line 2 when the description has no content | the directive's line |
  | an error in highlighted text, or an unknown target, in the `:header:` of a `csv-table` with `:file:`; also an undefined label, or a missing document, term or download, when the table ends the document | line 1 of the document | line 1 of the CSV file, or a line after the directive for the label, document, term or download |
  | an error in highlighted text (under a `highlight` directive or with `highlight_language`) in a file taken in by `include` with `:literal:` or `:code:` | the included file with `:literal:`, no line with `:code:` | the directive's line |
  | a duplicate label from the `:name:` of an `include` with `:literal:` or `:code:` | the included file with `:literal:`, no line with `:code:` | the directive's line |
  | an error in highlighted text, an undefined label, or a missing document, image or download in what `rst_prolog` or `rst_epilog` adds; a duplicate label on code with a caption and a `:name:` at the top level | `<rst_prologue>`, `<rst_epilogue>` or `<generated text>` beside the source directory | the same name inside it |
  | an error in highlighted text, in `centered`, a Python field or a toctree title in a cell of a grid table (`centered` also in a simple table), in `centered` or such a field in an option list item (`-a  text`) that goes on after it, or in such a field in a glossary entry | line 2, or no line | the first line of the table, the option list or the glossary |
  | an unknown target in `centered`, in a cell of a grid or simple table or in an option list item that goes on after it | line 2, or no line | the first line of the table or the option list |
  | an undefined label, or a missing document, term or option, in an overlined title, in the argument of a `versionadded`, `versionchanged`, `versionremoved` or `deprecated`, or in a cell of a grid or simple table | a line or two later | the line of the title, directive or text |
  | a duplicate label on a grid or simple table or a glossary with `.. _dup:` before it, outside a Python field | no line, or the start of the list item, block quote or note around it | the line of the table or glossary |
  | a duplicate label on a field list with `.. _dup:` before it, in a list item or a block quote | the start of the list item or block quote | the line of the field list |
  | a duplicate label from the `:name:` of a table or of code with a caption, in a Python field | line 2 | the description's first line |
  | a missing document of a toctree in a `csv-table` cell | the line inside the cell; with `:file:`, that line under the name of the CSV file | the line inside the cell, counted from the table's first row, in the document |
  | `Footnote content expected.`, `Citation content expected.` | the last blank line after it; directly below another footnote, citation, target or comment, the first line of that run; one blank line below one, that blank line | the line of the footnote or citation |

- **A document that is not UTF-8**: Sphinx ends the build with `Encoding error!`
  (exit 2). sphinx-ultra reports an error for that document, builds the others and
  exits 1. It does so too when `source_encoding = 'latin-1'` names the encoding of the
  documents, with which Sphinx builds them: that setting reaches only included files
  here.
- **`include` with `:code:` and a language other than `text`**: docutils marks the
  tokens of such code itself, without Sphinx's highlighter. With `:number-lines:`, or
  when the file starts or ends with a blank line, Sphinx's page shows those tokens
  (`<span class="name">`); here the numbered code is plain, and the other is
  highlighted as a code block. The port of Pygments does not change this: docutils'
  own markup was left out of wave 5b.
- **`include` with `:parser:`** is refused for every parser, `rst` too: a `CRITICAL`
  message is printed, and the page lacks the file. Sphinx reads the file with that
  parser if it finds it, and ends with a `KeyError` when the file holds an automatic
  footnote without a label (`[#]_` or `[*]_`). (wave 6, which brings MyST)
- **`literalinclude` with `:pyobject:`** on a file that is not valid Python: Sphinx
  warns and leaves the block out. sphinx-ultra looks for the object's text and
  shows it, if it can.
- **`:lineno-start:`** of `literalinclude` above 9223372036854775807 is cut to that
  number.
- **A NUL byte in a code block**: Sphinx drops it and writes the block without its
  highlight wrapper; here it reaches the page. In Python, Python console or C code it
  also gives a lexer warning, outside strings, comments and console output.
- **`.. py:function:: f(a=lambda a: a)`**: Sphinx prints `lambda a: ...`,
  sphinx-ultra the whole lambda. One with several parameters (`lambda x, y: x`) is
  split at its commas.
- **`.. image:: //host/a.png`**: Sphinx writes a path up to the file-system root,
  sphinx-ultra `host/a.png`; both warn that the file is not readable. When the source
  directory holds a `host/a.png`, sphinx-ultra shows it without a warning.
- **A byte order mark with `source_encoding = 'utf-8'`, or two marks, before a title
  that has only an underline, exactly as long as the title**: Sphinx keeps one mark, so
  the title is one character longer and gets `Title underline too short.` or is a
  paragraph; sphinx-ultra does not count it.
- **`.. rst-class:: h` with an indented `.. target-notes::`** ends Sphinx's build
  with an `AssertionError` (exit 2). A release build of sphinx-ultra goes on; a debug
  build panics. (by design)
- **`self=` before `node=`, or `tagname=` before one of the two, as attributes of one
  `meta` field**: both tools end, and the error names another of them. (by design)
- **A chain of toctrees, each document naming the next**: Sphinx ends at about 480
  documents with `Recursion error!`. sphinx-ultra builds, but slowly: 480 documents
  take 8 seconds and 1,000 more than 45, and a chain of 5,000 overflows its stack.
  (by design)
- **773 of the 6,024 code blocks of CPython's own documentation are missing here**,
  at least 764 of them inside directives sphinx-ultra does not have: `doctest`,
  `testcode`, `testsetup` and `testoutput` of `sphinx.ext.doctest`, the directives of
  the C domain, and CPython's own. (M5 (c/cpp domains) for the C domain; the others
  come with extension support)

#### Writer

Owner: by design, where an entry does not name another.

- **The size of a JPEG 2000, HEIF, AVIF, TIFF, Netpbm, WebP or BMP file** is not
  read. With `:scale:`, and without both `:width:` and `:height:`, Sphinx writes the
  missing ones into the page; sphinx-ultra leaves them out and prints a notice.
- **An image's type comes from a built-in list**, not from the system's
  `/etc/mime.types` and the like: on a host where Python knows them, `.ogv` or
  `.mp4v` is a `<video>` in Sphinx and an `<img>` here.
- **A document title without text** (`\ `, or an image alone): Sphinx leaves the
  document out of `searchindex.js`, and ends the build with a `ValueError` when no
  document has a title with text. sphinx-ultra lists it, with the image's alternative
  text or nothing as its title, and goes on.
- **An AVIF file that names its brand only in a second `ftyp` box**, used with
  `:scale:`: Sphinx reads the size. sphinx-ultra warns `Could not obtain image size`
  and `Cannot scale image!`.
- **`:loading: embed` of an image file** prints docutils' ERROR with another second
  line, because the image is never embedded. For an image at a URL both say the same.
- **Some column widths whose sum exceeds 2^53** are rounded differently in the last
  digit (`:widths: 3941127265385527 5067163626924250`).
- **A docutils message about an included file** (`.. include:: q.inc`) or the `:file:`
  of a `csv-table` names the file relative to the source directory, in the page and in
  the warning. Sphinx names it relative to the working directory, so both agree when
  the build starts in the source directory.
- **A `download` of the source directory itself** (`/` or `.`) has another
  directory name under `_downloads/` in the link. Both tools warn that a directory
  cannot be copied, and the link leads nowhere.
- **A `download` role in a title, and a cycle of two or more documents that the root
  document's toctree reaches,** end the build as in Sphinx, but in the first case the
  `KeyError` can name another key or the page, and in the second Sphinx adds a hint
  about Python's recursion limit.
- **The report of a crash that Sphinx has too** ends here with the line `Sphinx 9.1.0
  crashes on this input; sphinx-ultra stops the build as it does.`
- **A node the HTML writer has no code for** ends the build with a `sphinx-ultra
  internal error` (exit 2); Sphinx ends with a `NotImplementedError`. No document is
  known that gives one.
- **`Unparseable C cross-reference` and `Unparseable C++ cross-reference`** are not
  printed, and `c:expr`, `c:texpr` and `cpp:expr` are not parsed (three rows of
  `KNOWN_AUX_GAPS`). With `-n`, Sphinx warns about a role of the C, C++, JavaScript or
  reStructuredText domain that finds nothing (`` :c:func:`f` ``), and sphinx-ultra
  does not. (M5 (c/cpp domains))

#### Highlighting

- **A language whose lexer is not ported** (`bash`, `console`, `json`, `ruby`,
  `python2`, …): Sphinx highlights it. sphinx-ultra writes plain text and one notice
  per language and build. It does not lex the code, so Sphinx's warning about an
  error in it is missing too, and a `-W` build can pass here and fail in Sphinx. One
  Ruby block of the HTML oracle holds this gap
  (`environment_projects/highlight_language_project`). (post-5b (lexers))
- **`guess`**: Sphinx picks the lexer whose pattern fits the text, when one fits;
  sphinx-ultra writes plain text. A notice says so in either case. (post-5b (lexers))
- **Options of a language that is not ported.** `stripnl`, `stripall`, `ensurenl`,
  `tabsize` and the shape of `filters` are read; an option of its own lexer
  (`{'php': {'startinline': 'maybe'}}`) is not, so a value that ends Sphinx's build
  passes here, and `raiseonerror` has no effect. (post-5b (lexers))
- **`python3: False` for a console session, and filters other than `raiseonerror`,**
  are not applied and print a notice. In Sphinx `python3: False` and the filters
  `codetagify`, `whitespace`, `keywordcase` and `tokenmerge` can change the page or the
  warnings; `highlight`, `gobble` and `symbols` changed nothing in the blocks that were
  built. An option name Pygments itself does not know gives a notice here
  and nothing in Sphinx; that holds for the old form `highlight_options = {'python': 5}`
  too. (by design)
- **Option names that clash with Python's own parameters** end Sphinx's build with a
  `TypeError`; here they give a notice. They are `self` for every language, `_alias`
  for a language Sphinx looks up in Pygments (`text`, `pytb`, `ruby`, `bash`, not
  `python`, `c`, `pycon`, `none` or `default`), `_text` under `guess`, and `_needle`,
  `_root_lexer` and `_language_lexer` for a console. A yes/no option, a filter name or
  an option name given as `bytes` is read as text, where Pygments ends the build;
  `tabsize` accepts bytes in both. (by design)
- **The code in a warning** shows some invisible characters as they are, where Sphinx
  prints escapes (`\u200b`, `\xad`): all format characters (U+200B, U+200D, U+00AD,
  U+FEFF and the rest of Unicode's category Cf), private-use and unassigned characters.
  A no-break space, U+2028 and control characters are escaped in both. (by design)
- **Speed on a second thread**: a thread that is not the first to use a lexer
  highlights at about half the speed (3.7 against 7.2 MB/s in one measurement).
  Pages are written on one thread today, so this matters only when they are written
  in parallel. (5c)

#### Templates

Owner: by design. The template engine is minijinja behind a layer that makes it
behave as Jinja2; these are the limits of that layer. Those with a case in
`tests/fixtures/jinja_compat.json` are listed with their output in
`DOCUMENTED_DIVERGENCES` (`src/html/jinja/mod.rs`). Sphinx's own templates use none
of them.

- **Valid Jinja2 that ends the build here** (exit 2, an error that names the
  construct). For some of these the error adds `Sphinx 9.1.0 fails on this template
  too`, which is wrong: Sphinx renders all of them.
  - Python methods of a string or a list (`'a b'.split()`, `'a'.upper()`,
    `[1].append(2)`, `(1, 2).count(1)`), `update` of a dict, and `'a%s' % 1`. The dict
    methods `get`, `items`, `keys` and `values` work.
  - The filters `tojson`, `urlencode`, `truncate` and the others of the list in
    [configuration.md](configuration.md#page-templates), and the functions `lipsum`,
    `joiner` and `cycler`.
  - Some arguments of a filter that works otherwise: `replace` with a count or with
    keywords, `sum(start=)`, `dictsort(false, 'value')`, a default for `int` or
    `float`, `join(attribute=)`, `trim(chars=)`, `batch(linecount=)` and
    `slice(slices=)`. The same arguments by position work for `trim` and `batch`.
  - `'x'|int` and `'x'|float`, where the text is no number; `first`, `last` or `items`
    of an undefined name; `slice` into more than 1,000,000 columns or a negative
    number of them.
  - `{{ +1 }}`, `{% print 1 %}`, `{% for a in 1, 2 %}`, `{{ 1, 2 }}`, and an integer
    outside 128 bits.
  - `pathto` with `baseuri`, `otheruri=` or a third positional argument.
  - Outside the blocks of a template that extends another: `{{ nope.x }}` of an
    undefined name, and a macro whose default calls a block (`a=self.footer()`).
- **Macros that hold a `{% block %}`** cannot be imported: `{% from %}` ends the
  build with an error that names the macro, and after `{% import %}` its name is
  unset and a call fails, with a notice. One called before its definition, or
  defined in a branch that is not taken, prints its body where Jinja2 says it is
  undefined.
  - A template that defines such a macro again under the name it has in the template
    it extends ends the build.
  - So does one that defines such a macro, under any name, and computes the name of the
    template it extends (`{% extends base %}`).
  - When the template in the middle of a chain of three computes that name, and the
    last one defines the first one's macro again, with a block in it, the page shows the
    macro of the last template, where Jinja2 runs the first one's with the block
    replaced. There is no message.
- **An import without `with context`**: the macros of the imported template see the
  variables of the page here, and not in Jinja2. A notice says so.
- **An outer name that a macro uses only as the object of a slice**
  (`{% macro m() %}{{ t[:3] }}{% endmacro %}`) is undefined inside the macro, which
  prints `[]`. This is a fault of minijinja; use the name once more in the macro.
- **Scope**: a variable set in an included template is visible to the template
  that includes it, and one set in a child's block to the parent's block that
  `super()` runs. A block inside a loop or inside another block sees the loop's
  variable and those the outer block sets, where Jinja2 needs `scoped`. A macro's
  default cannot name an earlier parameter. `{% with a=1, b=a %}` sees the new `a`.
- **Escaping**: a literal joined to an escaped value (`"<h1>" + title|e`) is not
  escaped again, where Jinja2 escapes the literal; text joined to a safe string is
  not escaped either.
- **Values that print or compare differently.**
  - A tuple prints as a list and equals one. `range(3)`, `{{ loop }}`, a namespace, a
    macro and the result of a dict's `items()` or `keys()` print in another form.
  - A list or a dict that becomes text through `~` or a filter such as `|lower` has
    double quotes. A string with U+200B or U+00AD prints it raw inside a list.
  - `//` and `%` by a negative number round differently. `x[1.0]` finds an item.
    `none[:2]` prints `[]`.
  - `loop.last` over a string is never true, and `loop|length` is always 11.
  - `'x'.title is defined` is false. `{'a': 1}|attr('a')` finds the entry.
  - The escapes `\/`, `\a` and `\v` and a backslash before a line end; `indent` of a
    text that ends in a newline; `capitalize` of `ǆ`; `groupby` when keys differ only
    in case.
  - The keyword of `map('default', default_value='x')` is lost, and `batch` and
    `slice` with `fill_with='z'` fill with the text `{'fill_with': 'z'}`. Give both by
    position.
- **`{% trans %}`** with a count that changes something each time it is read
  reads it twice. One that binds a variable, prints none and holds a single `%`
  (`{% trans a=1 %}100% sure{% endtrans %}`) ends the build here. Sphinx prints
  `100{'a': 1}ure`, or fails too, as for `100% off`. Write `%%`.
- **What stands outside the blocks of a template that extends another**: a block
  inside a top-level `{% with %}` or `{% filter %}` is printed once more before the
  page by Jinja2 and not here. A call of `warning()` there prints its warning here, and
  one of `accesskey()` uses up the key. `accesskey()` in an included template uses up
  the key of the page too. Outside the blocks, `{% set r = (self).q() %}` gives
  nothing, without a message; Sphinx gives the text of the block `q`, or ends the build
  when no block has that name. `{% set r = self.q() %}` outside the blocks ends the
  build here and works in Sphinx.
- **Templates Jinja2 rejects and sphinx-ultra renders**: `{% for x in none %}`,
  `{{ none < 1 }}`, `{{ 1 < 'a' }}`, `{{ 5 / 0 }}`, `{% include [] %}`,
  `{{ nope|int }}`, `{{ none|join(',') }}`, `{{ none|list }}`,
  `{% include "i" without context ignore missing %}`, `toctree(maxdepth=1e400)`, and
  `sourcename` in `html_context`, which ends Sphinx's build at `genindex.html`.
  `toctree()` with `docname` or `builder` ends both, with other words.
- **The variable `meta`** prints with its keys in sorted order and without `authors`;
  Sphinx keeps the order of the document. On the first page written in a build without
  `-j`, when a toctree names that document and it has no field list, `meta` is `None` in
  Sphinx and an empty dict here. With `-j 2`, `-j 4` or `-j auto` that page has an empty
  dict in both; the page of a root document without a field list then has an empty dict
  in Sphinx and `None` here.
- **A template that is not UTF-8** ends the build; Sphinx warns once per page and
  writes none. A template of a Sphinx theme that is not built in
  (`classic/layout.html`) is not found, and an `{% include %}` of it with `ignore
  missing` prints nothing.
- **Static templates** (`html_static_path`). Sphinx warns when one cannot be
  rendered, leaves its file out and goes on.
  - sphinx-ultra does the same, in its own words, for a syntax error, an undefined
    name, an unknown filter and a template that is not found.
  - It also leaves out a file whose template uses a syntax the engine lacks
    (`{% print 1 %}`, `{{ 1, 2 }}`, `{{ +1 }}`), which Sphinx writes.
  - A method or a filter the engine lacks ends the build. So do `{{ 5 // 0 }}`,
    `{{ none|length }}`, `{{ {}.get() }}` and `{% include nope %}` of an undefined
    name, where Sphinx only warns.
  - `{{ 5 / 0 }}` is written here, and Sphinx warns.
- **Absurd counts** in `indent` and `batch` (`{{ 'a'|indent(100000000000000) }}`) end
  sphinx-ultra with an abort when it asks for the memory. Sphinx runs on for `indent`
  and ends with a `MemoryError` for `batch`. A width such as `%1000000000000d` in
  `format` runs for a very long time in both.

#### Write step and files

- **Which pages a build writes.** Without `-E`, `-a`, or a changed template or setting
  that enters the pages (`html_title` or `project`, not `nitpicky`), Sphinx writes the
  pages of the documents that changed; sphinx-ultra writes all of them. Warnings that
  belong to writing a page so print again on a build where nothing changed, those about
  highlighted code included, and `-W` exits 1 where Sphinx's second build exits 0. The
  index entries in `searchindex.js` are those of the documents written in that build in
  Sphinx, and those of all documents here. (5c)
- **`.buildinfo.bak`** is not written when a setting that enters the hash has changed.
  When such a build then ends with an error in a document or a template, the old
  `.buildinfo` stays, where Sphinx has already written the new one. An old `.buildinfo`
  that holds something else gets no warning here (`Failed to read build info file` in
  Sphinx); one that is empty or has only its first one, two or three lines ends
  Sphinx's build with an `IndexError`. (5c)
- **Modification times**: images, downloads, sources, the logo, the favicon, the files
  copied from `html_static_path` and `html_extra_path`, and a theme's static files that
  are no templates (`doctools.js`, `file.png`) have the time of the build in the output;
  Sphinx keeps that of the source file. (5c)
- **The words of a file error** are the system's when a page, `.buildinfo`, a static or
  extra file, the logo or the favicon cannot be read or written:
  `Permission denied (os error 13)` for Python's
  `PermissionError(13, 'Permission denied')`. A file of a theme is named by its place in
  the binary (`sphinx-9.1.0/themes/basic/static/basic.css.jinja`), not by the path of an
  installed package. (by design)
- **A read-only `searchindex.js`** in the output ends the build; Sphinx replaces the
  file. A `basic.css`, `alabaster.css`, `pygments.css` or `documentation_options.js` in
  the output's `_static/` that may be written but not read ends Sphinx's build and not
  this one. (5c)
- **A file named exactly `_t` or `.jinja`** under `html_extra_path` ends Sphinx's build
  (`ValueError: Invalid name ''`) and is copied here. (by design)
- **`html_static_path` or `html_extra_path` as a dict** is read in the order of the
  sorted keys; Sphinx keeps the order of the file. (by design)
- **When `pygments.css`, `base-stemmer.js` or `english-stemmer.js` cannot be written to
  the output's `_static/`**, Sphinx skips the project's static files, the logo and the
  favicon; sphinx-ultra copies them. (by design)
- **An entry of `html_static_path` or `html_extra_path` that is a link to an output
  directory that does not exist yet** gets the warning `does not exist` here; Sphinx
  says `is placed inside outdir`. Both skip it. (by design)
- **A theme of the project named `basic` or `alabaster`** replaces the built-in one in
  Sphinx and is ignored here, with the notice about `html_theme_path`. (by design)
- **A file whose name is not UTF-8** (Linux) is skipped with a warning; Sphinx copies
  it. *Not probed.* (by design)
- **A named pipe** that an `include`, a `literalinclude` or a `:file:` option names,
  or that is itself a document, blocks the build, as in Sphinx. An `image` or `figure`
  with `:scale:` that names one blocks only Sphinx's, unless it has both `:width:` and
  `:height:`. (by design)

#### Command line

Owner: by design, where an entry does not name another.

- **Naming single documents** (`sphinx-ultra SRC OUT SRC/a.rst`) builds the whole
  project, with a warning; Sphinx builds those documents, and ends with exit 2
  when a name does not exist. (5c)
- **Refused with exit 2**: builders other than `html`, targets of `-M` other than
  `html` and `clean` (`help` too), and the options `-C` (`--isolated`), `-Q`
  (`--silent`), `-N` (`--no-color`), `-P` (`--pdb`), `--color` and
  `--exception-on-warning`. `--define` and `--html-define` work only as `-D` and `-A`.
- **`-j` with a number past 64 bits** is refused; Sphinx takes it.
- **An output path that is a file, or a directory that cannot be written**, ends both
  builds; the message here does not name the path.
- **`clean -o LINK`** and `build --clean` remove the link and leave the files it
  points to. `-M clean` empties the directory behind the link, as Sphinx's does.
- **What `clean` does not see**: a bare git repository (`x.git/`) inside a build's
  output, and, under the `clean` subcommand, documents with a suffix other than `.rst`
  and `.md`. With `source_suffix = ''` every `build --clean` after the first is
  refused.
- **`build --clean` with a setting that ends the build after the configuration is
  read** (`language = ''`) has already removed the old output.
- **With a link from the sources into the output directory and an `.rst` file offered
  as a download**, every `build --clean` after the first exits 1, unless
  `exclude_patterns` names the link; no source is lost.
- **`sphinx-ultra stats`** follows links to directories. A link to a directory
  around it makes it count the same files again and again until the path is too
  long; with two such links that takes practically for ever.

#### Gates and tools

- Two checks are left out of `tools/generators.list`, with the reason in the file: the
  English search terms, and the `local_needs` profile of the HTML oracle. (by design)
- The 89 sphinx-needs cases of the HTML oracle that can run are not held by a gate of
  the test run: sphinx-ultra has no sphinx-needs support yet. (by design)

## Known divergences from Sphinx 9.1.0 (M2 wave 5a-2)

Wave 5a-2 (PR #89) completes the read-side parity wave: smart quotes,
Sphinx's roles and custom roles, `rst_prolog`/`rst_epilog`, `source_suffix`
discovery, Python's formatting of the numbering and man-page formats, the
structure directives and Sphinx's extra directives. This section lists what a
user of the CLI notices, then every known difference from Sphinx 9.1.0 at the
end of the wave. Each entry was found by probing Sphinx 9.1.0 from the locked
oracle profile; behaviour no oracle on a macOS host can show (Windows and
Linux file systems, Windows `gmtime`) is marked *not probed*. "Decision *n*"
is a scope decision of the wave's plan.

### What a user notices

- **conf.py is read, not run, and three keys must evaluate.** `rst_prolog`,
  `rst_epilog` and `source_suffix` change every document, so a value the
  reader cannot evaluate is a configuration error, never a silently dropped
  value: an f-string, `.format()`, `%`, a call, a name, a walrus, a chained
  assignment, an augmented assignment other than a top-level `+=` of a literal
  to a value of its own type the reader holds (a string to a string, a list or
  tuple to one of its kind), `.append()` and the like, an assignment inside a
  block, or a change through `app.config` in `setup()`. In sphinx-build mode
  it exits 2:

  ```text
  Configuration error!

      sphinx.errors.ConfigError: cannot evaluate rst_epilog (conf.py, line 81: unsupported expression): sphinx-ultra reads conf.py without running it, so rst_prolog and rst_epilog must be string literals; set it with -D rst_epilog=... to build without editing conf.py
  ```

  The native `build` subcommand exits 1 with the same text, except that its
  advice names the command form that takes `-D` (``run `sphinx-ultra SOURCEDIR
  OUTPUTDIR -D rst_epilog=...` (`sphinx-ultra build` takes no -D)``). `-D
  rst_prolog=...`, `-D rst_epilog=...` or `-D source_suffix=...` builds such a
  project without editing conf.py, with Sphinx's stream. Where conf.py sets an
  attribute of that name (`app.config.rst_epilog = ...` in `setup()`), an item
  of that name on any object but `globals()`, `vars()` or `locals()`, or calls
  `setattr` with it (Sphinx stores those where an override does not replace
  them), the message says that `-D` does not replace it and asks for an edit
  of conf.py, and the build stops with `-D` too. Seven of the nine measured
  real-world projects that set a prolog or an epilog (Ceph, CPython, Godot,
  QEMU, Salt, Yocto, Zephyr) stop here unless `-D rst_prolog=` or `-D
  rst_epilog=` is passed. The other keys keep their rule: a construct the
  reader cannot evaluate is dropped with a notice on stderr, outside the
  warning stream.
- **`rst_prolog` and `rst_epilog` are applied**, as Sphinx inserts them: the
  lines unprocessed, under the `<rst_prologue>` and `<rst_epilogue>` sources,
  after a document's leading field list, with absolute line numbers that
  count the prolog. References to targets and substitutions defined there
  resolve, which closes the window wave 5a-1 opened. A true value that is no
  `str` (an int, bool, float, list, dict or tuple) gets Sphinx's type warning
  (``The config value `rst_prolog' has type `int'; expected `str'.``) and
  then fails the first document read with exit 2, as Sphinx crashes
  (`AttributeError: 'int' object has no attribute 'splitlines'`); a false
  one (`0`, `False`, `[]`, `b''`) only warns. A non-empty `bytes` value is the
  configuration error above.
- **conf.py string and number literals follow CPython 3.12** for every key:
  the string escapes (octal, `\x`, `\u`, `\U`, a backslash before a line
  break, an unknown escape kept with its backslash) and the raw and bytes
  prefixes, and the decimal number grammar (digit separators, exponents); a
  named escape (`\N{...}`) or a lone surrogate is a value the reader cannot
  evaluate. Annotated assignments (`x: str = '...'`) and the statements of a
  `;`-joined line are read; a name a `def` or `class` body assigns is local
  unless that body declares it `global`; a UTF-8 byte order mark before the
  first statement is skipped; a literal nested deeper than 200 brackets is an
  unreadable value (`too many nested parentheses`). An item assigned to a
  plain top-level dict literal (`html_context['source_suffix'] = ...`) is not
  a binding of the key it names.
- **Smart quotes are on by default**, as in Sphinx: the persisted text, the
  titles and the search index carry curled quotes, dashes and ellipses.
  `smartquotes = False` turns them off; `smartquotes_action` and
  `smartquotes_excludes` (with Sphinx's substring matching on languages and
  builders) work, and a mistyped `smartquotes` or `smartquotes_excludes` warns
  as `check_confval_types` warns. The quote tables are docutils 0.22.4's, per
  language. A block whose `language-*` class names a language docutils has no
  quotes for keeps ASCII quotes and warns `No smart quotes defined for
  language "xx". [docutils]` once per language per document, a record that
  counts toward `-W`.
- **Version-change directives** (`versionadded`, `versionchanged`,
  `deprecated`, `versionremoved`) inline-parse the directive line and
  nested-parse their content, so later paragraphs, directives and targets in
  it are no longer dropped.
- **Sphinx's roles, custom roles and the default role.** `kbd`, `guilabel`,
  `menuselection`, `samp`, `file`, `abbr`, `manpage`, `download`, `pep`,
  `rfc`, `cve`, `cwe`, `index`, `code` and the generic roles give Sphinx's
  nodes. A `!`-prefixed reference (``:keyword:`!for` ``) gives a plain
  literal with no warning. `.. role::`, `.. default-role::` and `default_role`
  work. Registrations carry to later documents in sorted docname order,
  including roles defined in included files and in `rst_epilog`;
  `.. default-role::` carries only while `default_role` is unset. The first
  document read starts from the fresh registry, every later one from the
  registry plus the prolog's definitions, as Sphinx's first read starts
  before any document registered a role; a role `rst_epilog` defines applies
  to later documents only. A warm build behaves like Sphinx's: a cached
  defining document contributes nothing. The order is the serial one at any
  `-j` (see the divergences).
- **Python formatting.** `math_eqref_format`, the `numfig_format` entries,
  explicit `:numref:` titles and `manpages_url` are formatted with Python's
  `str.format`, `str.format_map` and `%`: conversions, format specs, nested
  specs and `%` flags render as Python renders them, and a format Python
  rejects fails the build with exit 2 where Sphinx crashes. Directive
  options, lengths, `SOURCE_DATE_EPOCH`, conf.py numbers and the
  `.buildinfo` hash read and print numbers as Python's `int()`, `float()` and
  float `repr` do (`1e-05em`, `infpx`; `Exceeds the limit` past 4,300 digits;
  `code too large` from 2**31).
- **Discovery follows `source_suffix`** in both CLI modes (default `.rst`;
  from conf.py with the dict's order, a YAML or JSON config, or `-D`, where a
  value is one suffix, commas kept, as in Sphinx). A page is named after its
  docname (`<docname>.html`), so under `-D source_suffix=.rst,.txt` the file
  `index.rst,.txt` writes `index.html`, as Sphinx does. A record located at a
  document (`location=docname` or `(docname, line)`) names the file discovery
  found, whatever its suffix; one located by a `(source, line)` pair takes the
  source for a docname and appends `source_suffix[0]`, as Sphinx's `doc2path`
  does for a path that is no docname. `.md` and `.txt` files are no longer
  documents by default: no page, no search entry, and a toctree entry naming
  one warns `nonexisting document`. Discovery excludes what Sphinx's
  `find_files` excludes: `exclude_patterns`, `templates_path`, for the HTML
  builder `html_static_path` and `html_extra_path`, and `**/_sources`, `.#*`,
  `**/.#*` and `*.lproj/**`. sphinx-build mode excludes nothing else:
  `_build/`, hidden and VCS directories, `__pycache__/`, `Thumbs.db` and
  `.DS_Store` are walked, so a conf.py without `exclude_patterns = ['_build']`
  reads sources kept there, as Sphinx does. The native subcommand applies
  Sphinx's exclusions and keeps its own; with a YAML or JSON config, or none,
  it always leaves out `_templates` and `_static`.
  `include_patterns = []` discovers nothing. An unreadable document or
  directory is skipped with Sphinx's `Ignored unreadable document` WARNING and
  exit 0. A docname collision under two suffixes warns `multiple files found`
  on every build, and the first file in sorted order is kept. Patterns read
  character classes as Python's `re` does, toctree `:glob:` included. Docnames
  and pattern matching use the NFC form of a file name, which is opened by the
  name the file system returned.
- **A suffix mapped to another file type** (MyST's `'.md': 'markdown'`) stops
  the build only once discovery finds a document of that type, with a
  configuration error naming it, before any document is read (exit 2; exit 1
  in the native subcommand, whose advice names the sphinx-build form). A
  mapping no document uses builds (the Linux kernel's `'.yaml': 'yaml'`).
- **The root check and the `contents` fallback** (sphinx-build mode). A read
  that did not find the root document stops with Sphinx's error, exit 2 (for
  example `-D source_suffix=.txt` on a `.rst` project, a root that the
  patterns leave out, or a `root_doc` with no file); `include_patterns = []`
  names `[]` there. A project whose root is `index` that has a `contents`
  document and no `index` builds with `contents` as its root and prints
  Sphinx's `Sphinx now uses "index" as the master document by default...`
  warning on every build, which counts toward `-W`; such a project re-reads
  every document on every build, as Sphinx's `[config changed
  ('master_doc')]` does. `master_doc` and `root_doc` are one setting:
  conf.py's `master_doc` wins over its `root_doc`, a `-D master_doc` wins over
  both, and a `-D root_doc` yields to a `master_doc` that conf.py or `-D`
  set. The native subcommand runs neither check: it builds the documents it
  has.
- **Inputs that crash Sphinx 9.1.0 exit 2** (decision 13), in both CLI modes,
  in the phase where Sphinx crashes and after the records Sphinx prints first.
  The report gives Sphinx's category line for a Sphinx exception (`Sphinx
  error!`, `Extension error!`, `Extension error (sphinx.config)!`) and none
  for a plain Python exception, then the exception line indented four spaces,
  then a blank line and `Sphinx 9.1.0 crashes on this input; sphinx-ultra
  stops the build as it does.`, which starts with `<path>:<line>: ` for a
  crash in a document (`<path>: ` when no line is known) and with nothing for
  a crash outside any document (in the configuration or discovery). The first
  crashing document in sorted docname order decides, at any `-j`. The inputs:
  - roles: a trailing `&` in `guilabel` or `menuselection`; an `:index:`
    role with a removed entry type; a Sphinx role left as the default role
    across documents (`cannot determine default role!`); a `manpages_url`
    with an unknown or positional field; an `:external:` role called by
    another name;
  - directives: an empty `epigraph`, `highlights` or `pull-quote`, or an
    empty quote under `rst-class`; the `index` directive's removed entry
    types; a figure whose `:figname:` and `:name:` collide; a `meta` field
    named by whitespace alone; a `productionlist` with no production; a
    version-change directive spelled in another case (`.. VersionAdded::`);
    an undoubled `%` in a production group or a program name; a `:local:`
    `contents` in discarded `replace` content;
  - substitutions: an undefined nested substitution, a circular definition,
    one found in a dropped copy; a bibliographic field body holding only
    messages;
  - configuration: `today_fmt` with `%U` or `%W`; a `SOURCE_DATE_EPOCH` that
    `float()` or `int()` rejects, NaN, or one outside `time_t`, `struct tm` or
    the years 1 to 9999 where `|today|` is used (it used to fall back to the
    current time, so an environment that exports a bad value now fails); a
    non-string `source_suffix` item;
  - resolve time: numfig with a document lacking `displaymath` numbers; a
    format `str.format` rejects in `math_eqref_format`, `numfig_format` or a
    `:numref:` title.

  A root document not found (sphinx-build mode) also exits 2, but Sphinx
  raises that error on purpose: the `Sphinx error!` report ends with the
  exception and names no crash.

  In the native subcommand a crash writes the configuration records to the
  `-w` file before the report.
- **Configuration records in Sphinx's handler order**: the `config-inited`
  type warnings (`include_patterns`, `exclude_patterns`, `templates_path`,
  `rst_prolog`, `rst_epilog`, `smartquotes`, `smartquotes_excludes`, the two
  `int | None` keys, `toc_object_entries_show_parents`), the primary-domain
  check and the crash reports for a deleted or augmented value print in the
  order Sphinx's handlers run, and a configuration error after the build
  started prints the records before it first.
- **The structure directives** `contents`, `sectnum` (and
  `section-numbering`), `target-notes`, `header`, `footer`, `meta`, `title`
  and `restructuredtext-test-directive` are read as docutils 0.22.4 reads
  them. `contents` builds its table with backlinks from the section titles (an
  empty table removes its topic); `sectnum` numbers the sections, and the
  numbers reach the titles, the tocs and the long titles; `target-notes` turns
  referenced external targets into numbered footnotes; `title` sets the page's
  long title; `header` and `footer` build the document's decoration. `meta`
  nodes go to the head of the document in docutils' order (a meta inside a
  top-level list included), and meta keywords and header and footer words
  reach the search index. A `meta` directive keeps every attribute name,
  however many distinct names a build uses. A topic, sidebar or contents is
  accepted in `only`, `py:module`, object-description, glossary-definition,
  figure and `replace` content. These directives apply in discarded `replace`
  content as they do in docutils. An unresolved reference, an `:index:` or a
  `:download:` in a title a contents table lists is processed twice, so its
  warning prints twice, as in Sphinx. Inline markup next to an en dash, em
  dash, horizontal bar or ellipsis parses as in docutils.
- **Sphinx's extra directives**: `cssclass`, the `version-added`,
  `version-changed`, `version-deprecated` and `version-removed` spellings,
  `sectionauthor`, `moduleauthor` and `codeauthor`, `tabularcolumns`,
  `centered`, `acks` and `productionlist` (also as `std:productionlist`).
  `productionlist` tokens are std `token` objects: `:token:` references and
  the productions' own references resolve, `objects.inv` lists them, and a
  token described twice warns `duplicate token description`. A `%%` in a
  group or program name gives ids with one `%`. `acks` and `hlist` content
  that is not one bullet list warns `.. acks content is not a list` (and
  `.. hlist content is not a list`).
- **`:download:` references** register their files (`<md5>/<name>`
  destinations, `env.dlfiles`); a missing target warns `download file not
  readable`, a new record that can fail `-W`, and the document is re-read
  while the target stays missing, as in Sphinx. The py `:type:` field keeps
  every inline node.
- **New configuration keys**: `smartquotes`, `smartquotes_action`,
  `smartquotes_excludes`, `default_role`, `manpages_url`, `math_number_all`,
  `math_eqref_format`, `math_numfig`, `math_numsep`, `rst_prolog`,
  `rst_epilog`, `source_suffix` and `html_extra_path`; `html_static_path`
  and `templates_path` now feed discovery.
- **`-D` and `-A` follow Sphinx's conversions**: a dotted key reaches an item
  of a dict setting only (`-D html_context.key=value` keeps the text), so
  `-D output.html_theme=furo` is ignored with no record, as in Sphinx; a dict
  setting given whole warns `cannot override dictionary config setting`; a
  list value splits on `,` without trimming; the bool keys added in wave 5a
  take `0` or `1` only, and since wave 5b-2 every other bool key too; an `-A` value that `int()` reads is a number.
- **Caches.** The intersphinx inventory cache outlives a configuration change
  and `-E`, as Sphinx's does, so a remote inventory younger than
  `intersphinx_cache_limit` is not fetched again. A configuration change or
  `-E` empties the document cache only once the set-up succeeded, and only
  of the entries the cache wrote: other files in a shared `-d` directory are
  kept. A failed build removes `env.bin`.
- **Notices outside the warning stream**: a `nitpick_ignore_regex` entry in
  syntax the `regex` crate does not support (look-around, a
  back-reference) prints `nitpick_ignore_regex entry (...) uses
  regular-expression syntax sphinx-ultra does not support; the entry ignores
  nothing` on stderr, in the channel of the conf.py reader's notices.
- **Persisted formats.** `ENV_VERSION` is 7 (`env.dlfiles`), and every
  project's configuration fingerprint changes on the first build with wave
  5a-2, so that build re-reads everything; see the persisted formats below.
- **Library API.** `matching::get_matching_files` with an empty include list
  matches no file (it matched everything), and several public signatures
  changed; see the PR description of #89 for the list.
- **`sphinx-ultra stats`** still counts `.rst`, `.md` and `.txt` files,
  whatever `source_suffix` says.

### Open divergences, by owner

**Met by real projects** (the entries a real conf.py or toctree reaches
first):

- **An unevaluable `rst_prolog`, `rst_epilog` or `source_suffix`** (above):
  Sphinx builds with the computed value; sphinx-ultra stops with exit 2 (1 in
  the native subcommand) unless `-D` replaces the key. This is the plan's
  rule and an owner decision that can still change (a dropped value with a
  warning instead); an evaluator of f-strings over known literals is on the
  post-5a backlog, and would rescue at most one of the seven corpora.
- **A key assigned inside a top-level `if`, `try` or `else` block**: Sphinx
  takes the branch Python takes; sphinx-ultra drops the block's header with a
  notice and reads every assignment under it as unconditional, the last one in
  file order winning (Zephyr's `root_doc`, CPython's `html_style`). A one-line
  body (`if x: key = value`) is dropped with a notice instead, so its value is
  never read. Owner: the wave 5c backlog (evaluating `tags.has(...)` and
  similar conditions).
- **`+=`, `.append()`, `.extend()` and `del` on a key other than the three
  above**: Sphinx applies them; sphinx-ultra drops the statement with a notice
  and the earlier value stands (Ceph's `exclude_patterns`, QEMU's
  `extensions`). Owner: the wave 5c backlog, with the conditional blocks
  above.
- **A suffix an extension registers** (`myst_parser`'s `.md`, nbsphinx):
  Sphinx reads those documents with the extension's parser; sphinx-ultra
  does not discover them, and a toctree entry naming one warns `nonexisting
  document` (Salt lists `myst_parser`). Not probed: the locked profile ships
  neither extension. Owner: M2 wave 6 (MyST core) and M5 (nbsphinx).

**Wave 5b** closed its entries: the further copies of a record that each page's
sidebar prints, the loaded extensions in `searchindex.js`, the pages written
before a crash, and the inputs that crash Sphinx's HTML writer (a `:download:`
in a section title, a `numfig_format` that `%` cannot apply, a toctree cycle
the root document reaches). One is left:

- `:widths:` values past i64 give `invalid literal` where docutils reads them.

**Wave 5c** (builders, performance): see the 5a-1 section's decision 6 and
`:external:` placement, which stand.

**M5** (domains, the Python bridge):

- The `c`, `cpp`, `js` and `rst` domains: their directives stay `Unknown
  directive type` and their references are counted, not resolved. `c`/`cpp`
  references store Sphinx's `reftarget` and title (`~` removed, `:any:`'s
  `()` removed) since this wave.
- An `:external:` role without a domain under a default domain that is
  neither py nor std (`primary_domain = 'c'`): Sphinx searches that domain
  (`external c:func reference target not found`); sphinx-ultra searches py.
  An `:external:` role that names `c`, `cpp`, `js`, `rst` or `math`
  explicitly prints `domain for external cross-reference not found`.

**The post-5a backlog** (each ruled and documented at its code site):

- conf.py bindings the reader cannot see: `from m import *`, `exec(...)`,
  `globals().update(...)`, `match`/`case` captures, `__setattr__`,
  `object.__setattr__`, `__setitem__`, `delattr(...)`, a key named by a
  variable or an f-string, `getattr(builtins, 'setattr')`, a module bound to
  a name (`import builtins as b; b.setattr(...)`), and
  `app.config.source_suffix.append(...)` in `setup()`: Sphinx binds the
  value; sphinx-ultra keeps the earlier literal or none, which for a prolog is
  a build without it.
- conf.py spellings that fail closed (exit 2 where Sphinx builds): any
  `setattr(` call naming a must-evaluate key (a user method named `setattr`
  too); an attribute or item of another object naming the key, except an item
  of a plain top-level dict literal no later statement names (so
  `d.update({...})` between the literal and the item, or a `dict(...)` call,
  still stops); an item of `globals()`, `vars()` or `locals()`; `rst_epilog =
  rst_epilog + '...'`; `source_suffix.append(...)` on a name a `def` or
  `class` body binds locally; a top-level `case['x']: rst_prolog = ...` (an
  annotated item of a variable named `case`; Sphinx binds nothing); a one-line
  `case 'a': globals()['rst_prolog'] = ...`, which stops even under `-D
  rst_prolog=` and says `-D` does not replace it, where Sphinx uses the
  override.
- A function's `global` binding of a key is read in source order, not when
  the function runs.
- A statement the reader drops that raises when conf.py runs, or a text
  Python cannot compile (`007`, `1__000`, a literal nested past 200
  brackets, rejected f-string shapes): Sphinx exits 2 with its syntax or
  programmable error; sphinx-ultra drops the statement with a notice and
  builds (a must-evaluate key nested past 200 brackets is its configuration
  error). A key beside such a statement on a `;` line is read as on its own
  line. Three rejected f-string shapes before a prolog on the same line
  build without the prolog; two shapes the e2e suite pins end in a
  configuration error where Sphinx builds. A statement on a `;` line that
  starts on a bracket continuation is noticed at the logical line's first
  line.
- Number forms Python reads and the reader drops with a notice: other bases
  (`0x1F`, `0o17`, `0b101`), imaginary literals, a unary sign spelled apart
  or repeated (`- 5`, `--5`), `1.5e5.real`. An integer past i64 is read as a
  float (the `.buildinfo` hash and the type-warning text differ), except in
  the values Sphinx registers, which are kept as Python has them; a float
  past the float range is dropped where Sphinx keeps `inf`.
- A `bytes` value for a key other than the must-evaluate and discovery keys
  is read as a string, after Sphinx's type warning; a bytes `project`,
  `version` or `release` ends the build with exit 2, as it crashes Sphinx.
- Python's `SyntaxWarning` (an invalid escape) and `FutureWarning` lines on
  stderr are not printed.
- A conf.py in another encoding with a PEP 263 coding cookie: Sphinx builds;
  sphinx-ultra exits 2 and says that it reads conf.py as UTF-8.
- A conf.py of many rejected f-string lines takes time quadratic in the file
  size before it is read (about 25 s for 400 KB).
- An annotation that is itself a nested-quote f-string misleads the
  assignment split, and the key is dropped with a notice.
- `setup()` and handler shapes: a `del` in a handler, set-then-`del` in
  `setup()`, a handler `+=` under `-D`, a setup crash after a module-level
  `NameError`: Sphinx crashes with its own message or builds; sphinx-ultra
  keeps its configuration error or names another exception.
  `rst_epilog = b''` plus a handler `+=` names `NoneType` where Python says
  `can't concat str to bytes`. A bytes `source_suffix` exits 2 in both, with
  other wording.
- `-D` handling: a rejected override prints the `unknown config value`
  records before it, but not every record Sphinx prints first; a whole-dict
  `-D` whose setting `setup()` reads prints the unknown-override warning first
  and the dict warning without Sphinx's `while setting up extension conf.py:`
  prefix. (Wave 5b-2 closed the entries on repeated names, on numbers
  Python reads and Rust does not, on `true` for a bool and on this crate's own
  names.)
- Report order when two configuration failures meet: a rejected `-D` (or a
  conf.py syntax error, or a crashing dotted `-D`) together with an
  unreadable `SOURCE_DATE_EPOCH`: Sphinx reports one, sphinx-ultra the other;
  exit 2 in both.
- `sphinx-build` options the CLI rejects with exit 2 where Sphinx builds:
  `-C` (no conf.py), `-N`, `--color`/`--no-color`, `-Q`, `--silent`, `-P`,
  `--exception-on-warning`, `--define`, `--html-define`. A command-line
  argument that is not valid Unicode panics.
- The native subcommand: a configuration error exits 1, not 2; the root check and the `contents` fallback do not
  run.
- Adding or removing an extension with an `env_version` (intersphinx, todo,
  viewcode) or a "source directory has changed": Sphinx starts a fresh
  environment; sphinx-ultra treats it as a configuration change and re-reads
  every document once. Adding `master_doc = 'contents'` after fallback
  builds re-reads every document once where Sphinx re-reads nothing. A
  fallback that starts on a build reading nothing is stamped anyway, so the
  next build re-reads every document and prints their read records.
- With `-j N` Sphinx reads each chunk of documents in its own process: a read
  crash becomes `Sphinx parallel build error!` /
  `sphinx.errors.SphinxParallelError`, the crashing chunk's records lost; role
  registrations do not carry between chunks; and state that leaks from one
  document to the next in a serial build (a default role left set) does not
  leak across chunks, so such a project can build with exit 0 under `-j 4`
  when the two documents fall in different chunks. sphinx-ultra gives the `-j
  1` stream, order and exit status at any `-j`.
- An undecodable source file (a byte that is not UTF-8): Sphinx crashes
  (`Encoding error!`, `UnicodeDecodeError: ...`, exit 2); sphinx-ultra prints
  `<path>: ERROR: stream did not contain valid UTF-8` and exits 1. A crash
  report omits such per-file failures.
- A `:file:` csv-table whose file does not decode: Sphinx crashes
  (`UnicodeDecodeError`, exit 2); sphinx-ultra prints a CRITICAL `Problem with
  "csv-table" directive` record and exits 0. An include inside a csv cell
  locates its records in the included file (`part.inc:1`) where Sphinx
  prints the document's line.
- csv-table: a missing `:file:` names the option's value where Sphinx names a
  cwd-relative path; a `../data.csv` from a sub-directory's document is
  spelled `sub/../data.csv` in the cell messages' `source` attribute; a
  `:file:` (or `raw :file:`) through a directory that does not exist
  (`sub/../data.csv`) fails where Sphinx normalizes the path; an escape
  character outside quotes at the end of the data builds where docutils
  reports `unexpected end of data`.
- More than 65,535 nested-parse sources in one document (a csv-table of
  7,000 by 10 cells) lose the content past that point with a false
  `circular inclusion` warning.
- Docnames: a record in a document whose file name is decomposed prints the
  file system's spelling (`café.rst:4`, decomposed) where Sphinx prints the
  composed name; on Linux and Windows Sphinx skips such a document (`Ignored
  unreadable document`) and sphinx-ultra reads it (not probed). On Unix a file
  name holding a backslash keeps it in its docname, but custom patterns
  (`matching::normalize_path`) see a `/` there.
- Discovery residuals: a docname collision under several suffixes lists the
  files sorted and prints `Use '<path>' for the build.` where Sphinx lists
  them in directory order and prints `Use _StrPath('<path>') for the build.`;
  a dict `include_patterns`, non-string items in a pattern list, text after a
  class that `[!]` closes early: Sphinx crashes or reads Python's way,
  sphinx-ultra drops the items or prints the crash alone.
- A foreign entry in the `-d` directory named `doctrees`, `env.bin`,
  `.config-fingerprint` or `<64 hex digits>.json` is treated as the cache's
  own and deleted.
- A logger warning at a node inside the prolog or epilog, or a reporter
  record of an included file, when the build does not run from the source
  directory: Sphinx prints `<cwd>/<rst_epilogue>:N` and a cwd-relative
  include path; sphinx-ultra prints `<srcdir>/<rst_epilogue>:N` and a
  srcdir-relative one.
- Raw `rst_prolog`/`rst_epilog` lines that are blank but not empty: `| a`,
  a line of spaces, `| b` opens a nested line block where Sphinx reads an
  empty line-block line; a glossary line `term` then `\tdef` reads a second
  term where Sphinx reads a definition; a directive block whose separating
  line holds spaces and a tab is not split there.
- `.. option:: -a, [=x]` (an empty spelling after a comma): Sphinx prints
  `invalid pair index entry` at the nearest ancestor's line, or with no
  line; sphinx-ultra at the directive's line.
- A `:download:` of the source directory itself (`` :download:`\ ` ``) gives a
  dead link in both, under another name.
- A format field that reaches an attribute of a value (`{number.upper}`) in
  `math_eqref_format`, `numfig_format`, a `:numref:` title or
  `manpages_url`: Sphinx renders a bound-method repr; sphinx-ultra warns a
  stand-in `KeyError`. A `Did you mean` suggestion could differ for a
  character whose case mapping changed between Unicode versions.
- A `SOURCE_DATE_EPOCH` that `float()` reads and `int()` rejects: Sphinx's
  `Handler <function correct_copyright_year at 0x...>` holds a memory
  address; sphinx-ultra prints the literal `0x...`. On Windows Sphinx
  crashes for an epoch before 1970 or after year 3000 (`gmtime`); sphinx-ultra
  builds (not probed).
- A lone-surrogate `unicode` code (`Invalid character code`) where docutils
  reads it.
- A target in a figure's content that duplicates its `:figname:` prints one
  more `Duplicate explicit target name` (owner: the ids port).
- `:external:` misses print in document order; Sphinx prints them before
  the document's other reference warnings.
- `Unexpected indentation.` prints after the paragraph's inline records;
  docutils prints it first.
- `hlist :columns: 0` (or negative): Sphinx divides by zero (exit 2) or builds
  no column; sphinx-ultra builds two columns. A `rst-class` whose content is
  only a `target-notes` with nothing to note crashes Sphinx; sphinx-ultra
  builds. A `smartquotes_action` that is not a string warns as in Sphinx and
  is then treated as unset; for an int Sphinx crashes (exit 2). A `nitpick_ignore_regex` entry Python's `re` cannot compile crashes
  Sphinx (`re.error`); an entry the `regex` crate rejects but Python accepts
  (look-around) ignores nothing here, with the notice above.
- Pending transforms of one priority sort by number, docutils by the text
  `'%03u-%03u'`, so past 999 of them the order differs; past about 65,490 of
  them in one document they collide. A `pending` kept from discarded
  directive content adds `No suitable element following "rst-class"
  directive`, which docutils does not print.
- A reference or role name holding an Indic or Thai vowel sign: docutils'
  `\w` rejects it, sphinx-ultra accepts it as a name character.
- Depth limits: Sphinx stops with `Recursion error!` (exit 2) from about 80
  nested `py:class` directives, 98 nested `note`s and 500 chained custom
  roles, and a bullet list nested 150 levels or more crashes it when it
  pickles the doctree; sphinx-ultra builds these (probed: 198 nested
  `py:class`, 600 chained roles), its parser capping nesting at 200 levels.
  The read runs on threads with a 16 MiB stack; on Windows the build's main
  thread has 1 MiB, and a document nested 140 levels or more can abort
  there (not probed).
- `sphinx-ultra SRC OUT | grep -q ...` (stdout closed early): Sphinx exits
  120; sphinx-ultra panics (`failed printing to stdout`), exit 101.
- Windows line endings: Sphinx writes the warning stream and the `-w` file
  with `\r\n` on Windows; sphinx-ultra writes `\n` (not probed).
- Windows include paths (static reading of Sphinx's `ntpath`, not run on
  Windows): an include argument with a `\` root is not taken as
  srcdir-rooted; an absolute include argument keeps its written spelling
  (drive-letter case, short name, junction) where Sphinx resolves it;
  `.. include:: C:/proj/docs/sub/part.inc` opens a drive-relative path.
- A huge `intersphinx_cache_limit` or `cache_expiration_hours` overflows
  its arithmetic (the debug binary panics; the release binary wraps).
- An extension that cannot be imported (`extensions =
  ['sphinx.ext.nosuchext']`): Sphinx exits 2 (`Could not import
  extension`); sphinx-ultra builds, as it loads no extension.
- `trim_footnote_reference_space` is not mapped (a NOTICE says so since wave
  5b-1): docutils trims the space
  before a footnote reference and TargetNotes inserts none. No measured corpus
  sets it.

**Accepted (documented, no owner)**:

- A toctree with `:caption: True` stores no `rawcaption`; Sphinx stores
  `rawcaption="True"` (it feeds only i18n).
- `.. role:: s(samp)` with options after the base role was used earlier in the
  build: Sphinx prints `Error in "role" directive: no content permitted.` (it
  stores each call's options on the role, so the result depends on the
  process's history); sphinx-ultra registers the role for every document.
- A tuple-located record from an included file whose path is a docname appends
  `source_suffix[0]` where Sphinx takes that document's file.
- Discovery residuals: a tuple item in a `source_suffix` list stops the build
  with an `unhashable type: 'list'` crash report (exit 2), where Sphinx hashes
  the tuple and builds unless a file name ends with one of its strings; with
  `-c` and `source_suffix = ['.rst', 1]`, sphinx-ultra stops at the start of
  the build where Sphinx gets past discovery and crashes later, when every
  file ends with the earlier suffix; a non-string `source_suffix` item prints
  the crash without the `multiple files found` records Sphinx prints first.
- `contents` without a title is titled `Contents` whatever `language` is;
  docutils uses the language's label.
- `show_authors = True`: Sphinx emits a paragraph per author directive
  (`Section author: ...`); sphinx-ultra emits nothing, and since wave 5b-1
  prints a NOTICE that the key is ignored.
- A header or footer directive nested deeper than its part's own content
  puts its nodes before the enclosing header's instead of interleaving them.
- Two TargetNotes inputs on which Sphinx 9.1.0 never finishes (an inline
  reference before its embedded-URI target in the same paragraph; a block
  image `:target:` before the target): sphinx-ultra finishes with one note
  per target.
- The non-reStructuredText document check fails before any read, where
  Sphinx reads the documents before it and prints their records (see the
  file-type note above).

### Persisted formats

- `ENV_VERSION` is 7: `BuildEnvironment` gained `dlfiles`, the download
  collector's files.
- `DOCTREE_FORMAT_VERSION` stays 5, the value wave 5a-1 introduced: no
  release had written it when wave 5a-2 was finished, and wave 5a-2 changes
  what the trees mean, not their shape. The fingerprint change below is what
  keeps an older cache from serving a wave 5a-1 tree. If 0.8.0 is released
  from `main` before wave 5a-2 merges, `DOCTREE_FORMAT_VERSION` goes 5 to 6
  in its own commit before the merge.
- Every project's configuration fingerprint changes on the first build with
  wave 5a-2: `BuildConfig` serializes thirteen new keys (`smartquotes`,
  `smartquotes_action`, `smartquotes_excludes`, `default_role`,
  `manpages_url`, `rst_prolog`, `rst_epilog`, `math_number_all`,
  `math_eqref_format`, `math_numfig`, `math_numsep`, `source_suffix`,
  `html_extra_path`). A changed fingerprint empties the doctree cache and
  `env.bin` once the set-up succeeds, so the first build re-reads every
  document and no older cache can serve a stale tree.
- What the stored trees mean changed with the same shapes (the reason the
  fingerprint change matters): version-change content is nested-parsed;
  persisted text is smart-quoted; a Text whose data unescapes to nothing is
  kept; toctrees carry `rawentries` and `rawcaption`; Sphinx's role nodes
  replace the old std `pending_xref`s and carry the role text as `rawsource`;
  with a prolog or epilog every tree holds their nodes and shifted lines; a
  `download_reference` carries `filename` or `refuri`; a py `:type:` field
  keeps every inline node (`download_reference`, `manpage`, `desc_*`, ...),
  which it used to drop; `|today|` under a `SOURCE_DATE_EPOCH` with digit
  separators or non-ASCII digits holds that date (`float()`'s reading);
  `meta`, decoration, `contents` topics, section numbers and target notes are
  in the tree, `env.titles`/`longtitles`/`tocs` carry the numbers, and
  `env.longtitles` holds a `.. title::` value (`env.titles` too for a document
  without a section); an `:index:` or `:download:` in a title a contents table
  lists is collected twice in the environment, as in Sphinx; `productionlist`,
  `tabular_col_spec`, `centered` and `acks` nodes, `versionmodified` for the
  `version-*` spellings, and std `token` objects; ids with one `%`; a
  substitution definition's `rawsource` ends with its trailing blank lines; a
  toctree's `numbered` may be a string of digits past i64; c/cpp
  `pending_xref`s carry Sphinx's `reftarget`, title and context keys; manpage
  `refuri`, lengths, option values and error texts as Python formats them;
  docnames are NFC. A document whose read crashes is not persisted, and the
  environment is not saved after a crash.
- `.buildinfo` keeps its layout; its `config:` hash moves toward Sphinx's for
  projects whose `conf_values` changed (annotated assignments, `;` lines,
  dotted `-D` entries, `-A` numbers).

## Known divergences from Sphinx 9.1.0 (M2 wave 5a-1)

Wave 5a-1 (PR #83) is the first half of the read-side parity wave; wave
5a-2 (PR #89, [its own section](#known-divergences-from-sphinx-910-m2-wave-5a-2))
completed it, and the writer waves 5b and 5c follow. This section records
wave 5a-1's notes and divergences, corrected where wave 5a-2 changed a fact;
the open-divergence list of the whole wave is in the 5a-2 section. "Decision
*n*" is a scope decision of the wave's plan.

### What a user notices

- **No M1 validation warnings in sphinx-build mode** (decision 7). The
  directive/role validators run only under the native `build` subcommand;
  sphinx-build mode prints what Sphinx prints instead.
- **docutils' diagnostics are printed** (decision 4, 8): every reporter
  record — `Unknown directive type`, `Unknown interpreted text role`, a
  missing include, `Unknown target name`, `Undefined substitution referenced`,
  footnote and citation errors — on stderr and in the `-w` file, as bare
  Sphinx record lines (`path:line: LEVEL: text [docutils]`, a SEVERE as
  `CRITICAL`). stderr equals the `-w` file except for this crate's own
  notices: the `NOTICE:` lines, among them the `conf.py` reader's lines about
  dropped constructs and the `docutils.conf` notice.
  Progress lines need `-v`.
- **Reporter ERRORs no longer change the exit status** (decision 4): exit 0
  without `-W`, 1 with it (every record counts), 2 on a fatal error. Since
  wave 5a-2 an unreadable document is skipped with Sphinx's warning (exit 0),
  and an undecodable one exits 1 where Sphinx 9.1.0 crashes with exit 2.
- **`suppress_warnings` and `show_warning_types`** work as in Sphinx: a
  suppressed record is neither printed nor counted, and
  `show_warning_types = False` drops the `[type.subtype]` suffix.
- **A `docutils.conf` beside `conf.py` is not read**; its presence prints
  one `NOTICE:` line on stderr, outside the warning stream (decision 16).
- **New persisted formats**: `DOCTREE_FORMAT_VERSION` 2→5, `ENV_VERSION`
  3→6 and a new document-cache entry shape. The first build after upgrading
  re-reads everything. Wave 5a-2 moves `ENV_VERSION` to 7 and changes every
  configuration fingerprint ([persisted formats](#persisted-formats)).
- **The `:doc:` URL carve-out is gone**: a URL-shaped `:doc:` target warns
  `unknown document:` as in Sphinx (decision 17).
- **Warm builds re-emit consistency and resolve-pass records for every
  document** (decision 6, owner 5c). A warm `-W` build with a dangling
  reference fails where Sphinx's passes, because Sphinx's HTML builder writes
  only outdated documents and skips `check_consistency` when nothing was
  re-read (on CPython a no-change warm build prints 386 resolve-phase lines).
  Some warm builds also re-read documents Sphinx keeps, so their read-phase
  records print again: document-cache entries older than
  `cache_expiration_hours` (24 h), a `-t` tag or any config change that is not
  `rebuild='env'` (the whole-config fingerprint), `-a`, and the toctree
  containers of a deleted document — which also print the read-time
  `toctree contains reference to nonexisting document` wording where Sphinx
  prints the write-time `non-existing` one. Since wave 5a-2, adding
  `master_doc = 'contents'` to a project that built through the `contents`
  fallback re-reads every document once, where Sphinx re-reads nothing.
- **Reporter records of included files spell the path srcdir-relative**,
  which is docutils' cwd-relative spelling only when the build runs from the
  source directory; logger warnings print the absolute path, as Sphinx does,
  except `duplicate token description` (wave 5a-2), which Sphinx locates at
  the directive with the included file's relative spelling, as here.
- **`:external:` role diagnostics are reported at resolve time** (decision
  17, owner 5c), after the read records, and an included file's ones print
  its absolute path where Sphinx prints `doc2path(docname):lineno`.
- **`|today|` is formatted in English only** (`today_fmt` with `language`
  other than `en` still uses English names). Since wave 5a-2
  `SOURCE_DATE_EPOCH` is read as Python's `float()` and `int()` read it
  (`1_000` included), and a value Sphinx cannot read exits 2.
- **`rst_prolog`/`rst_epilog`** were not applied in wave 5a-1, so a
  reference to a name defined there printed an ERROR where Sphinx resolves
  it. Wave 5a-2 applies them, which closed that window.

### Open divergences, by owner

**Wave 5b** (HTML writer and alabaster) closed its entries: the image-scale
warnings, the line of a `system_message` without one, the source text of the
literal blocks, the date in a page and the toctree paths only the sidebar
uses. One is left:

- `include :code:` keeps the code as one text node. docutils marks its tokens
  itself, as `inline` nodes; that markup was left out of wave 5b, although the
  port of Pygments has landed ([wave 5b](#known-divergences-from-sphinx-910-m2-wave-5b), "Read side").

**Wave 5c** (builders, multi-document chrome, performance, golden corpus):
decision 6's write set and re-read policy, and decision 17's read-phase
placement of `:external:` diagnostics (both above); `dirhtml`/`dummy`
builder cases.

**Later milestones**: the `c`, `cpp`, `js` and `rst` domains (M5; their 38
prefixed directives stay `Unknown directive type`); extensions such as
`sphinx.ext.doctest` (M4); `DocInfo` and `|today|` for languages other than
English, and `term`/`classifier` `rawsource` with `ApplySourceWorkaround`'s
i18n half (M7); a grouped doc-field body located through docfields'
`inline(translatable=True)` wrapper (`:param x: body bad_` prints line 3 in
Sphinx, 1 here).

**Accepted (documented, no owner)** — location and parse-layer residuals,
each found by probing Sphinx 9.1.0 and documented at its code site, and
re-probed at the end of wave 5a-2. The example values below hold without an
`rst_prolog`; under one, Sphinx prints other lines for the glossary-term,
`parsed-literal` and csv-cell-target shapes (for example `index.rst:3`
instead of `part.inc:1` for the glossary term), and the difference stays:

- Line arithmetic: directive-line messages inside grid and simple table
  cells print one line low; a duplicate `:name:` on `include :literal:` is
  located at the directive line (Sphinx: the included file's start line + 1);
  the line-block directive's line arithmetic after an earlier include;
  inline messages in a glossary term after an include, or in an included
  file, print the term's own file and the line before the term's (as with
  no include), where Sphinx reads the term's 0-based offset back through the
  combined top-level input (a term on `index.rst:8` after an include prints
  `part.inc:1` in Sphinx, `index.rst:7` here); a
  line-block directive or glossary inside a cell takes the cell offset once
  (docutils twice); INFO records in cells keep the true line (pure-docutils
  doctrees only); `Title underline too short.` is missing before `Unexpected
  section title.` in nested contexts; a rubric ending a grid-table cell
  (final position 8 in Sphinx, 0 here); an empty `line` (line 0 in Sphinx).
- Targets and includes: an include inside a directive's content reads a
  shifted position (Sphinx `part.inc:2`, here `index.rst:14`); a target after
  an include inside a disconnected list keeps the top-level index;
  `parsed-literal` line numbers after or through an include (a small
  follow-up with `note_absolute_line`); a bare target ending a csv-table cell
  with a duplicate label prints the document where Sphinx prints
  `<unknown>`; duplicate labels on a plain grid or simple table and an
  `invalid index entry` in a csv cell are located by their spans in stage M.
- Glossary definitions, one class: records inside a glossary definition
  that Sphinx locates by the line the definition's own state machine counts,
  and that are located here at the line's own location. `Glossary.run`
  parses each definition as a fresh `StringList` at its input offset, the
  offset of its first line in its own line list, so that machine also counts
  the lines `insert_input` inserts, padding lines included, after the last
  line of an include's directive block in the definition (its option lines
  and any blank lines that close it); a node in a container without
  `document` keeps no source (`<unknown>`), and the reporter reads a line it
  gets without a source back against the top-level input. Known shapes: a
  bare target on `part.inc:5`, the file included in a definition on
  `z.rst:9` (Sphinx `part.inc:15`, 9 + 1 padding line + 5, or `part.inc:16`
  with a blank line and a comment after the include; here `part.inc:5`);
  the same file included inside a note in a definition, on `z.rst:11`
  (Sphinx `<unknown>:17`, 11 + 1 + 5; here `part.inc:5`); a bare target on
  `z.rst:11` closing a definition of a glossary inside a csv-table cell
  (Sphinx `z.rst:6`, that is 3 + 2 + 1, 3 being the definition's offset in
  the cell's own lines; here `z.rst:11`, and `z.rst:9` at the merge-base
  `a3c606a`: the value moved in M2 wave 5a-1 and is wrong both times); a
  target on `index.rst:11` after an include in a definition (Sphinx
  `index.rst:18`, here `index.rst:11`); a duplicate explicit target name on
  `index.rst:13` in a definition, after an include that precedes the
  glossary (Sphinx `index.rst:6`, the reporter reading the definition's
  count back; here `index.rst:13`). The exact fix is a port of Sphinx's
  per-definition nested parse (`nested_parse_to_nodes` with
  `offset=definition.items[0][1]`). Code sites (`src/rst/block.rs`): the
  guard and the `own_line` count in `resolve_absolute_lines`, and the
  hyperlink target's `note_explicit_target` call.
- Messages: duplicate inline-target messages are placed after the paragraph
  (docutils: before) and located at the text's line instead of the top-level
  machine position; a substitution definition reports `Problematic content`
  where docutils reports an earlier illegal node; a multi-line non-directive
  substitution body misses `Explicit markup ends without a blank line`;
  `Duplicate ID` for an `equation-<label>` is
  reported only when an equation target held the id first; its holder's
  start tag is read off the finished tree (a later duplicate section shows
  `dupnames=` where Sphinx printed `names=`). (A substitution message's
  literal block dropping the definition's trailing blank lines was fixed in
  wave 5a-2.)
- Tables: a simple-table span line that skips a column is accepted (docutils:
  `Column span alignment problem`); `Column span incomplete` is located at the
  table's first line and found before earlier rows' checks; the margin check
  runs line-major (docutils: column-major). `csv-table`'s malformed quoting is
  rejected as docutils rejects it since wave 5a-2; the escape character at the
  end of the data is in the 5a-2 list.
- Other: a code-block caption is parsed into an unattached container (Sphinx:
  attached, source `<generated text>`); directive option field names are not
  inline-parsed (a role there loses `unknown role name`); an `only` inside a
  container docutils fills before placing (definition, field body, table
  entry) stays inside it where Sphinx appends it after; a dropped external
  target gives an indirect target its id rather than its refuri; an
  `rst-class`-hoisted rubric's location; a `parsed-literal` hoisted out of a
  substitution definition keeps its own source; `figure_language_filename` is
  fixed at its default, `.*` image patterns are taken in sorted order (Sphinx:
  directory order) and the glob branch's `OSError` text is rebuilt
  best-effort; `env.metadata` omits the authors list and keeps `tocdepth` as
  text; tags with non-ASCII identifier classes and `\N{}` escapes are
  approximated;
  `suppress_warnings` entries `''`, `.` and `.*` do not drop
  `validate_intersphinx_mapping`'s type-less ERRORs; the closing line prints
  the output directory as given where Sphinx prints it relative (stdout only).

**Deferred past wave 5a** (decision 17): extracting doc fields, `include`,
the `SourceTable`, the role-directive functions, the structure directives and
the std-domain `productionlist` helpers out of `src/rst/block.rs` (about
26,500 lines at the end of wave 5a-2).

## Known divergences from Sphinx 9.1.0 (M2 wave 4.5)

Every one of these was found by probing the real toolchain, is documented at its
code site, and is deliberate. They are listed here so nobody has to rediscover
them. Divergences from earlier waves are recorded in the tables above; the ones
M2 wave 5a closed say so, and what is still open is in the wave 5a-2 section.

**Transforms not yet run (shape divergences)** — closed by M2 wave 5a-1.
`PropagateTargets`, `AutoNumbering` and `HighlightLanguageTransform` are ported
and applied to the persisted tree (the read transforms row), and the
`KNOWN_RESOLVED_GAPS` and `KNOWN_HIGHLIGHT_STAMP_GAPS` entries they caused are
gone. The parse layer itself stays transform-free by design (decision 1), so
`tests/doctree_differential.rs` still compares docutils' parse-layer trees.

**The file-inserting directives.**

- `:parser:` is refused, not silently ignored: `.. include:: f.md` with
  `:parser: myst` produces a SEVERE reading `parser mode is not supported by
  sphinx-ultra (planned with MyST, M2 wave 6)`. Sphinx would run the named
  parser.
- `:code:` **with a language argument** keeps its `literal_block` (classes
  `code <language>`, the file as `source`) for every language Pygments 2.21.0
  has a lexer for, and reports docutils' `No Pygments lexer found` for any
  other, as a Sphinx build does. The block holds the code as one text node:
  docutils' own token `inline`s inside it are left out (see
  [wave 5b](#known-divergences-from-sphinx-910-m2-wave-5b), "Read side").
- **Provenance path spelling.** docutils' `adapt_path` keeps the cwd-relative
  spelling of an *included* file only in the node `source` attribute; what a
  user sees from Sphinx is **absolute** — an in-include warning location is
  cwd-absolutized for a node location (`sphinx.util.logging.get_node_location`)
  and srcdir-joined for a `(source, line)` tuple (`env.doc2path`). This crate
  spells included-content provenance srcdir-relative throughout — node `source`
  attributes, circular-inclusion chains, SEVERE texts and in-include warning
  locations alike — so on the CLI a user sees a bare relative path
  (`part.rst:5: WARNING: …`) where `sphinx-build` prints the absolute one;
  the message bytes are identical. Since M2 wave 5a-1 a logger warning
  located at a node prints the node's source made absolute, as
  `get_node_location` does (`<srcdir>/part.rst:5`), so only docutils reporter
  records keep the relative spelling — docutils' own cwd-relative one when the
  build runs from the source directory, and a different one when it does not.
  The env oracle canonicalizes both sides (`canon_scope8`), which is sound
  because the same transformation runs on both and only prefix *presence* can be
  masked; any difference below the srcdir still diverges. This is plan §Scope-8.
- The **encoding table is narrower than `codecs.lookup`**: this crate accepts the
  codecs a documentation build realistically names, and rejects the rest with
  docutils' own error text rather than silently mis-decoding.
- **Empty-file `:number-lines:`** now sizes its column from `string2lines` like
  docutils. The `:code:` sibling keeps docutils' own ragged `startline + 1`
  quirk on purpose — that one IS the upstream behaviour.
- **`env.included` for an include that resolves *outside* `srcdir`.** Sphinx's
  `path2doc` lets `relative_to` fail and records the absolute path itself,
  suffix stripped, as a pseudo-docname — `env.included['index'] ==
  {'/…/ext/part'}` for `.. include:: link/part.rst` where `link` leads out of
  the tree; this crate records nothing there (`utils::path2doc`). The
  dependency record is identical on both sides. Output-inert: the set's only
  reader in 9.1.0 is `check_consistency`'s membership test against the real
  docnames, which a `/`-rooted name can never pass, so warnings and build
  output agree (env-oracle probe s1, round C). It would surface only through
  the env oracle's `included` key on a corpus project that includes an
  out-of-tree `.rst` through a symlink — none does; if one ever does, emit
  the pseudo-docname or exempt the key.

**Hyperlink targets and Python whitespace (panel fix rounds D and E).**

Round D's two entries here were both wrong, and round E replaced them with
code. What they claimed, and what was actually true:

- **A malformed multi-line target's fallback comment.** Round D held out
  `.. _name` + an indented `: uri` as "malformed on both sides, the comment
  starts on a different line". It is not: at round D this crate produced a
  **valid** `<target ids="name" names="name" refuri="uri">` and **no warning
  at all**, where docutils yields a `<comment>` holding `: uri` plus
  `WARNING line 2: malformed hyperlink target.` (the behaviour round D
  described belongs to a *different* input, `.. _name` + `   uri`). Round E
  ports `Body.hyperlink_target` whole — the one-line-at-a-time join with the
  continuation's indentation kept, `explicit.patterns.target` run by hand with
  its real tail `(?<![\s\x00])[ ]?:([ ]+|$)`
  (`non_whitespace_escape_before = r'(?<![\s\x00])'`, states.py:780 — the old
  in-code comment cited `(?<![ \n\x00])`, which does not exist), and the
  malformed path's line attribution and comment slice — and pins 20
  `round_e` docutils cases over it, this one included. No divergence remains
  in this construct.
- **Python `\s` outside the name paths.** Round D said "two docutils-parity
  nano-edges remain" and that every other site was "not name munging". Round
  D's own verifier refuted that with seven divergent sites, two of them id
  munging. Round E converted them all, plus every other site a probe could
  make diverge — `class_option`, `directives.uri`, `positive_int_list` (which
  had been raising an ERROR on `:widths: 1\x1f2`), `raw`'s `format`, the
  `unicode` directive's codes, `parse_directive_arguments`, extension-option
  field names, sphinx's `option_desc_re`, docfields' `split`/`rsplit`,
  `string2lines`' rstrip, and the whole inline-markup start/end-string
  lookaround family including `embedded_link`. The table below is the honest
  successor to the "sweep complete" claim. Its scope is the grep
  `is_whitespace|split_whitespace|\.trim\(\)|\.trim_start\(\)|\.trim_end\(\)`
  over `src/rst/` and `src/doctree/`, minus `py_isspace` lines and comment
  lines — widened in round F from the `trim()`-only grep round E ran (which
  had silently left the `trim_start()`/`trim_end()` family out) and
  re-probed with LEADING-character shapes, which round E's trailing/interior
  probes had not covered; what that turned up is in the round-F note below.
  It names every one of the **52** sites that grep returns at the round-F
  commit (`37a2c5e`), and `src/doctree/` has none (its only two hits are doc
  comments). The table cites each site by the function that held it at that
  commit; the line numbers it once cited have long moved.

| Site | Classification | Basis |
|---|---|---|
| `src/rst/block.rs` `capture_directive_record` (four sites) | benign | `directive_records` bookkeeping for the validation pipeline, not doctree output; the argument split it mirrors (`parse_directive_arguments`) is `py_split`. |
| `src/rst/block.rs` `try_footnote_def`, `parse_grid_table` (2), `parse_simple_table` (2), `parse_substitution_def` (2), `make_doc_field`, `convert_option`, `parse_enumerator` | benign | Blank-or-not tests over a whole line, a line's tail, or a table-cell view — text that `string2lines` (rounds E/F) or the cell slice (`get_2D_block`'s rstrip, round F) has already rstripped with `py_isspace`. Rust's White_Space set is a strict subset of Python's `isspace`, so `trim()` cannot find anything that rstrip left, and a tail of pure Python whitespace is already gone. Probed: `Sec\x1f` + underline, `- a\x1f`, `.. a\x1f`, `.. [1]\x1ftext`, `-a\x1f  desc`. |
| `src/rst/block.rs` `parse_grid_table` (8), `parse_simple_table` (9), `is_grid_table_top`, `is_grid_head_sep`, `is_simple_table_border`, `is_simple_table_top` | benign | `trim_end()` over whole table lines — borders, rows, the error literals' joined blocks — which carry no trailing whitespace at all after `string2lines`; the four border predicates (`is_grid_table_top`, `is_grid_head_sep`, `is_simple_table_border`, `is_simple_table_top`) mirror docutils' ` *$` tails, which admit spaces only, and one `parse_simple_table` site measures a tail already found non-blank with `py_isspace`. Same subset argument. Probed (round F): a nested grid table in a cell with `\x1f` before the closing `\|`, `\| >>> 1\x1f\|`, a line block and a literal block in a cell — all SAME. |
| `src/rst/block.rs` `run_program` | benign | `ws_collapse` (sphinx `ws_re`) already splits on `py_isspace`; the `trim()` only strips the argument's ends, which the collapse would drop anyway. |
| `src/rst/block.rs` `run_index` | benign | The `.. index::` line loop. Sphinx does not strip the line, but `process_index_entry` (round F: `py_isspace` throughout) strips a superset of what this `trim()` removes, and an all-whitespace line yields no entry on either side. |
| `src/rst/block.rs` `run_py_module`, `run_py_currentmodule` | benign — probed | `py:module`/`py:currentmodule`'s `self.arguments[0].strip()`. `parse_directive_arguments` (`py_split`, round E) has already removed a one-word argument's outer Python whitespace, and a two-word one is the `maximum 1 argument(s) allowed` error for these `final_argument_whitespace=False` directives. Probed `.. py:module:: \x1fa b` and the `currentmodule` twin — SAME. |
| `src/rst/block.rs` `parse_substitution_def` (three sites) | benign — probed | Multi-line substitution markers: docutils `.strip()`s each continuation (`substitution_def`) and the crate's `trim()` plus `trim_start()` offset land on the same remainder because the block's own indentation is spaces. Probed `.. \|a` + `   \x1fb\| replace:: x` and the NBSP twin — SAME. |
| `src/rst/block.rs` `parse_anonymous_shortcut` (two sites) | benign — probed | The hyperlink-target remainder feeds the ported `parse_target`, which — like docutils' `''.join(unescape(line).split())` — removes ALL whitespace with `py_split`. Probed `\x1f` leading the link, leading a second-line link, leading and trailing a continuation — SAME. |
| `src/rst/block.rs` `parse_linenos` (since renamed), `convert_option` | benign | Operands of `int()`: `parselinenos`' `a`/`b` halves (its outer `part.strip()` is `py_isspace` since round F) and `positive_int_list`'s items. `int()` strips exactly Unicode White_Space — Rust's set — so these trims reproduce it (see the `py_int_canonical` row). |
| `src/rst/block.rs` `dedent_lines` | ledgered, documented in place | `literalinclude` `:dedent:`'s "non-whitespace stripped by dedent" check. docutils' is `str.isspace`-based; the dedent columns are spaces by construction in every probed shape, so no input reaches the difference. |
| `src/rst/block.rs` `py_int_canonical` (now `py_int`, with `src/pyformat.rs` since M2 wave 5a-2) | **benign, and `py_isspace` would be WRONG** | `py_int_canonical`. Probed over all 0x110000 codepoints against CPython 3.12: `int()` strips Unicode White_Space only and *rejects* `\x1c`-`\x1f`, which `str.isspace` admits — `int('\x1f2')` raises, and docutils reports it (`:widths: 1,\x1f2` → `invalid literal for int() with base 10: '\x1f2'`). Rust's `trim()` is the exactly-right predicate. |
| `src/rst/inline.rs` `emit_sphinx_extlink`, `apply_role` (two sites each) | **ledgered — real divergence at round F; closed since** (Sphinx 9.1.0 and this crate print the same records for these shapes at the end of M2 wave 5a-2) | Sphinx's `explicit_title_re = r'^(.+?)\s*(?<!\x00)<(.*?)>$'`. Three probe-confirmed gaps in one construct: the crate takes the LAST `<` where the non-greedy `(.+?)` takes the FIRST (`` :pep:`a <b> <8>` `` → sphinx `invalid PEP number b> <8`, ours resolves PEP 8; `` :ref:`a <b> <c>` `` → sphinx `reftarget="b> <c"`, ours `"c"`); it trims the TARGET group (`:840`, `:1415`), which sphinx does not (`` :pep:`title < 8 >` `` → sphinx index entry `PEP  8 `); and the title's `trim_end()` (`:841`, `:1416`) is Rust's set where sphinx's is `\s`. Porting `explicit_title_re` properly is one wave-5 change, not three. |
| `src/utils.rs` `py_repr_str` (outside the grep's scope; its predecessor was `block.rs`' `py_repr`) | converted | `py_repr_str`'s printability test: `is_control() \|\| is_whitespace()` is exactly Cc ∪ Zs ∪ Zl ∪ Zp (Cs is unrepresentable in a Rust `char`). Cf/Co/Cn stay unescaped — the honest gap, since matching them needs a generated Unicode general-category table this tree does not have. Round F made this the ONE implementation: `block.rs`'s `py_repr` (directive messages, index tuples) and every warning-stream `%r` (toctree, resolver, py domain, intersphinx, builder) call it; `src/env/toctree.rs` had carried a second copy that escaped only `< 0x20` and `0x7f`. |

Round E's probes also turned up four divergences it did NOT change, each
verified present at `94b08cd` (so none is a round-E regression) and each
recorded with its input in
`.superpowers/sdd/2026-09-01-m2-wave4.5-py-domain/panel-fix-E-report.md`:

- **`explicit_title_re`** — the table row above (closed since).
- **A malformed substitution definition's fallback comment**, the exact
  sibling of the hyperlink-target bug round E fixed. `substitution_def`
  (states.py:2140-2178) also raises its `MarkupError` with the state machine
  already on the block's last line, and that block is gathered with
  `until_blank=False`, so it runs THROUGH a trailing blank: `.. |ab replace::
  q` + a blank line + `para` yields an EMPTY `<comment>` and the warning at
  line 2, where this crate emits a comment holding line 1 and warns at line 1.
  No control character is needed to see it. Round E stopped short because
  `indented_block` deliberately trims trailing blanks and the fix needs
  docutils' un-trimmed extent — a change to shared machinery that wants its
  own round. The single-line/EOF forms agree and ARE pinned
  (`substitutions.marker_*_before_close_malformed`).
- **`PropagateTargets` is not run at the parse layer** (plan §Scope-3, stated
  in-code at `src/rst/block.rs`). Sphinx's recorded doctree moves a block
  target's `ids` onto the next body node and leaves `refid` behind:
  `.. _t:` + a blank + `para` gives `<target refid="t">` + `<paragraph ids="t"
  names="t">` there, `<target ids="t" names="t">` + `<paragraph>` here. Closed
  by M2 wave 5a-1: the read transforms apply it (260) to the persisted tree,
  and the Sphinx oracle compares the post-read tree; the parse layer stays
  transform-free on purpose.
- **A simple-table cell's nested line attribution** is one line short:
  `=== ===` / `a::  b` / `=== ===` warns `Literal block expected; none found.`
  at line 4 under docutils and line 3 here. Round F found the same cell also
  carries a message docutils suppresses when the line is a bare `::` — see
  the round-F note below.

**Python whitespace, round F — the leading-character sweep.** Round E's
verifier found the table above had been scoped to a `trim()`-only grep, which
left the `trim_start()`/`trim_end()` family out, and named three divergent
sites. Round F widened the grep and — because round E's "benign" evidence had
been trailing/interior shapes only — re-probed every remaining site with a
LEADING NBSP or `\x1f` as well, against the pinned oracles through the fixture
generators' own harnesses (`gen_doctree_fixture.parse_pformat`,
`gen_sphinx_fixture.probe`, `gen_env_fixture.build_project`). That refuted
round E's "benign" verdict at twelve of the table's line numbers beyond the
glossary — seven in the whole-line row (both title trims, the simple-table
first-column and column-margin tests, the toctree entry, the `line-block`
line, the signature line) and five in the field row (option synonyms,
`parselinenos`, `parse_line_num_spec`, the meta-field name, and
`process_index_entry`'s three trims counted once); the field row's own stated
probe, `:emphasize-lines: 1\x1f,2`, is one of the pins that is red at
`5a5dd24`. It also found three `trim_start()`/`trim_end()` sites the old grep
had never listed (the field body, the option description, the `::` tail) and
one non-trim `str.strip()` test (`is_enumerated_list_item`). All of it is
fixed in code and pinned — docutils 718→735, sphinx 472→489, +2 unit tests,
+2 env tests. Rebuilt at `5a5dd24` against the new pins, the pre-fix crate is
red on 17 docutils cases, 13 sphinx cases, both env tests and both unit pins
(the other four sphinx cases are guards that already passed); each pre-fix
output is in
`.superpowers/sdd/2026-09-01-m2-wave4.5-py-domain/panel-fix-F-report.md`:

- The three named sites: the definition-list term `rstrip()`s
  (`states.py:3015` — `term\xa0 : cls` → `term`); the sphinx glossary term and
  its first classifier are VERBATIM (`split_term_classifiers` — `term\xa0` and
  the index entry `'term\xa0'` keep the NBSP, and `term : \xa0cls` keeps it in
  the key), which also replaced a `splitn(" : ")` with the ` +: +` split
  (`term  :  cls` and `term : a : b` came out right by way of the old trims
  and stay pinned as guards); `string2lines_tw` rstrips with `py_isspace`, so
  a 10 000-character included line plus `\x1f` is not over the line-length
  limit.
- `py_repr_str` is one implementation (`src/utils.rs`) behind every
  warning-stream `%r`, pinned by a toctree entry `foo\xa0bar` that sphinx
  reports as `'foo\xa0bar'`.
- A leading NBSP is KEPT where docutils' ` +` / `  +` regex tails keep it: a
  field body's first line (`:a: \xa0b`) and an option-list description
  (`-a  \xa0desc`) — the crate had `trim_start()`ed both.
- Python `strip()`/`lstrip()`/`rstrip()` where the crate had Rust's set: the
  `::` tail (`abc\x1f ::` → `abc`); `process_index_entry`'s five trims
  (`!\x1fa`, `single: \x1fa`, `a,\x1fb`, `a, !\x1fb`, `pair: \x1fa; b`,
  `a\x1f, b`); an overlined title (`\x1fT` → `T`) — while an underline-only
  title keeps a leading NBSP, because `Text.underline` only `rstrip()`s; the
  `line-block` directive's per-line strip and `lstrip`-measured indent (a
  leading NBSP is a nested `line_block`); the simple-table column margin and
  first-column blank tests (`a  \x1fb` is a two-cell row, `\x1f   c` a
  continuation); option synonyms (`-x, \x1f-y` registers both);
  `parselinenos` (`:emphasize-lines: \x1f1` and `1\x1f,2` highlight);
  `parse_line_num_spec` (`:lines: \x1f1`); `get_signatures` (a second
  signature line opening with `\x1f`); `_filter_meta_fields`
  (`:\x1fmeta private:` is filtered); and the table-cell views, now
  `get_2D_block`'s own rstrip (no input reaches the old `trim_end()` — every
  cell consumer rstrips again — but it is docutils' predicate now).
- NO strip where sphinx has none: toctree entries. `TocTree.parse_content`
  reads `self.content` verbatim, so an entry indented deeper than the block
  (`   a` / `     b`) names the document `'  b'` — nonexisting — and leaves
  `b` an orphan; the crate had trimmed it and resolved `b`.
- `is_enumerated_list_item`'s `if not next_line[:1].strip()`: a next line
  opening with an NBSP or `\x1f` is "blank or indented", so `1. a` /
  `\xa0b` IS an enumerated list (which then ends without a blank line) —
  not a trim site, but the same `str.strip()` semantics.

Two divergence classes the sweep found are NOT whitespace-predicate sites and
stay ledgered, each probe-confirmed at `5a5dd24` and unchanged by this round:

- **The indentation measure.** docutils' `get_indented` measures a line's
  indent as `len(line) - len(line.lstrip())` — Python `lstrip`, so an NBSP or
  `\x1f` after the spaces IS indentation — while `LineRec::indent` counts
  ASCII spaces: `para` + blank + `   \xa0quoted` is a block quote holding
  `quoted` under docutils and `\xa0quoted` here (the `\x1f` twin likewise).
  Changing it means changing the block model in `src/rst/lines.rs`, which
  every construct's dedent goes through — a wave-5 item, not a one-liner.
- **A bare `::` inside a table cell.** `Body.line` short-circuits
  `match.string.strip() == '::'` to text with no message; this crate emits
  the `Unexpected possible title overline or transition` INFO inside grid and
  simple cells (a top-level `::` agrees), on top of the one-line-short
  attribution recorded above. Unrelated to whitespace — the `\x1f`-free
  control diverges identically.

**Duplicate explicit targets set from a directive option.** When `:name:` (or
`figure`'s `:figname:`) repeats a name an earlier explicit target already
claimed, docutils appends its `Duplicate explicit target name: "…"` message to
the node it was set on and then **detaches it again** if that node's content
model rejects a `system_message` child (`nodes.py:1983-1990` — the `Messages`
transform would re-place it, and this crate runs no transform pass at the parse
layer). So at the parse layer docutils shows no warning at all on `image`,
`note` and `figure`; this crate emits the warning beside the node. Pre-existing
(wave 1-3 machinery, identical for plain `:name:`), probed in wave 4.5's review
round 1, and the reason the `figname`-collision case is held out of the docutils
corpus with its reason recorded at the case list in
`tools/gen_doctree_fixture.py`. Everything else about `:figname:` is at
parity.

**Cross-reference roles.**

- Closed since (re-probed at the end of M2 wave 5a-2: the shapes below give
  Sphinx's records). At wave 4.5 the explicit `Title <target>` split took the
  **last** `<` in the role text;
  Sphinx's `explicit_title_re` (`^(.+?)\s*(?<!\x00)<(.*?)>$`,
  `util/docutils.py`) takes the **first** one a non-empty title can precede, and
  its null-marker lookbehind makes an escaped `\<` ordinary text. Three shapes
  differ, each probed against sphinx 9.1.0 and silent on both sides:
  `:term:`a <b> <c>`` targets `c` here, `b> <c` there; `:term:`<foo>`` is an
  explicit reference to `foo` here, an implicit one to `<foo>` there;
  `:term:`a \<b>`` is explicit-to-`b` here, implicit-to-`a <b>` there (this
  crate unescapes before the split, so the marker is already gone). Wave-5
  backlog; the padding and whitespace halves of the same split are pinned by
  the oracle (`sx_roles.xref_explicit_target_padding_kept`).
- Equation references are resolved since M2 wave 5a-1, through the math
  domain (`src/env/math.rs`); `:eq:` left the "domain not implemented" count.

**`:pyobject:` and the `DefinitionFinder` port.**

- **`:tab-width:` (≠ 8) + `:pyobject:` + mixed indentation is the one combination
  that can change which TAGS are found**, not merely how they render: tab
  expansion at a width other than 8 can reorder indentation columns and so change
  the block structure the tokenizer sees. Kept out of the oracle corpora
  deliberately.
- A file that **tokenizes but does not parse** (`x = = 1`) yields tags here where
  sphinx's analyzer raises and warns. Better-than-sphinx, but a divergence: do
  not fixture an unparsable file.
- **PEP 701** same-quote f-string nesting is lexed pre-3.12 style. Python 3.12
  allows `f"{d["k"]}"`; this lexer ends the string at the inner quote. Signatures
  and module-level code that reach `:pyobject:` do not use it.

**The py signature grammar.**

- Expressions outside the supported subset take the `pseudo_parse_arglist`
  fallback silently. For comparisons, f-strings and `{**a}` dict unpacking
  sphinx *warns* (`NotImplementedError`/`ValueError` inside
  `signature_from_str`) where we stay silent; `lambda`, slices and `**kwargs`
  in a call are rendered rather than refused by sphinx, so there the difference
  is a different parameter list on our side with no warning on either — a
  `lambda` default in particular is comma-split by the fallback. What sphinx
  renders for the `**` case is not the source text, though: `_UnparseVisitor`
  formats every keyword as `f'{k.arg}={…}'` and a `**` keyword has `arg=None`,
  so `signature_from_str('(x=f(**kw))')` gives the default `f(None=kw)`
  (`sphinx/pycode/ast.py:127-131`, probed on 9.1.0; `(x=lambda a: a)` gives
  `lambda a: ...` and `(x=a[1:2])` gives `a[1:2]`). Complex defaults differ
  textually (`1 + 2j` vs `1+2j`).
- A return annotation ending in `)` — `f(x) -> (int, str)` — is a node-shape
  divergence: sphinx's `py_sig_re` swallows the parenthesised retann into the
  arglist and its def-wrapped grammar still yields params `[x]`, while this
  crate's arglist grammar rejects the text and pseudo-parses it (silently, no
  warning on either side). Documented T6 deviation 2; the case is held out of
  the corpus as `EXCLUDED["py.function_greedy_retann"]`
  (`tools/gen_sphinx_fixture.py`).
- Numeric source spelling is recovered in source order, which agrees with
  render order everywhere except one shape: `ast.Call` splits `args` from
  `keywords`, so a `*` unpack written AFTER a keyword argument is rendered
  before it and consumes the earlier token — `f(k=0x1, *a(0x2))` prints
  `f(*a(2), k=1)` where sphinx keeps `f(*a(0x2), k=0x1)`. The text order
  matches sphinx (`visit_Call` reorders identically); only a non-decimal
  spelling in such a fragment differs. Fixing it needs source spans on
  `PyConst` (panel fix round A residual, `src/py/arglist.rs` header).
- A multi-statement annotation (`int;`, `int\nstr` — `Module(body=[Expr,
  Expr])`, which sphinx's `functools.reduce` renders as the concatenation of
  both) falls back to a single whole-text cross-reference here. Conservative;
  recorded in `src/py/expr.rs`'s divergence list.
- `MAX_DEPTH` (200) is a whole-expression complexity budget — trailers and binop
  folds charge it too — so a flat ~200-operation chain errs into the fallback
  where CPython parses. Err-side and conservative.
- `repr()`'s printable test under-escapes the **unassigned (Cn)** code points; a
  full-codespace sweep against the pinned interpreter shows no over-escaping and
  no other under-escaping class.
- **`builtin_resolver`'s name sets are pinned to CPython 3.12**, the oracle
  toolchain (`WindowsError` is absent, for instance). They must be revisited on a
  toolchain bump; the provenance comment at `BUILTIN_CLASSES` carries the
  coupling.
- `sphinx` **crashes** (`AssertionError` at `sphinx/util/docfields.py:381`) on
  a `field_list` child that is not a two-child `field`; this crate passes such a
  child through. The trigger is **reachable**: `.. confval:: t` + `:type: *bad`
  (likewise `:default: *bad` and `:type: *a b`) — the unterminated emphasis
  drops a one-child `system_message` into the field list the directive
  generates — aborts a full `sphinx-build` 9.1.0, while the same field written
  in the directive *body*, `:type: int` and `:type: *bad*` build clean. (Task
  16's "does not reproduce" was read off the harness3 read-phase venue, which
  never runs `DocFieldTransformer`; three independent full-build reproductions
  in the panel round reversed it, and the in-code note at `doc_field_step1`
  carries the transcript.) The `len != 2` pass-through is therefore a live,
  deliberate better-than-sphinx divergence, unpinnable by an oracle — which is
  why `sx_std.confval_bad_type_markup` stays out of the sphinx corpus.

**Diagnostics.**

- **In-tree docutils `system_message`s are not surfaced on stderr.** Closed by
  M2 wave 5a-1: every reporter record is printed on stderr and in the `-w` file
  as Sphinx's `WarningStream` prints it, and counts toward `-W`; a broken
  `include` path fails `-W` as it does under `sphinx-build`.
- **References into a domain this build does not implement are counted, not
  warned about.** Every `refdomain` outside `{"", "std", "py"}` — `:c:`,
  `:cpp:`, `:js:`, `:rst:` — short-circuits in `src/env/resolve.rs` and is
  summed into the one-line `N cross-domain reference(s) not validated (domain
  not implemented until M5)` notice; sphinx resolves them and warns under `-n`.
  Closes with M5.
- **A `:doc:` target that looks like a URL is exempt from `unknown document:`.**
  Removed in M2 wave 5a-1 (decision 17): `:doc:`https://example.com/page``
  now warns `unknown document: 'https://example.com/page' [ref.doc]`, as
  Sphinx does.
- The three **glossary misformat warnings** are reported ONE LINE LOW, because
  sphinx reports them at a 0-based `content.items` offset that the reporter then
  renders as a 1-based line. Reproduced deliberately — the oracle compares bytes.

## Historical note

Previous versions of this document (and the README/VALIDATION_FEATURES_PLAN) marked
the domain system, directive/role validation, and constraint engine as "Fully
Implemented ✅". That was true of the *library code and its unit tests* but not of
the product: none of the three systems had ever been invoked by `sphinx-ultra build`.
This document tracks binary-reachable behavior only. M1 wired directive/role
validation; M2 wave 4 replaced the domain system outright with an oracle-pinned std
domain and deleted the original (`docs/DOMAIN_SYSTEM.md`, which documented only that
API, went with it); the constraint engine is still library-only, waiting on a
`ContentItem` producer in M4.
