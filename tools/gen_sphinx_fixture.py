#!/usr/bin/env python3
"""Generate tests/fixtures/sphinx_doctree_differential.json from Sphinx 9.1.0.

Regenerate with the locked core oracle profile:

    PYTHONNOUSERSITE=1 uv run --locked --python 3.12 \
        --project tools/oracle_profiles/core python tools/gen_sphinx_fixture.py

The same command with `--corpus html-oracle-docutils` writes
tests/fixtures/sphinx_docutils_doctree_differential.json instead: the
post-read and dummy-resolved doctrees of the HTML oracle's docutils snippets
(see `generate_html_oracle_docutils` below).

THE SPHINX ORACLE. This fixture records what a REAL `sphinx-build` read phase
produces for each snippet: the probe-validated minimal deterministic harness
(docs/plans/2026-08-13-m2-wave3-probes.md, section "## sphinx-oracle",
"harness3") drives `sphinx.util.docutils._parse_str_to_doctree` with
`default_settings=env.settings` and `transforms=app.registry.get_transforms()`
against a temp srcdir carrying a minimal conf.py with `extensions = []`.
That path was re-verified in this session to be byte-identical to a full
`SphinxTestApp(buildername='dummy')` + `app.build()` + `env.get_doctree()`
build for representative snippets (plain constructs, admonitions, images,
errors, tables, targets).

ORACLE VENUE NOTE (wave 4.5): the `include`/`literalinclude` directives are
NOT exercised by this corpus and must not be added to it -- every case here
is a single rst string against a fixed one-file srcdir, and file-inserting
directives need aux files beside the document. Their oracle venue is the
env fixture (tools/gen_env_fixture.py projects, which ship real member
files) plus unit/e2e tests.

DO NOT use `sphinx.testing.restructuredtext.parse()`: it builds an ad-hoc
settings dict that omits `doctitle_xform=False` (and the other
`sphinx.environment.default_settings` pins), so docutils' DocTitle transform
promotes lone top-level sections -- a document shape no real Sphinx build
produces (probes doc, "TRAP" finding).

Pinned configuration (recorded in the fixture header, asserted at runtime):
  - conf.py: extensions=[], master_doc='index', exclude_patterns=['_build']
  - confoverrides: smartquotes=False  (Sphinx enables docutils smartquotes by
    default; disabling keeps wave-1/2 text conventions -- probes doc gotcha).
    The `sx_smartquotes` family (wave 5a T16b) is read with them off too:
    tools/gen_smartquotes_fixture.py --variant reads the whole corpus again
    with them on, into tests/fixtures/sphinx_smartquotes_differential.json.
  - confoverrides: keep_warnings=True (FilterSystemMessages keeps WARNING(2)/
    ERROR(3)/SEVERE(4) system_messages in-tree like the wave-1/2 fixtures;
    DEBUG(0)/INFO(1) are still stripped -- probes doc FilterSystemMessages
    finding; INFO-emitting snippets are therefore excluded from this corpus)
  - env.settings pins (sphinx.environment.default_settings): auto_id_prefix='id',
    halt_level=5, doctitle_xform=False, sectsubtitle_xform=False
  - report_level: docutils default 2 (Sphinx pins none; probe-verified inert
    for tree shape -- system_message insertion is not gated by it)
  - language: 'en' (Sphinx default), docname: 'index'
  - sphinx.util.console.nocolor(): warning-stream text must not carry ANSI
  - per-case isolation: env.clear_doc + env.ref_context.clear() +
    env.prepare_settings before every parse (probes doc math-domain finding),
    and every parse in its own `docutils_namespace()`, because docutils' role
    and directive registries are process-global: a case's `.. role::` (or a
    `.. default-role::` while `default_role` is unset) would otherwise leak
    into every later case of its app (wave-5 research, roles/config report
    §6.1, probe P25); the role functions' `options`/`content` attributes
    are restored after every parse too, since a Sphinx role stores each
    call's options there and `.. role::` parses its options against them
    (`probe_namespace`)
  - default_role: `app.config.default_role`, passed to the parse the way
    `Builder.read_doc` passes it (`sphinx/builders/__init__.py:656`)

Read-phase transforms INSEPARABLE in this harness (probes doc enumeration --
this exact pipeline runs on every real Sphinx read; there is no lighter subset
through public API). Reader set: Substitutions(220), PropagateTargets(260),
DocTitle(320, disabled via settings), DocInfo(340), SectionSubTitle(350,
disabled), AnonymousHyperlinks(440), IndirectHyperlinks(460), Footnotes(620),
ExternalTargets(640), InternalTargets(660), StripComments(740, inert),
Decorations(820, inert), Transitions(830), ExposeInternals(840, inert).
Sphinx registry set (extensions=[]): ApplySourceWorkaround(10), i18n(10-25,
source of the document translation_progress attribute), RefOnlyBulletList(100),
DefaultSubstitutions/MoveModuleTargets/HandleCodeBlocks/AutoNumbering/
AutoIndexUpgrader(210), ReorderConsecutiveTargetAndIndexNodes(220), SortIds(261),
DoctestTransform(500), GlossarySorter(500), citation transforms(619),
UnreferencedFootnotesDetector(622), FootnoteDocnameUpdater(700),
SphinxSmartQuotes(750, disabled), SphinxDanglingReferences/SphinxDomains(850),
DoctreeReadEvent(880, fires doctree-read -> environment collectors, e.g.
ImageCollector adds `candidates` to every image node), UIDTransform(880,
invisible), AddTranslationClasses(950, inert), FilterSystemMessages(999),
RemoveTranslatableInline(999).

Normalization applied to recorded pseudo_xml (the ONLY rewrite): the temp
srcdir's index.rst absolute path -> "<snippet>" (the Rust test passes the
same token as ParseOptions.source_path); generation fails if any srcdir path
survives. The document-level `translation_progress="{'total': 0,
'translated': 0}"` attribute, which i18n.TranslationProgressTotaliser adds to
every document, is kept: the Rust read stamps it too (wave 5a, decision 9).

CORPUS POLICY (merge bar): every emitted case is byte-identical between this
Sphinx oracle and the wave-1/2/3 docutils parse layer, hence zero-divergence
against the Rust parser. Candidate cases where the Sphinx read phase genuinely
diverges from the docutils parse layer (INFO stripping, PropagateTargets/
IndirectHyperlinks/ExternalTargets/AnonymousHyperlinks target rewrites,
Footnotes+FootnoteDocnameUpdater, DoctestTransform classes, doc-start docinfo
consumption, Transitions edge warnings, Sphinx role replacements for
pep/rfc/code/index) are EXCLUDED and documented with full diffs in the wave-3
recon report (sphinx-harness-report.md). Later tasks extend this corpus with
Sphinx-specific directives (toctree, code-block, versionadded/
versionchanged/deprecated, seealso, only, highlight, math, index, rst-class,
...) once the Rust side grows the sphinx registry + env surface.

IMAGES (wave 5a, task 13a): image `candidates` were on the excluded list until
the read ran Sphinx's ImageCollector, which stamps every image with
`candidates="{'*': 'pic.png'}"` in the `doctree-read` slot of the read
(DoctreeReadEvent, 880). The Rust read runs it too, so an image case is
byte-identical and the policy no longer excludes one. Wave-4 task 9's
sphinx-mode `.. figure::` case, which pins where the `:name:` id lands (on
the figure in Sphinx; the docutils-mode fixture covers the image as
`dir_media.figure_name_option`), is folded in as `sx_image.figure_name`. The
`image file not readable` warning its missing `pic.png` raises is a logger
record, which a pseudo-XML fixture does not hold.

Wave-4 task 9 also left `ObjectDescription`'s `parse_content_to_nodes(
allow_section_headings=True)` (`directives/__init__.py:288`) out of the corpus.
That flag is docutils' `nested_parse(match_titles=True)`, which makes a section
title inside a description body open a real `section` AND lifts the
`BasePseudoSection` guard, so `.. topic::`/`.. sidebar::` are legal there. This
crate's nested parse is `match_titles=False` throughout, so both come back as
`Unexpected section title.` / `The "topic" directive may not be used within
topics or body elements.` — verified against the oracle in that task. Threading
a real `match_titles` through the nested parse is a change to the section
machinery itself, not to these directives, so it is deferred with the two
probe cases removed rather than committed as a knowingly-red corpus.

Provenance: cases whose (family, name) mirror a case of
tests/fixtures/doctree_differential.json reuse that case's exact rst input;
three inputs are new (marked). Never remove or rename existing cases; later
waves only EXTEND the corpus and SUPPORTED_KINDS.

PER-CASE CONFOVERRIDES (wave-4.5 task 8): a case tuple may carry a fourth
element, a dict of confoverrides applied ON TOP of the fixed CONFOVERRIDES
base (smartquotes/keep_warnings are never overridden per-case). One
SphinxTestApp is constructed per DISTINCT conf dict (cases grouped by their
JSON-serialized conf, mirroring the [SIG] appendix probe scripts) so fifty
conf cases do not spin fifty apps; the base settings assertions run against
every app. The fixture schema emits "conf" on a case ONLY when non-empty —
absent means defaults — and the Rust consumers map every conf key onto
the parse options (ParseOptions.py, PySigConfig, or ParseOptions.read,
ReadConfig: tests/support/fixture_conf.rs, wave 5a T17a), ERRORING on
unmapped keys so a future conf addition here fails loudly there instead of
silently parsing under defaults.

WAVE-4.5 EXCLUSIONS (py-domain corpus; every entry in EXCLUDED below carries
its reason and the assert keeps CASES disjoint from it — see that dict).
"""

import argparse
import hashlib
import io
import json
import shutil
import sys
import tempfile
from contextlib import contextmanager
from pathlib import Path

import docutils
import sphinx

EXPECTED_DOCUTILS = "0.22.4"
EXPECTED_SPHINX = "9.1.0"

assert docutils.__version__ == EXPECTED_DOCUTILS, (
    f"docutils {docutils.__version__} != {EXPECTED_DOCUTILS}; "
    "regenerate with the pinned command in the module docstring"
)
assert sphinx.__version__ == EXPECTED_SPHINX, (
    f"sphinx {sphinx.__version__} != {EXPECTED_SPHINX}; "
    "regenerate with the pinned command in the module docstring"
)

from sphinx.util.console import nocolor  # noqa: E402

nocolor()  # warning text must not carry environment-dependent ANSI escapes

from sphinx.parsers import RSTParser  # noqa: E402
from sphinx.testing.util import SphinxTestApp  # noqa: E402
from sphinx.util.docutils import (  # noqa: E402
    _parse_str_to_doctree,
    additional_nodes,
    docutils_namespace,
    patch_docutils,
    register_node,
)

SOURCE_TOKEN = "<snippet>"
# The `translation_progress` attribute i18n.TranslationProgressTotaliser
# stamps on every document (kept; see the docstring).
TRANSLATION_PROGRESS = "translation_progress=\"{'total': 0, 'translated': 0}\""
DOCUMENT_START_TAG = f'<document source="{SOURCE_TOKEN}" {TRANSLATION_PROGRESS}>'

CONF_PY = (
    "project = 'fixture'\n"
    "extensions = []\n"
    "master_doc = 'index'\n"
    "exclude_patterns = ['_build']\n"
)

CONFOVERRIDES = {"smartquotes": False, "keep_warnings": True}

# Node kinds the corpus may produce (post-transform tagnames). A snippet
# producing anything else is a generator ERROR: the corpus must stay inside
# what the Rust parser implements. Later tasks EXTEND this set (toctree,
# compound wrappers, versionmodified, pending_xref, ...).
SUPPORTED_KINDS = {
    "#text",
    "document",
    "section",
    "title",
    "subtitle",
    "paragraph",
    "transition",
    "bullet_list",
    "enumerated_list",
    "list_item",
    "definition_list",
    "definition_list_item",
    "term",
    "classifier",
    "definition",
    "block_quote",
    "attribution",
    "literal_block",
    "line_block",
    "line",
    "comment",
    "target",
    "system_message",
    "problematic",
    # inline
    "emphasis",
    "strong",
    "literal",
    "reference",
    "title_reference",
    "subscript",
    "superscript",
    "abbreviation",
    "acronym",
    "math",
    # field lists
    "field_list",
    "field",
    "field_name",
    "field_body",
    # tables
    "table",
    "tgroup",
    "colspec",
    "thead",
    "tbody",
    "row",
    "entry",
    # admonitions
    "note",
    "warning",
    "tip",
    "hint",
    "important",
    "caution",
    "danger",
    "error",
    "attention",
    "admonition",
    # body directives
    "image",
    "figure",
    "topic",
    "sidebar",
    "rubric",
    "compound",
    "container",
    # wave-3 task 7: sphinx directives + xref roles
    "subtitle",
    "caption",
    "versionmodified",
    "inline",
    "seealso",
    "pending_xref",
    "highlightlang",
    "only",
    "toctree",
    "math_block",
    "index",
    "hlist",
    "hlistcol",
    "glossary",
    # wave-4 task 9: std-domain object directives + generic desc anatomy
    "desc",
    "desc_signature",
    "desc_name",
    "desc_addname",
    "desc_content",
    # wave-4.5 task 8: py-domain signatures, annotations and doc fields
    "desc_parameterlist",
    "desc_parameter",
    "desc_optional",
    "desc_returns",
    "desc_annotation",
    "desc_type_parameter_list",
    "desc_type_parameter",
    "desc_sig_name",
    "desc_sig_operator",
    "desc_sig_punctuation",
    "desc_sig_space",
    "desc_sig_keyword",
    "desc_sig_keyword_type",
    "desc_sig_literal_number",
    "desc_sig_literal_string",
    "desc_sig_literal_char",
    "literal_strong",
    "literal_emphasis",
    "pending_xref_condition",
    # wave 5a T16b: the smart-quotes family's option list, substitution
    # definitions and footnotes
    "option_list",
    "option_list_item",
    "option_group",
    "option",
    "option_string",
    "option_argument",
    "description",
    "footnote",
    "footnote_reference",
    "label",
    "substitution_definition",
    # wave 5a T17a: Sphinx's manpage and download roles
    "manpage",
    "download_reference",
    # wave 5a T18a: the structure directives' nodes (`generated` is
    # SectNum's, T18b; `raw` a custom `raw` role's)
    "generated",
    "meta",
    "decoration",
    "header",
    "footer",
    "raw",
    # wave 5a T18c: Sphinx's extra directives' nodes
    "centered",
    "acks",
    "tabular_col_spec",
    "productionlist",
    "production",
    # wave 5b T1a: RefOnlyBulletListTransform (html_compact_lists = False)
    "compact_paragraph",
}

# The sx_writer family's long inputs (wave 5b T1a: the HTML writer's
# coverage snippets), used by its tuples at the end of CASES.
SX_WRITER_C_STATES = r'''.. code-block:: c

   #include <stdio.h>
   #include "local.h" /* trailing comment */
   # include <stdint.h> // spaced directive
   #define MAX(a, b) ((a) > (b) ? (a) : (b))
   #define LONG_MACRO(x) \
       do { (x)++; } while (0)
   #define RATIO 3 / 4 /* inline */ + 1
   #define ONE 1 // one
   #if 0
   dead code
   #if NESTED
   still dead
   #endif
   #else
   int alive;
   #endif
     #if 0
   indented dead code
   #endif
     #pragma once

   /* A multi-line
      comment. */
   struct point { int x; double y; };
   union [[maybe_unused]] number { int i; float f; };
   struct { int anonymous; } instance;
   enum color { RED, GREEN = 2 };
   typedef unsigned long size_type;
   static const char *names[] = { "a\tb", "c\\d", "\x41\101\u00e9 é", L"wide", u8"utf" };
   extern int printf(const char *fmt, ...);
   [[nodiscard]] int checked(void);
   [[deprecated("use g()"), gnu::unused]] void old(void);
   [[gnu::aligned((8))]] int aligned;
   __int64 big; __m128 vec; __declspec(dllexport) int exported;
   _Noreturn void stop(void);
   _Bool flag; _Complex double z;

   static inline int
   helper(int value /* in */, char **out)
   {
       return value;
   }

   int main(int argc, char **argv)
   {
       // a line comment
       size_t n = sizeof(struct point);
       uint8_t byte = 0xFFu;
       atomic_int counter; pid_t pid;
       int oct = 0755, bin = 0b1010, dec = 1'000'000, neg = -42L;
       float f1 = 1.5f, f2 = 1e-3, f3 = .5, f4 = 0x1.8p3, f5 = 2.f;
       char c = 'a', nl = '\n', hex = '\x7f', wide = L'w';
       bool ok = true;
       void *p = NULL;
       char *s = "line one \
   line two";
       switch (argc) {
       case 1:
           break;
       case RED:
       case MAX(1, 2):
           goto done;
       default:
           return -1;
       }
       for (int i = 0; i < argc; ++i) {
           if (argv[i] != NULL && *argv[i]) {
               printf("%s: %d\n", argv[i], i);
           } else {
               continue;
           }
       }
   done:
       return ok ? 0 : ~n;
   }

A block that leaves a string and a comment open:

.. code-block:: c

   int odd = (struct >) 0;
   char *stray = "a \q b";
   char *broken = "no closing quote
   int after = 1; \
   int joined;
   /* open until the end
      of the block
'''

SX_WRITER_C_LEX_ERROR = r'''.. code-block:: c

   int price = 3 @ 4;

.. code-block:: c
   :force:

   int forced = 3 @ 4;
'''

SX_WRITER_PYCON_PYTB = r'''.. code-block:: pycon

   >>> values = [1, 2,
   ...           3]
   >>> print(values)
   [1, 2, 3]
   >>> 1 / 0
   Traceback (most recent call last):
     File "<stdin>", line 1, in <module>
   ZeroDivisionError: division by zero
   >>> raise KeyboardInterrupt
   KeyboardInterrupt
   >>> while True: pass
   ...
   Traceback (most recent call last):
     File "<stdin>", line 1, in <module>
   KeyboardInterrupt
   >>> def f():
   ...     return "text"
   ...
   >>> f(
     File "<stdin>", line 1
       f(
        ^
   SyntaxError: '(' was never closed
   >>>

.. code-block:: pytb

   Traceback (most recent call last):
     File "example.py", line 3, in <module>
       main()
       ~~~~^^
     File "example.py", line 2, in main
       raise ValueError("bad value")
   ValueError: bad value

   The above exception was the direct cause of the following exception:

   Traceback (most recent call last):
     File "example.py", line 5, in <module>
       handle()
       ...
   RuntimeError

   During handling of the above exception, another exception occurred:

   Traceback (most recent call last):
     File "example.py", line 7
       x = (
           ^
   SyntaxError: '(' was never closed
   Other output between tracebacks.
     File "headerless.py", line 1
       call(
   SyntaxError: no header line

   Traceback (most recent call last):
     ...
   ValueError: elided frames

A block in the default language that starts with a prompt:

.. code-block::

   >>> 1 + 1
   2
'''

SX_WRITER_CODE_BLOCKS = r'''.. code-block:: python
   :linenos:

   def one():
       return 1

.. code-block:: python
   :lineno-start: 98

   a = 98
   b = 99
   c = 100

.. code-block:: python
   :linenos:
   :lineno-start: 8
   :emphasize-lines: 1, 3-4

   first = 1
   second = 2
   third = 3
   fourth = 4

.. code-block:: python
   :caption: A *captioned* block
   :name: the-block
   :class: extra
   :dedent: 2

     indented = True

.. code-block:: text
   :emphasize-lines: 2

   plain one
   plain two

.. highlight:: python
   :linenothreshold: 2

A literal block over the threshold::

   x = 1
   y = 2
   z = 3

and one under it::

   x = 1
'''

CASES = [
    # ===== sx_plain =====
    ('sx_plain', 'paragraphs_single', 'Just some text.\n'),
    ('sx_plain', 'paragraphs_multiline', 'line one\nline two\n'),
    ('sx_plain', 'paragraphs_blank_separated', 'para one\n\n\npara two\n'),
    ('sx_plain', 'paragraphs_punctuation_text', 'x -- y; z: w, (v) [u].\n'),
    ('sx_plain', 'sections_simple_nested', 'Title\n=====\n\nPara under title.\n\nSub\n---\n\nPara under sub.\n'),
    ('sx_plain', 'sections_three_levels', 'A\n=\n\nB\n-\n\nC\n~\n\ndeep text\n\nD\n-\n\nback at two\n'),
    ('sx_plain', 'sections_over_under', '=====\nOver\n=====\n\nbody here\n'),
    ('sx_plain', 'sections_over_under_centered', '==========\n  Title\n==========\n\nbody\n'),
    ('sx_plain', 'sections_underline_exact_length', 'AB\n==\n\nx\n'),
    ('sx_plain', 'sections_underline_longer', 'AB\n=====\n\nx\n'),
    ('sx_plain', 'sections_unicode_title', 'Überblick\n=========\n\ntext\n'),
    ('sx_plain', 'sections_digit_title', '123\n=====\n\ntext\n'),
    ('sx_plain', 'sections_numbered_title', '1. Intro\n========\n\ntext\n'),
    ('sx_plain', 'sections_same_level_siblings', 'Alpha\n-----\n\none\n\nB\n----------\n\ntwo\n'),
    ('sx_plain', 'sections_whitespace_collapse_title', 'My  Section    Title!\n=====================\n\nx\n'),
    ('sx_plain', 'transition_basic', 'Para.\n\n----\n\nMore.\n'),
    ('sx_plain', 'transition_other_chars', 'a\n\n====\n\nb\n\n~~~~\n\nc\n\n****\n\nd\n\n::::\n\ne\n\n____\n\nf\n'),
    ('sx_plain', 'lists_bullet_simple', '- one\n- two\n- three\n'),
    ('sx_plain', 'lists_bullet_loose', '- one\n\n- two\n'),
    ('sx_plain', 'lists_bullet_nested', '- outer one\n\n  * inner a\n\n  * inner b\n\n- outer two\n'),
    ('sx_plain', 'lists_bullet_multi_paragraph_item', '- first para of item\n\n  second para of item\n'),
    ('sx_plain', 'lists_bullet_star_and_plus', '* star one\n* star two\n\n+ plus one\n+ plus two\n'),
    ('sx_plain', 'lists_bullet_marker_alone', '-\n  body from next line\n'),
    ('sx_plain', 'lists_bullet_ends_no_blank', '- item\nplain\n'),
    ('sx_plain', 'lists_bullet_deep_nesting', '- a\n\n  - b\n\n    - c\n\n      - d\n\n        - e\n'),
    ('sx_plain', 'lists_bullet_different_bullet_adjacent', '- a\n* b\n'),
    ('sx_plain', 'lists_bullet_item_with_quote', '- item\n\n      quoted deeper\n'),
    ('sx_plain', 'lists_enum_arabic', '1. one\n2. two\n3. three\n'),
    ('sx_plain', 'lists_enum_loweralpha', 'a. x\nb. y\n'),
    ('sx_plain', 'lists_enum_paren_arabic', '(1) x\n(2) y\n'),
    ('sx_plain', 'lists_enum_upper_paren', 'A) x\nB) y\n'),
    ('sx_plain', 'lists_enum_auto', '#. x\n#. y\n'),
    ('sx_plain', 'lists_enum_auto_continue', '1. one\n#. two\n'),
    ('sx_plain', 'lists_enum_single_i', 'i. single\n'),
    ('sx_plain', 'lists_enum_not_a_list', '1. one\nnot an item\n'),
    ('sx_plain', 'lists_enum_type_switch_aborts', '1. one\na. alpha\n'),
    ('sx_plain', 'lists_enum_continuation_lines', '1. first\n   more of first\n2. second\n'),
    ('sx_plain', 'deflist_simple', 'term\n    definition here\n'),
    ('sx_plain', 'deflist_classifiers', 'term2 : classifier one : classifier two\n    Definition2.\n'),
    ('sx_plain', 'deflist_colon_no_space', 'term:not a classifier\n    Definition.\n'),
    ('sx_plain', 'deflist_merge_items', 'term1\n    Def1.\n\nterm2\n    Def2.\n'),
    ('sx_plain', 'deflist_multi_para_definition', 'term\n    para one\n\n    para two\n'),
    ('sx_plain', 'deflist_nested_list_in_def', 'term\n    - a\n    - b\n'),
    ('sx_plain', 'deflist_ends_no_blank', 'term\n    def\nplain\n'),
    ('sx_plain', 'deflist_adjacent_items', 'term\n    def\nterm2\n    def2\n'),
    ('sx_plain', 'quote_simple', 'Para.\n\n    No matter where you go, there you are.\n'),
    ('sx_plain', 'quote_attribution', 'Para.\n\n    No matter where you go, there you are.\n\n    -- Buckaroo Banzai\n'),
    ('sx_plain', 'quote_attribution_em_dash', 'Para.\n\n    Quoted here.\n\n    — Author\n'),
    ('sx_plain', 'quote_two_quotes_split', 'Para.\n\n    First quote.\n\n    -- First Author\n\n    Second quote.\n\n    -- Second Author\n'),
    ('sx_plain', 'quote_nested_quote', 'Para.\n\n    outer quote\n\n        inner quote\n'),
    ('sx_plain', 'quote_list_inside_quote', 'Para.\n\n    - a\n    - b\n'),
    ('sx_plain', 'quote_multi_paragraph', 'Para.\n\n    first quoted para\n\n    second quoted para\n'),
    ('sx_plain', 'literal_expanded', 'Paragraph introducing::\n\n    literal line one\n    literal line two\n'),
    ('sx_plain', 'literal_minimized', 'Paragraph ends with ::\n\n    literal here\n'),
    ('sx_plain', 'literal_triple_colon', 'text:::\n\n    x\n'),
    ('sx_plain', 'literal_only_colons', '::\n\n    literal\n'),
    ('sx_plain', 'literal_quoted', 'Next is a quoted literal::\n\n> quoted line one\n> quoted line two\n'),
    ('sx_plain', 'literal_missing', 'Intro::\n\nNot indented.\n'),
    ('sx_plain', 'literal_ends_no_blank', 'para::\n\n    lit\nback\n'),
    ('sx_plain', 'literal_internal_blank_lines', 'code::\n\n    line one\n\n    line two\n'),
    ('sx_plain', 'literal_deeper_relative_indent', 'code::\n\n      six spaces\n        eight spaces\n'),
    ('sx_plain', 'lineblock_simple', '| Lend us a couple of bob till Thursday.\n| I am absolutely skint.\n'),
    ('sx_plain', 'lineblock_nested', '| top one\n| top two\n|     nested one\n| back\n|\n| after empty\n'),
    ('sx_plain', 'lineblock_continuation', '| A very long line\n  continued here\n| second\n'),
    ('sx_plain', 'lineblock_after_paragraph', 'Intro para.\n\n| line one\n| line two\n'),
    ('sx_plain', 'comment_target_comment_multiline', '.. This is a comment\n   that continues on\n   multiple lines.\n'),
    ('sx_plain', 'comment_target_comment_empty_start', '..\n\n   Indented block attached\n   to an empty comment start.\n'),
    ('sx_plain', 'comment_target_comment_bare', '..\n'),
    ('sx_plain', 'comment_target_comment_weird_colons', '.. just a comment::  with weird colons\n'),
    ('sx_plain', 'comment_target_comment_ragged', '.. first\n      deep\n   shallow\n'),
    ('sx_plain', 'comment_target_comment_adjacent_pair', '.. one\n.. two\n'),
    ('sx_plain', 'review_comment_triple_space', '..   comment text\n'),
    ('sx_plain', 'hardening_target_camel_name', '.. _CamelCase  Name: https://x/\n'),
    ('sx_plain', 'comment_target_target_backtick_name', '.. _`name with: colon`: https://x/\n'),
    ('sx_plain', 'comment_target_target_escaped_colon', '.. _a\\: b: https://y/\n'),
    ('sx_plain', 'comment_target_target_dup_external', '.. _dup: https://1/\n\n.. _dup: https://2/\n'),
    ('sx_plain', 'review_explicit_double_space_target', '..  _t: https://x/\n'),
    ('sx_plain', 'inline_basics_simple_emphasis', 'before *emph* after\n'),
    ('sx_plain', 'inline_basics_three_kinds', '*a* **b** ``c``\n'),
    ('sx_plain', 'inline_basics_word_chars_block', 'a*b*c\n\n2*3*4\n'),
    ('sx_plain', 'inline_basics_punct_after_end', '*emph*. and *emph*-like and *emph*, done\n'),
    ('sx_plain', 'inline_basics_escaped_stars_plain', '\\*not markup\\*\n'),
    ('sx_plain', 'inline_basics_escaped_space_joins', 'one\\ two\n'),
    ('sx_plain', 'inline_basics_markup_spans_lines', '*multi\nline* end\n'),
    ('sx_plain', 'inline_basics_triple_stars', '***x***\n'),
    ('sx_plain', 'inline_basics_first_end_wins', '*word *word*\n'),
    ('sx_plain', 'inline_basics_no_nesting_emphasis', '*a **b** c*\n'),
    ('sx_plain', 'inline_basics_literal_protects_markup', '``*not markup*``\n'),
    ('sx_plain', 'inline_basics_unclosed_emphasis', '*oops\n'),
    ('sx_plain', 'inline_basics_unclosed_strong', '**oops\n'),
    ('sx_plain', 'inline_basics_unclosed_literal', '``oops\n'),
    ('sx_plain', 'inline_basics_double_problematic', '(*emph *nope\n'),
    ('sx_plain', 'inline_basics_emphasis_in_list', '- item *emph* text\n'),
    ('sx_plain', 'inline_carriers_markup_in_title', 'The *Great* Title\n=================\n\nbody\n'),
    ('sx_plain', 'inline_carriers_literal_in_title', 'Using ``code`` Here\n===================\n\nbody\n'),
    ('sx_plain', 'inline_carriers_markup_in_term', '*term* text\n    definition\n'),
    ('sx_plain', 'inline_carriers_markup_in_attribution', 'Para.\n\n    body\n\n    -- *Anon* Author\n'),
    ('sx_plain', 'inline_carriers_markup_in_lineblock', '| plain line\n| *emph* line\n| ``lit`` line\n'),
    ('sx_plain', 'inline_refs_standalone_uris', 'Go to https://x and http://example.com/path?q=1 now.\n'),
    ('sx_plain', 'inline_refs_bare_interpreted', 'See `interpreted` here.\n'),
    ('sx_plain', 'inline_roles_generic_roles', ':emphasis:`text` and :strong:`text` and :literal:`text` end.\n'),
    ('sx_plain', 'inline_roles_sub_sup', 'Water :sub:`2` and x :sup:`2` end.\n'),
    ('sx_plain', 'inline_roles_title_aliases', ':title-reference:`Some Title` :title:`Some Title` :t:`Some Title` end.\n'),
    ('sx_plain', 'inline_roles_abbrev_acronym', ':ab:`St. Nick` and :ac:`NATO` end.\n'),
    ('sx_plain', 'inline_roles_math_role', ':math:`x^2 + y_1` and :math:`a\\\\b` end.\n'),
    ('sx_plain', 'inline_roles_literal_role_escapes', ':literal:`a\\*b` end.\n'),
    ('sx_plain', 'inline_roles_suffix_syntax', '`text`:emphasis: and `text`:strong: end.\n'),
    ('sx_plain', 'fields_basic_mid_document', 'A paragraph first.\n\n:name: value\n:other: thing\n'),
    ('sx_plain', 'tables_grid_minimal_2x2', '+----+----+\n| A  | B  |\n+----+----+\n| C  | D  |\n+----+----+\n'),
    ('sx_plain', 'tables_grid_colwidths', '+---+---------+--+\n| a | bbbbbbb | c|\n+---+---------+--+\n'),
    ('sx_plain', 'tables_grid_header_sep', '+----+----+\n| H1 | H2 |\n+====+====+\n| C  | D  |\n+----+----+\n'),
    ('sx_plain', 'tables_grid_two_header_rows', '+----+----+\n| H1 | H2 |\n+----+----+\n| H3 | H4 |\n+====+====+\n| C  | D  |\n+----+----+\n'),
    ('sx_plain', 'tables_grid_empty_header', '+----+----+\n+====+====+\n| C  | D  |\n+----+----+\n'),
    ('sx_plain', 'tables_grid_column_span', '+----+----+\n| A  | B  |\n+----+----+\n| merged  |\n+----+----+\n'),
    ('sx_plain', 'tables_grid_row_span', '+------+----+\n| span | B  |\n|      +----+\n|      | D  |\n+------+----+\n'),
    ('sx_plain', 'tables_grid_multiline_cell', '+----------+----+\n| Cells may| B  |\n| span.    |    |\n+----------+----+\n'),
    ('sx_plain', 'tables_grid_multi_para_cell', '+-------------+----+\n| para one    | B  |\n|             |    |\n| para two    |    |\n+-------------+----+\n'),
    ('sx_plain', 'tables_grid_list_in_cell', '+----------+----+\n| - item   | B  |\n| - two    |    |\n+----------+----+\n'),
    ('sx_plain', 'tables_grid_empty_cells', '+----+----+\n|    |    |\n+----+----+\n'),
    ('sx_plain', 'tables_grid_borders_only', '+----+----+\n+----+----+\n'),
    ('sx_plain', 'tables_grid_right_border_misaligned', '+----+----+\n| A  | B   |\n+----+----+\n'),
    ('sx_plain', 'tables_grid_short_bottom_border', '+----+----+\n| A  | B  |\n+----+---+\n'),
    ('sx_plain', 'tables_grid_unclosed_table', '+----+----+\n| A  | B  |\n'),
    ('sx_plain', 'tables_grid_nested_indent_in_cell', '+------------+\n|   deep     |\n| shallow    |\n+------------+\n'),
    ('sx_plain', 'tables_grid_table_in_list_item', '- item\n\n  +----+----+\n  | A  | B  |\n  +----+----+\n'),
    ('sx_plain', 'tables_grid_text_after_table', '+----+----+\n| A  | B  |\n+----+----+\n\nafter para\n'),
    ('sx_plain', 'review2_grid_cjk_cells', '+--------+------+\n| 漢字   | col2 |\n+--------+------+\n| x      | y    |\n+--------+------+\n'),
    ('sx_plain', 'tables_simple_basic', '=====  =====\nA      B\nC      D\n=====  =====\n'),
    ('sx_plain', 'tables_simple_header', '=====  =====\nH1     H2\n=====  =====\nA      B\n=====  =====\n'),
    ('sx_plain', 'tables_simple_multiline_row', '=====  =====\nfirst  cell\nmore   text\n-----  -----\nnext   row\n=====  =====\n'),
    ('sx_plain', 'tables_simple_column_span_rule', '=====  =====\nmerged cells\n------------\nA      B\n=====  =====\n'),
    ('sx_plain', 'tables_simple_right_edge_overflow', '=====  =====\nA      B and this extends beyond\n=====  =====\n'),
    ('sx_plain', 'tables_simple_borders_only', '=====  =====\n=====  =====\n'),
    ('sx_plain', 'tables_simple_border_mismatch', '=====  =====\nA      B\n===  ===\n'),
    ('sx_plain', 'tables_simple_margin_text', '=====  =====\nA     xB\n=====  =====\n'),
    ('sx_plain', 'tables_simple_three_columns', '===  ===  ===\na    b    c\nd    e    f\n===  ===  ===\n'),
    ('sx_plain', 'review2_simple_cjk_cells', '=====  =====\ncol 1  col 2\n=====  =====\n漢字   B\n=====  =====\n'),
    ('sx_plain', 'errors_underline_too_short', 'Long Section Title\n======\n'),
    ('sx_plain', 'errors_unexpected_indent', 'line one\nline two\n    Indented without blank line.\n'),
    ('sx_plain', 'errors_nested_transition', 'Para.\n\n    ----\n\n    quoted\n'),
    ('sx_plain', 'errors_nested_title', 'Para.\n\n    Fake\n    ====\n'),
    ('sx_plain', 'hardening_sections_no_blank_between', 'A\n=\nB\n=\n'),
    ('sx_plain', 'hardening_body_adjacent_after_underline', 'Title\n=====\nbody adjacent\n'),
    ('sx_plain', 'hardening_tab_in_literal', 'code::\n\n    a\tb\n'),
    ('sx_plain', 'hardening_lone_double_colon', '::\n'),
    ('sx_plain', 'mixtures_everything_adjacent', 'Head\n====\n\nterm\n    def\n\n- a\n- b\n\n1. one\n2. two\n\n::\n\n    lit\n\n.. done\n'),
    ('sx_plain', 'mixtures_literal_in_list', '- item with code::\n\n      indented code\n\n- next item\n'),
    ('sx_plain', 'mixtures_list_quote_list', '- outer\n\n      quoted in item\n\n  - inner after quote\n'),
    ('sx_plain', 'mixtures_comment_between_paragraphs', 'one\n\n.. hidden note\n\ntwo\n'),
    ('sx_plain', 'mixtures_lineblock_then_list', '| a\n| b\n\n- item\n'),
    ('sx_plain', 'mixtures_tabbed_list', '- item\n\n\tcontinued via tab\n'),
    ('sx_plain', 'target_external_only', '.. _docutils: https://docutils.sourceforge.io/\n\npara\n'),  # new input (not in docutils fixture)
    ('sx_plain', 'two_external_targets', '.. _a: https://x/\n.. _b: https://y/\n\npara here\n'),  # new input (not in docutils fixture)
    # ===== sx_admonitions =====
    ('sx_admonitions', 'dir_admonitions_note_indented_body', '.. note::\n\n   Body text.\n'),
    ('sx_admonitions', 'dir_admonitions_note_inline_content', '.. note:: inline text\n'),
    ('sx_admonitions', 'dir_admonitions_note_inline_plus_body', '.. note:: inline text\n\n   Body.\n'),
    ('sx_admonitions', 'dir_admonitions_note_class_option', '.. note:: inline text\n   :class: foo\n\n   Body.\n'),
    ('sx_admonitions', 'dir_admonitions_note_unknown_option', '.. note::\n   :bogus: x\n\n   Body.\n'),
    ('sx_admonitions', 'dir_admonitions_empty_note_error', '.. note::\n'),
    ('sx_admonitions', 'dir_admonitions_all_admonition_kinds', '.. warning:: w\n\n.. tip:: t\n\n.. danger:: d\n\n.. attention:: a\n'),
    ('sx_admonitions', 'dir_admonitions_generic_admonition', '.. admonition:: Custom Title\n\n   Body text.\n'),
    ('sx_admonitions', 'dir_admonitions_generic_admonition_class', '.. admonition:: T\n   :class: special\n\n   Body.\n'),
    ('sx_admonitions', 'dir_admonitions_generic_missing_arg', '.. admonition::\n\n   Body.\n'),
    ('sx_admonitions', 'dir_admonitions_note_nested_list', '.. note::\n\n   - a\n   - b\n'),
    ('sx_admonitions', 'dir_admonitions_note_named', '.. note::\n   :name: my-note\n\n   Body.\n'),
    ('sx_admonitions', 'dir_admonitions_nested_admonition', '.. note::\n\n   .. warning::\n\n      inner\n'),
    ('sx_admonitions', 'dir_admonitions_directive_no_blank_after', '.. note:: content\nadjacent para\n'),
    ('sx_admonitions', 'dir_options_duplicate_option', '.. note::\n   :class: a\n   :class: b\n\n   Body.\n'),
    ('sx_admonitions', 'dir_options_duplicate_option_mixed_case', '.. note::\n   :Class: a\n   :class: b\n\n   Body.\n'),
    ('sx_admonitions', 'dir_options_multiword_field_name', '.. note::\n   :class extra: v\n\n   Body.\n'),
    ('sx_admonitions', 'dir_options_class_empty_value', '.. note::\n   :class:\n\n   Body.\n'),
    ('sx_admonitions', 'dir_options_name_empty_value', '.. note::\n   :name:\n\n   Body text.\n'),
    ('sx_admonitions', 'dir_options_name_and_class', '.. note::\n   :class: foo bar\n   :name: target one\n\n   Body.\n'),
    ('sx_admonitions', 'dir_options_option_value_continuation', '.. note::\n   :class: foo\n      bar continued\n\n   Body text.\n'),
    ('sx_admonitions', 'dir_options_options_after_blank_are_content', '.. note::\n   :class: foo\n\n   :name: bar\n\n   Body.\n'),
    ('sx_admonitions', 'dir_options_two_blanks_before_content', '.. note::\n   :class: foo\n\n\n   Body after two blank lines.\n'),
    ('sx_admonitions', 'dir_options_malformed_field_marker_to_content', '.. note::\n   :class value\n\n   Body.\n'),
    ('sx_admonitions', 'dir_options_admonition_multiline_title', '.. admonition:: The Title\n   continues here\n\n   Body text.\n'),
    ('sx_admonitions', 'dir_options_admonition_punct_title_class', '.. admonition:: !!!\n\n   Body.\n'),
    ('sx_admonitions', 'dir_options_note_empty_uppercase', '.. NOTE::\n'),
    ('sx_admonitions', 'dir_options_note_marker_line_content_only', '.. note:: This whole line becomes content, not an argument.\n'),
    ('sx_admonitions', 'dir_options_warning_continuation_content', '.. warning:: Danger\n   ahead. This continues the paragraph.\n\n   Second paragraph of warning.\n'),
    ('sx_admonitions', 'dir_options_unexpected_indentation_in_note', '.. note::\n\n   a\n     b\n'),
    ('sx_admonitions', 'dir_options_note_content_unindent_warning', '.. note::\n\n   para\nafter\n'),
    ('sx_admonitions', 'dir_options_consecutive_directives_no_blank', '.. note:: one\n.. note:: two\n'),
    ('sx_admonitions', 'dir_core_no_space_paragraph', '..note::\n\n   Body text.\n'),
    ('sx_admonitions', 'dir_core_single_colon_comment', '.. note:\n\n   Body text.\n'),
    ('sx_admonitions', 'dir_core_two_spaces_comment', '.. note  ::\n\n   Body text.\n'),
    ('sx_admonitions', 'dir_core_one_space_before_colons_ok', '.. note ::\n\n   Body text.\n'),
    ('sx_admonitions', 'dir_core_case_insensitive', '.. NOTE::\n\n   Body text.\n'),
    ('sx_admonitions', 'remaining_kinds', '.. hint:: h\n\n.. important:: i\n\n.. caution:: c\n\n.. error:: e\n'),  # new input (not in docutils fixture)
    # ===== sx_body =====
    ('sx_body', 'dir_body_topic_basic', '.. topic:: Topic Title\n\n   Topic body paragraph.\n'),
    ('sx_body', 'dir_body_topic_no_body', '.. topic:: Topic Title\n'),
    ('sx_body', 'dir_body_topic_in_note', '.. note::\n\n   .. topic:: Inner\n\n      body\n'),
    ('sx_body', 'dir_body_topic_in_list_item', '- item\n\n  .. topic:: Inner\n\n     body\n'),
    ('sx_body', 'dir_body_topic_class_name', '.. topic:: T\n   :class: special\n   :name: my topic\n\n   Body.\n'),
    ('sx_body', 'dir_body_topic_markup_title', '.. topic:: *emphasized* title\n\n   Body.\n'),
    ('sx_body', 'dir_body_sidebar_title_body', '.. sidebar:: Sidebar Title\n\n   Sidebar body.\n'),
    ('sx_body', 'dir_body_sidebar_subtitle', '.. sidebar:: Sidebar Title\n   :subtitle: Sidebar Subtitle\n\n   Sidebar body.\n'),
    ('sx_body', 'dir_body_sidebar_subtitle_no_title', '.. sidebar::\n   :subtitle: A Subtitle\n\n   Body text.\n'),
    ('sx_body', 'dir_body_sidebar_no_title', '.. sidebar::\n\n   Body only.\n'),
    ('sx_body', 'dir_body_sidebar_nested_error', '.. sidebar:: Outer\n\n   Outer body.\n\n   .. sidebar:: Inner\n\n      Inner body.\n'),
    ('sx_body', 'dir_body_topic_in_sidebar', '.. sidebar:: Outer\n\n   .. topic:: Inner Topic\n\n      body\n'),
    ('sx_body', 'dir_body_rubric_minimal', '.. rubric:: This is a rubric\n'),
    ('sx_body', 'dir_body_rubric_options', '.. rubric:: Named rubric\n   :class: myrubricclass\n   :name: rub1\n'),
    ('sx_body', 'dir_body_rubric_markup', '.. rubric:: A *marked up* rubric\n'),
    ('sx_body', 'dir_body_rubric_content_error', '.. rubric:: Title\n\n   body not allowed\n'),
    ('sx_body', 'dir_body_rubric_missing_arg', '.. rubric::\n'),
    ('sx_body', 'dir_body_epigraph_attribution', '.. epigraph::\n\n   Epigraph text.\n\n   -- Attribution\n'),
    ('sx_body', 'dir_body_highlights_basic', '.. highlights::\n\n   Highlighted text.\n'),
    ('sx_body', 'dir_body_pull_quote_basic', '.. pull-quote::\n\n   Pulled text.\n'),
    ('sx_body', 'dir_body_epigraph_empty', '.. epigraph::\n'),
    ('sx_body', 'dir_body_epigraph_marker_line', '.. epigraph:: text on the marker line\n'),
    ('sx_body', 'dir_body_epigraph_unknown_option', '.. epigraph::\n   :class: x\n\n   text\n'),
    ('sx_body', 'dir_body_compound_two_paras', '.. compound::\n\n   First paragraph of compound.\n\n   Second paragraph of compound.\n'),
    ('sx_body', 'dir_body_compound_empty_error', '.. compound::\n'),
    ('sx_body', 'dir_body_compound_class', '.. compound::\n   :class: custom\n\n   Body.\n'),
    ('sx_body', 'dir_body_container_no_class', '.. container::\n\n   Container body.\n'),
    ('sx_body', 'dir_body_container_classes', '.. container:: custom-class another-class\n\n   Container body.\n'),
    ('sx_body', 'dir_body_container_bad_class', '.. container:: !!!\n\n   Body.\n'),
    ('sx_body', 'dir_body_container_named', '.. container:: cls\n   :name: cont\n\n   Body.\n'),
    ('sx_body', 'dir_body_parsed_literal_inline', '.. parsed-literal::\n\n   Text with *emphasis* and **strong** and a\n   `link <http://example.com>`_.\n'),
    ('sx_body', 'dir_body_parsed_literal_class', '.. parsed-literal::\n   :class: code-ish\n   :name: pl1\n\n   plain \\*escaped\\* text\n'),
    # ===== sx_image =====
    ('sx_image', 'dir_image_missing_arg', '.. image::\n'),
    ('sx_image', 'dir_image_content_not_permitted', '.. image:: pic.png\n\n   caption text\n'),
    ('sx_image', 'dir_image_align_vertical_error', '.. image:: pic.png\n   :align: top\n'),
    ('sx_image', 'dir_image_align_invalid_choice', '.. image:: pic.png\n   :align: sideways\n'),
    ('sx_image', 'dir_image_scale_not_number', '.. image:: pic.png\n   :scale: notanumber\n'),
    ('sx_image', 'dir_image_scale_negative', '.. image:: pic.png\n   :scale: -5\n'),
    ('sx_image', 'dir_image_width_banana', '.. image:: pic.png\n   :width: banana\n'),
    ('sx_image', 'dir_image_height_bad_unit', '.. image:: pic.png\n   :height: 10banana\n'),
    ('sx_image', 'dir_image_target_empty', '.. image:: pic.png\n   :target:\n'),
    # ----- wave-3 task 7: Sphinx directives + xref roles -----
    ('sx_directives', 'versionadded_bare', '.. versionadded:: 1.2\n'),
    ('sx_directives', 'versionadded_content', '.. versionadded:: 1.2\n\n   Some explanation text.\n'),
    ('sx_directives', 'versionadded_single_line', '.. versionadded:: 1.2 Available since this release.\n'),
    ('sx_directives', 'versionchanged', '.. versionchanged:: 2.0\n\n   Something changed.\n'),
    ('sx_directives', 'deprecated', '.. deprecated:: 3.0\n\n   Use something else.\n'),
    ('sx_directives', 'versionremoved', '.. versionremoved:: 4.0\n\n   Gone now.\n'),
    ('sx_directives', 'versionadded_markup', '.. versionadded:: 1.2\n\n   Text with *emphasis*.\n'),
    ('sx_directives', 'seealso_block', '.. seealso::\n\n   Some related thing.\n   Second line same paragraph.\n\n   A second paragraph.\n'),
    ('sx_directives', 'seealso_role', '.. seealso:: :doc:`somepage`, Chapter 3\n'),
    ('sx_directives', 'code_block_lang', '.. code-block:: python\n\n   x = 1\n   y = 2\n'),
    ('sx_directives', 'code_block_no_lang', '.. code-block::\n\n   plain text block\n   (no language argument at all)\n'),
    ('sx_directives', 'highlight_then_code_block', '.. highlight:: c\n   :linenothreshold: 5\n\n.. code-block::\n\n   int x = 1;\n'),
    ('sx_directives', 'highlight_bare', '.. highlight:: python\n'),
    ('sx_directives', 'code_block_full_options', '.. code-block:: python\n   :linenos:\n   :emphasize-lines: 2,4-5\n   :caption: example.py\n   :name: mycode\n\n   x = 1\n   y = 2\n   z = 3\n   w = 4\n   v = 5\n'),
    ('sx_directives', 'code_block_name_only', '.. code-block:: python\n   :name: mycode2\n\n   x = 1\n'),
    ('sx_directives', 'only_simple', '.. only:: html\n\n   HTML only content.\n'),
    ('sx_directives', 'only_expr', '.. only:: html and not epub\n\n   Complex expr content.\n'),
    ('sx_directives', 'rst_class', 'Title\n=====\n\n.. rst-class:: myclass otherclass\n\nParagraph after.\n'),
    ('sx_directives', 'toctree_bare_entries', '.. toctree::\n   :maxdepth: 2\n\n   installation\n   Linked Title <other>\n'),
    ('sx_roles', 'doc_role', 'See :doc:`somepage` here.\n'),
    ('sx_roles', 'doc_role_explicit_title', 'See :doc:`The Guide <somepage>` here.\n'),
    ('sx_roles', 'ref_role', 'See :ref:`Some Label` here.\n'),
    ('sx_roles', 'func_role', 'Call :func:`mymod.myfunc` now.\n'),
    ('sx_roles', 'func_role_tilde', 'Call :func:`~mymod.myfunc` now.\n'),
    ('sx_roles', 'domain_qualified_role', 'Call :py:meth:`obj.method` now.\n'),
    ('sx_directives', 'math_labeled', '.. math::\n   :label: eq1\n\n   E = mc^2\n'),
    ('sx_directives', 'math_unlabeled', '.. math::\n\n   a + b\n'),
    ('sx_directives', 'math_nowrap', '.. math::\n   :nowrap:\n\n   x\n'),
    ('sx_directives', 'math_marker_arg', '.. math:: E = mc^2\n'),
    ('sx_directives', 'index_single', '.. index:: single: MyTerm\n'),
    ('sx_directives', 'index_pair', '.. index:: pair: MyTerm; OtherTerm\n'),
    ('sx_directives', 'index_bare', '.. index:: MyTerm\n'),
    ('sx_directives', 'index_comma_main', '.. index:: foo, bar, !baz\n'),
    ('sx_directives', 'hlist_columns', '.. hlist::\n   :columns: 3\n\n   * a\n   * b\n   * c\n   * d\n   * e\n'),
    ('sx_directives', 'hlist_default', '.. hlist::\n\n   * one\n   * two\n   * three\n'),
    ('sx_directives', 'glossary_basic', '.. glossary::\n\n   environment\n      A structure where information about all documents under the root is\n      saved.\n\n   source directory\n      The directory which holds all source files.\n'),
    ('sx_directives', 'glossary_multi_term', '.. glossary::\n\n   term a\n   term b\n      Shared definition.\n'),
    ('sx_directives', 'glossary_case_and_underscores', '.. glossary::\n\n   HTTP_Method\n      A method.\n'),
    ('sx_directives', 'glossary_unusable_term_text', '.. glossary::\n\n   !!!\n      Punctuation only.\n\n   ???\n      More punctuation.\n'),
    ('sx_directives', 'glossary_serial_is_not_the_index_serial', '.. glossary::\n\n   !!!\n      Punctuation only.\n\n.. index:: Something\n'),
    ('sx_directives', 'glossary_term_with_markup', '.. glossary::\n\n   *emphasized* term\n      A def.\n'),
    ('sx_directives', 'glossary_sorted_classifier', '.. glossary::\n   :sorted:\n\n   zeta : key\n      Z def.\n'),
    # panel fix round A: `GlossarySorter` (priority 500) really reorders the
    # definition list, keyed on `unicodedata.normalize('NFD', term.lower())`.
    # >= 3 terms, mixed case, and a non-ASCII term so the NFD/lower key is
    # pinned rather than a plain byte sort.
    ('sx_directives', 'glossary_sorted_reorders_terms', '.. glossary::\n   :sorted:\n\n   zeta\n      Z def.\n\n   Alpha\n      A def.\n\n   \u00e9clair\n      E def.\n\n   beta\n      B def.\n'),
    # Without `:sorted:` the source order stands.
    ('sx_directives', 'glossary_unsorted_keeps_source_order', '.. glossary::\n\n   zeta\n      Z def.\n\n   Alpha\n      A def.\n'),
    ('sx_directives', 'glossary_comment_lines', '.. glossary::\n\n   .. a comment line\n   alpha\n      The first letter.\n\n   .. a comment line\n   beta\n      The second letter.\n'),
    ('sx_directives', 'glossary_comment_swallows_its_continuation', '.. glossary::\n\n   .. a comment line\n      continued under the comment\n\n   alpha\n      The first letter.\n'),
    # Wave-4.5 task 16: the three `Glossary.run` misformat warnings
    # (`domains/std/__init__.py:461-503`). They are reporter warnings, so
    # they land in the tree as system_message nodes BEFORE the glossary
    # node, and they are reported ONE LINE LOW (0-based `content.items`
    # offset rendered as a 1-based line) -- both of which these cases pin.
    ('sx_directives', 'glossary_term_without_preceding_blank_line', '.. glossary::\n\n   term A\n      def A\n   term B\n      def B\n'),
    ('sx_directives', 'glossary_terms_separated_by_empty_line', '.. glossary::\n\n   term A\n\n   term B\n      def AB\n'),
    ('sx_directives', 'glossary_terms_separated_by_empty_lines_twice', '.. glossary::\n\n   term A\n\n   term B\n\n   term C\n      def\n'),
    ('sx_directives', 'glossary_misformatted_indentation', '.. glossary::\n\n      stray indented line\n\n   term A\n      def A\n'),
    ('sx_directives', 'glossary_comment_does_not_split_multi_term', '.. glossary::\n\n   term A\n   .. a comment\n   term B\n      shared def\n'),
    ('sx_directives', 'glossary_comment_after_definition_warns', '.. glossary::\n\n   term A\n      def A\n   .. comment\n   term B\n      def B\n'),
    ('sx_directives', 'glossary_definition_dedents_by_its_first_line', '.. glossary::\n\n   term A\n         deep def\n      shallow\n'),
    # ... and `line[indent_len:]` (`:501`) slices CHARACTERS, not bytes:
    # the first case's offset falls inside a two-byte 'e-acute' and the
    # second keeps one character too many under a byte-count slice.
    ('sx_directives', 'glossary_definition_dedent_splits_no_multibyte_char', '.. glossary::\n\n   term A\n      deep\n     éx\n'),
    ('sx_directives', 'glossary_definition_dedent_counts_characters', '.. glossary::\n\n   term A\n       deep\n     ébcdef\n'),
    ('sx_roles', 'pep_role', 'See :pep:`8` for style.\n'),
    ('sx_roles', 'pep_role_anchor', 'See :pep:`8#imports` here.\n'),
    ('sx_roles', 'pep_role_explicit', 'See :pep:`the style guide <8>` here.\n'),
    ('sx_roles', 'rfc_role', 'See :rfc:`2324` for details.\n'),
    ('sx_roles', 'rfc_role_section', 'See :rfc:`2324#section-5.1` here.\n'),
    ('sx_roles', 'cve_role', 'See :cve:`2020-10735` here.\n'),
    ('sx_roles', 'cwe_role', 'See :cwe:`787` here.\n'),
    ('sx_directives', 'code_block_emphasize_invalid', '.. code-block:: python\n   :emphasize-lines: 5-3\n\n   x = 1\n'),
    ('sx_directives', 'code_block_emphasize_open_range', '.. code-block:: python\n   :emphasize-lines: 2-\n\n   a\n   b\n   c\n'),
    ('sx_directives', 'code_block_emphasize_out_of_range', '.. code-block:: python\n   :emphasize-lines: 1,99\n\n   a\n   b\n'),
    ('sx_directives', 'toctree_bare_angle_entry', '.. toctree::\n\n   <foo>\n'),
    # ----- wave-4 task 9: std-domain object directives -----
    # `describe`/`object` are registered with the BASE ObjectDescription
    # (sphinx/directives/__init__.py:375-377), whose handle_signature raises
    # and whose add_target_and_index is `pass`: desc anatomy but no ids, no
    # index entries, no std objects.
    ('sx_std', 'describe_plain', '.. describe:: widget\n\n   A generic described object.\n'),
    ('sx_std', 'describe_no_content', '.. describe:: widget\n'),
    ('sx_std', 'object_plain', '.. object:: thing\n\n   Body of the object.\n'),
    ('sx_std', 'envvar_plain', '.. envvar:: HOME_A\n\n   Home directory variable.\n'),
    ('sx_std', 'envvar_no_index', '.. envvar:: HOME_B\n   :no-index:\n\n   Not registered.\n'),
    ('sx_std', 'confval_plain', '.. confval:: my_setting\n\n   A config value.\n'),
    ('sx_std', 'confval_typed', '.. confval:: my_setting\n   :type: ``str``\n   :default: ``\'x\'``\n\n   A config value.\n'),
    ('sx_std', 'confval_type_only', '.. confval:: other_setting\n   :type: text with *emphasis*\n'),
    ('sx_std', 'option_no_program', '.. option:: --global-opt\n\n   A global (unscoped) option.\n'),
    ('sx_std', 'option_with_program', '.. program:: myprog\n\n.. option:: --verbose\n\n   Enables verbose output.\n'),
    ('sx_std', 'program_none_pop', '.. program:: myprog\n\n.. option:: --scoped\n\n.. program:: None\n\n.. option:: --unscoped\n'),
    ('sx_std', 'program_whitespace_name', '.. program:: my prog\n\n.. option:: --opt\n'),
    ('sx_std', 'option_malformed', '.. option:: =bad\n\n   Body.\n'),
    ('sx_std', 'option_multiple_names', '.. option:: -f, --file\n\n   Two spellings.\n'),
    ('sx_std', 'option_with_args', '.. option:: --output=FILE\n\n   Writes to FILE.\n'),
    ('sx_std', 'option_positional_arg', '.. option:: filename\n\n   A positional argument.\n'),
    ('sx_std', 'option_bracketed_value', '.. option:: --color[=WHEN]\n'),
    ('sx_std', 'option_multi_signature', '.. option:: --one\n            --two\n\n   Two signatures.\n'),
    ('sx_std', 'confval_no_typesetting', '.. confval:: quiet_setting\n   :no-typesetting:\n\n   Body.\n'),
    ('sx_std', 'describe_no_typesetting', '.. describe:: widget\n   :no-typesetting:\n\n   Body.\n'),
    ('sx_std', 'cmdoption_alias', '.. cmdoption:: --legacy\n\n   The old directive name.\n'),
    ('sx_std', 'option_duplicate_signature', '.. option:: --dup\n            --dup\n\n   Same name twice.\n'),
    ('sx_std', 'envvar_deprecated_noindex', '.. envvar:: HOME_C\n   :noindex:\n\n   Old spelling of the flag.\n'),
    ('sx_std', 'default_domain', '.. default-domain:: py\n\nText after the default-domain.\n'),
    ('sx_roles', 'envvar_role', 'See :envvar:`HOME_A` for details.\n'),
    ('sx_roles', 'envvar_role_explicit_title', 'See :envvar:`the home dir <HOME_A>` here.\n'),
    ('sx_roles', 'option_role', 'Use :option:`--verbose` now.\n'),
    ('sx_roles', 'option_role_in_program_scope', '.. program:: myprog\n\nUse :option:`--verbose` now.\n'),
    ('sx_roles', 'confval_role', 'See :confval:`my_setting` here.\n'),
    # panel fix round A: the BASE `XRefRole.process_link` collapses every
    # whitespace run in the target (`roles.py:165`, `ws_re.sub(' ', target)`),
    # so every role that does not override it without calling super does too.
    ('sx_roles', 'xref_target_whitespace_collapsed', 'See :term:`foo  bar` and :doc:`some  page` and :envvar:`FOO  BAR`.\n'),
    ('sx_roles', 'xref_target_wrapped_across_lines', 'See :term:`foo\nbar` here.\n'),
    # ... and the two std roles whose overrides skip super keep the run.
    ('sx_roles', 'xref_target_no_collapse_token_option', 'See :token:`a  b` and :option:`-x  y`.\n'),
    # panel fix round C: `ws_re` is Python's `\s` == `str.isspace`, which
    # admits \x1c-\x1f; \x1f is the one `splitlines` does not eat first.
    ('sx_roles', 'xref_target_python_whitespace_collapsed', 'See :doc:`a\x1fb` and :term:`x\x1fy` here.\n'),
    # ... an explicit title's target is taken VERBATIM between the brackets
    # (`explicit_title_re`), so the padding survives every role's
    # `process_link` — collapsed, never stripped; the title loses its
    # trailing `\s*`.
    ('sx_roles', 'xref_explicit_target_padding_kept', 'See :term:`x < foo   bar >` and :doc:`t < a  b >` and :any:`x < p  q >` and :ref:`r < l >` here.\n'),
    # ... `:ref:`/`:numref:` are `lowercase=True` XRefRoles and nothing
    # more: `target.lower()` then `ws_re.sub`, NOT docutils'
    # `fully_normalize_name` (which would strip the padding as well).
    ('sx_roles', 'xref_ref_target_lowercased_but_not_stripped', 'See :ref:`r < L abc >` and :numref:`n < X  y >` here.\n'),
    # ... and a padded py target keeps its `()` through
    # `update_title_and_target` (the target does not END with them).
    ('sx_roles', 'xref_explicit_target_padding_kept_py', 'See :py:func:`x < f() >` and :func:`y\x1f<g>` here.\n'),
    # ... `:eq:` is the math domain's, registered domainless like `:any:`
    # (`app.add_role('eq', MathReferenceRole(warn_dangling=True))`):
    # refdomain="math", classes "xref eq", refwarn=1.
    ('sx_roles', 'eq_role_is_the_math_domains', 'See :eq:`euler` and :eq:`the one <euler>` and :eq:`a  b` here.\n'),
    # panel fix round D: the std-domain NAME sites run the same `ws_re`
    # (`ws_re.sub(' ', sig)` for envvar/confval, `ws_re.sub('-', …)` for
    # program), so \x1f collapses in the index entry, `fullname`/toc name
    # and the option's program scope.
    ('sx_std', 'envvar_python_whitespace_name', '.. envvar:: FOO\x1fBAR\n\n   Body.\n'),
    ('sx_std', 'confval_python_whitespace_name', '.. confval:: FOO\x1fBAR\n\n   Body.\n'),
    ('sx_std', 'program_python_whitespace_name', '.. program:: git\x1fadd\n\n.. option:: -x\n\n   Body.\n'),
    # ... and on the docutils side a label NAME is `' '.join(name.split())`,
    # Python's `str.split()`: `.. _a\x1fb:` is the label `a b`, which both
    # spellings of the `:ref:` reach. Each bare target is followed by a
    # comment so `PropagateTargets` has nothing to donate to.
    ('sx_roles', 'ref_label_python_whitespace_name', 'See :ref:`a\x1fb` and :ref:`A <a b>` here.\n\n.. _a\x1fb:\n.. _ a b :\n'),
    # ... `.. _ pad  lbl :` (space after `_`) is a COMMENT under docutils'
    # `\.\.[ ]+_(?![ ]|$)`, so beside the real label there is no
    # `Duplicate explicit target name` message and no second name.
    ('sx_roles', 'target_leading_space_is_a_comment', 'See :ref:`P <pad lbl>` here.\n\n.. _pad  lbl:\n.. _ pad  lbl :\n'),
    # ----- wave-4.5 task 8: std-desc doc fields (T7 fix round 1) -----
    # DocFieldTransformer runs for EVERY object description; std kinds use
    # the empty typemap, so every field takes the unknown branch (renamed,
    # body untouched).
    ('sx_std', 'envvar_param_field', '.. envvar:: SIMPLE\n\n   :param x: thing\n'),
    ('sx_std', 'envvar_meta_private_field', '.. envvar:: METAV\n\n   :meta private:\n'),
    # T7 re-review quirk: markup in the field name duplicates as raw text +
    # inline children inside the renamed field_name ("Param em x" AND the
    # <emphasis> pair).
    ('sx_std', 'envvar_param_markup_field_name', '.. envvar:: EMPH\n\n   :param *em* x: body\n'),
    # A system_message inside a field BODY passes through the transform
    # untouched. (The one-child system_message as a field_list CHILD crashes
    # real sphinx — EXCLUDED sx_std.confval_bad_type_markup — and a
    # two-child one is not expressible through parseable rst: block-level
    # errors land inside field_body, as here.)
    ('sx_std', 'envvar_field_body_system_message', '.. envvar:: SM\n\n   :param x: text\n     bad\n       indent\n'),
    # ----- round E: the remaining Python-`str.split()` sites -----
    # `option_desc_re = r'((?:/|--|-|\+)?[^\s=]+)(=?\s*.*)'` — Python `\s`,
    # so \x1f ENDS the option name and `y` becomes its argument.
    ('sx_std', 'option_name_python_whitespace', '.. program:: git\n\n.. option:: -x\x1fy\n\n   Body.\n'),
    # `field_name.astext().split(None, maxsplit=1)` (docfields.py:384-389)
    # and `fieldarg.rsplit(None, 1)` (:448-455) split the same way.
    ('sx_std', 'envvar_field_name_python_whitespace', '.. envvar:: WS\n\n   :param\x1fx: thing\n'),
    # `Element.starttag` renders a list item as `'%s' % (v,)` — the tuple's
    # `repr`, which escapes every non-`str.isprintable()` character.
    ('sx_directives', 'index_entry_repr_escapes_control_char', '.. index:: single: a\x1fb\n'),
    ('sx_directives', 'index_entry_repr_escapes_nbsp', '.. index:: single: a\xa0b\n'),
    ('sx_directives', 'index_entry_repr_escapes_del', '.. index:: single: a\x7fb\n'),
    ('sx_directives', 'glossary_index_entry_repr_escapes_control_char', '.. glossary::\n\n   term\x1fone\n      definition\n'),
    # ----- round F: the glossary term is NOT rstripped -----
    # `split_term_classifiers` (domains/std/__init__.py:366-372) splits the
    # line on ` +: +` and takes `parts[0]` VERBATIM — unlike docutils'
    # `Text.term`, which rstrips it — so whitespace before the delimiter
    # stays in the <term>, its index entry and the registered term; the
    # first classifier (`parts[1]`) is verbatim too, and only the first one
    # is used.
    ('sx_directives', 'glossary_term_nbsp_before_classifier_kept', '.. glossary::\n\n   term\xa0 : cls\n      def\n'),
    ('sx_directives', 'glossary_term_us_before_classifier_kept', '.. glossary::\n\n   term\x1f : cls\n      def\n'),
    ('sx_directives', 'glossary_wide_classifier_delimiter', '.. glossary::\n\n   term  :  cls\n      def\n'),
    ('sx_directives', 'glossary_classifier_leading_nbsp_kept', '.. glossary::\n\n   term : \xa0cls\n      def\n'),
    ('sx_directives', 'glossary_second_classifier_ignored_first_kept', '.. glossary::\n\n   term : a : b\n      def\n'),
    # round F: `process_index_entry` (util/nodes.py) `strip()`s the entry and
    # every comma value and `lstrip()`s after a leading `!` — Python's set, so
    # `\x1f` goes wherever a space would. `!` is recognised only at the very
    # start of an entry (the `single: !x` form keeps its `!`).
    ('sx_directives', 'index_bang_then_us_lstripped', '.. index:: !\x1fa\n'),
    ('sx_directives', 'index_single_leading_us_stripped', '.. index:: single: \x1fa\n'),
    ('sx_directives', 'index_single_bang_after_type_kept', '.. index:: single: !\x1fa\n'),
    ('sx_directives', 'index_comma_value_leading_us_stripped', '.. index:: a,\x1fb\n'),
    ('sx_directives', 'index_comma_bang_then_us_lstripped', '.. index:: a, !\x1fb\n'),
    ('sx_directives', 'index_pair_leading_us_stripped', '.. index:: pair: \x1fa; b\n'),
    ('sx_directives', 'index_value_trailing_us_before_comma_stripped', '.. index:: a\x1f, b\n'),
    # round F: `Cmdoption.handle_signature` `strip()`s every `, `-separated
    # synonym (Python's set) before `option_desc_re`; `parse_directive_arguments`'
    # `split(None, 0)` lstrips only the whole argument, so a \x1f opening the
    # SECOND synonym reaches that strip.
    ('sx_std', 'option_second_synonym_leading_us_stripped', '.. program:: git\n\n.. option:: -x, \x1f-y\n\n   Body.\n'),
    # round F: `parselinenos` — `begend = part.strip().split('-')` — strips each
    # comma part with Python's set BEFORE `int()` (which would reject a \x1f).
    ('sx_directives', 'code_block_emphasize_lines_leading_us_stripped', '.. code-block:: python\n   :emphasize-lines: \x1f1\n\n   x = 1\n'),
    ('sx_directives', 'code_block_emphasize_lines_part_trailing_us_stripped', '.. code-block:: python\n   :emphasize-lines: 1\x1f,2\n\n   x = 1\n   y = 2\n'),
    # `parse_directive_arguments` re-splits with `arg_text.split(None,
    # required + optional - 1)` when there are too many words — Python
    # whitespace both times, so \x1f ends the version argument.
    ('sx_directives', 'versionadded_argument_python_whitespace', '.. versionadded:: 1.0\x1fa b\n'),
    ('sx_directives', 'deprecated_argument_python_whitespace', '.. deprecated:: 2.0\x1fx y\n'),
    # ----- wave-4.5 task 8: py-domain object directives ([PY §1.6/1.7]) -----
    # Known-divergence signatures are in EXCLUDED above, each with its
    # reason; the module shapes the read's target transforms make were
    # excluded until wave 5a T10 and are appended at the end of CASES.
    ('py', 'function_plain_args', '.. py:function:: func(a, b)\n\n   Body.\n'),
    # round E: `:param type name:` splits with `rsplit(None, 1)` — Python
    # whitespace, so \x1f separates the type from the name.
    ('py', 'param_type_name_python_whitespace', '.. py:function:: f(x)\n\n   :param int\x1fx: the thing\n'),
    ('py', 'function_full_markers', '.. py:function:: mymod.func(a, b=1, *args, c: int = 2, **kwargs) -> str\n'),
    ('py', 'function_posonly', '.. py:function:: func(a, /, b, *, c)\n'),
    ('py', 'function_posonly_trailing', '.. py:function:: func(a, /)\n'),
    ('py', 'function_brackets_fallback', '.. py:function:: func(a[, b])\n'),
    ('py', 'function_default_str', ".. py:function:: func(name='x', items=[])\n"),
    ('py', 'function_no_arglist', '.. py:function:: func\n'),
    ('py', 'function_async', '.. py:function:: coro(x)\n   :async:\n'),
    ('py', 'function_module_option', '.. py:function:: f(x)\n   :module: optmod\n'),
    ('py', 'function_annotation_option', '.. py:function:: f(x)\n   :annotation: something extra\n'),
    ('py', 'function_bad_sig', '.. py:function:: not a signature!\n'),
    ('py', 'function_multi_sig', '.. py:function:: f(x)\n                  g(y)\n\n   Shared body.\n'),
    # round F: `get_signatures` `strip()`s each signature line (Python's set),
    # and `_filter_meta_fields` `strip()`s the field name before the `meta`
    # test — a \x1f opening either is gone.
    ('py', 'function_second_signature_leading_us_stripped', '.. py:function:: f()\n                  \x1fg()\n'),
    ('py', 'function_meta_field_leading_us_filtered', '.. py:function:: f()\n\n   :\x1fmeta private:\n'),
    ('py', 'module_deprecated', '.. py:module:: oldmod\n   :deprecated:\n'),
    ('py', 'module_noindex', '.. py:module:: quietmod\n   :no-index:\n'),
    ('py', 'module_noindexentry', '.. py:module:: halfmod\n   :no-index-entry:\n'),
    ('py', 'module_notypesetting_inert', '.. py:module:: ntmod\n   :no-typesetting:\n'),
    ('py', 'module_bad_option', '.. py:module:: badmod\n   :noindexentry:\n'),
    ('py', 'currentmodule_function', '.. py:currentmodule:: curmod\n\n.. py:function:: f(x)\n'),
    ('py', 'currentmodule_none_pops', '.. py:currentmodule:: curmod\n\n.. py:currentmodule:: None\n\n.. py:function:: f(x)\n'),
    ('py', 'class_with_bases', '.. py:class:: MyClass(Base1, Base2)\n\n   .. py:method:: meth(self, arg)\n\n      Body.\n'),
    ('py', 'method_options', '.. py:class:: C\n\n   .. py:method:: m1(x)\n      :classmethod:\n\n   .. py:method:: m2(x)\n      :staticmethod:\n\n   .. py:method:: m3(x)\n      :abstractmethod:\n      :async:\n      :final:\n'),
    ('py', 'classmethod_staticmethod_directives', '.. py:class:: C\n\n   .. py:classmethod:: cm(x)\n\n   .. py:staticmethod:: sm(x)\n'),
    ('py', 'attribute_typed', '.. py:class:: C\n\n   .. py:attribute:: attr\n      :type: int\n      :value: 42\n'),
    ('py', 'property_typed', '.. py:class:: C\n\n   .. py:property:: prop\n      :type: str\n      :abstractmethod:\n      :classmethod:\n'),
    ('py', 'data_typed', '.. py:data:: CONST\n   :type: dict[str, int]\n   :value: {}\n'),
    ('py', 'decorator_basic', '.. py:decorator:: mydeco\n'),
    ('py', 'decorator_with_args', '.. py:decorator:: mydeco(flag)\n'),
    ('py', 'decoratormethod_basic', '.. py:class:: C\n\n   .. py:decoratormethod:: dm\n'),
    ('py', 'type_alias_canonical', '.. py:type:: MyAlias\n   :canonical: list[int]\n'),
    ('py', 'exception_basic', '.. py:exception:: MyError\n'),
    ('py', 'nested_classes', '.. py:class:: Outer\n\n   .. py:class:: Inner\n\n      .. py:method:: m(x)\n'),
    ('py', 'method_class_prefix_given', '.. py:class:: C\n\n   .. py:method:: C.meth(x)\n'),
    ('py', 'method_other_prefix', '.. py:class:: C\n\n   .. py:method:: D.meth(x)\n'),
    ('py', 'function_fields', '.. py:function:: f(a, b)\n\n   :param int a: first\n   :param b: second\n   :type b: str\n   :returns: something\n   :rtype: bool\n   :raises ValueError: when bad\n'),
    ('py', 'function_meta_field', '.. py:function:: f()\n\n   :meta private:\n'),
    ('py', 'noindex_function', '.. py:function:: hidden()\n   :no-index:\n'),
    ('py', 'old_noindex_spelling', '.. py:function:: hidden()\n   :noindex:\n'),
    ('py', 'noindexentry_function', '.. py:function:: quiet()\n   :no-index-entry:\n'),
    ('py', 'nocontentsentry_function', '.. py:function:: quiet2()\n   :no-contents-entry:\n'),
    ('py', 'notypesetting_function', '.. py:function:: invisible()\n   :no-typesetting:\n'),
    ('py', 'canonical_function', '.. py:function:: new_name()\n   :canonical: old.name\n'),
    ('py', 'duplicate_functions', '.. py:function:: dup()\n\n.. py:function:: dup()\n'),
    # tp-list/arglist warning spellings (T6 row 13): the WARNING bytes live
    # in the logger (pinned by src/rst/block.rs arglist_and_tp_list_error_
    # paths_warn); the fixture pins the fallback TREE shape for exactly the
    # three probed spellings — other tp failures render exception text this
    # crate does not reproduce byte-for-byte.
    ('py', 'arglist_duplicate_param', '.. py:function:: f(a, a)\n'),
    ('py', 'tp_list_variadic_bound', '.. py:function:: f[*Ts: int](x)\n'),
    ('py', 'tp_list_tokenerror', '.. py:function:: f[(T](x)\n'),
    # read-phase xref roles ([PY §3.1]; @ on BOTH deco titles, T6 ledger 1)
    ('py', 'roles_basic', 'See :py:func:`target` and :py:func:`target()` and :py:func:`custom <target>`.\n'),
    ('py', 'roles_tilde_dot', 'See :py:meth:`~pkg.Cls.meth` and :py:meth:`.Cls.meth` and :py:mod:`pkg`.\n'),
    ('py', 'role_deco_implicit_and_explicit', 'See :py:deco:`mydeco` and :py:deco:`custom <mydeco>`.\n'),
    ('py', 'role_lstrip_edges', 'See :py:func:`..target` and :py:func:`~~pkg.f` and :py:class:`custom <.Cls>`.\n'),
    ('py', 'role_in_currentmodule_scope', '.. py:currentmodule:: rmod\n\nSee :py:func:`local` here.\n'),
    ('py', 'role_in_class_scope', '.. py:class:: C\n\n   See :py:meth:`m` here.\n'),
    # An unqualified role name resolves against `primary_domain` (py) first,
    # and `type` is a py role with no std counterpart.
    ('py', 'role_type_unqualified', '.. py:type:: MyAlias\n\nA :type:`MyAlias` here.\n'),
    # `after_content` ASSIGNS `modules.pop()`, so a `:module:` option with no
    # enclosing module scope leaves `py:module` present holding None — which
    # `AnyXRefRole`'s ref_context copy renders as the "True" sentinel.
    ('py', 'any_after_module_option', '.. py:function:: f()\n   :module: mymod\n\n   Body.\n\nAfter :any:`x`.\n'),
    # `.. py:currentmodule:: None` pops the key instead, so nothing is stamped.
    ('py', 'any_after_currentmodule_none', '.. py:currentmodule:: m\n\n.. py:currentmodule:: None\n\nAfter :any:`x`.\n'),
    # ----- wave-4.5 task 8: signature/annotation parsing shapes ([PY §2]) -----
    # Default configuration; the annotation grammar, arglist channels and
    # PEP-695 type parameter lists.
    ('pysig', 'union_pipe', '.. py:function:: f(x: int | None) -> int | str\n'),
    ('pysig', 'optional_union_rewrite', '.. py:function:: f(x: Optional[int], y: Union[int, str])\n'),
    ('pysig', 'subscript_generics', '.. py:function:: f(x: list[str], y: dict[str, int]) -> list[str]\n'),
    ('pysig', 'tilde_annotation', '.. py:function:: f(x: ~mymod.MyClass)\n'),
    ('pysig', 'dot_annotation_refspecific', '.. py:function:: f(x: .MyClass)\n'),
    ('pysig', 'string_annotation_literal', ".. py:function:: f(x: 'MyClass')\n"),
    ('pysig', 'typing_prefix_and_none', '.. py:function:: f(x: typing.Any, y: None)\n'),
    ('pysig', 'tuple_ellipsis', '.. py:function:: f(x: tuple[int, ...])\n'),
    ('pysig', 'literal_annotation_default_conf', ".. py:function:: f(x: Literal['a', 'b'] = 'a')\n"),
    ('pysig', 'typeparams_full', '.. py:class:: C[T, *Ts, **P]\n'),
    ('pysig', 'typeparams_constraint', '.. py:function:: f[T: (int, str)](x: T) -> T\n'),
    ('pysig', 'typeparams_default', '.. py:function:: f[T = int](x)\n'),
    ('pysig', 'pseudo_default_eq_shape', '.. py:function:: f(a[, b=1])\n'),
    ('pysig', 'pseudo_bracket_imbalance', '.. py:function:: f(a[, b)\n'),
    ('pysig', 'varargs_then_keyword', '.. py:function:: f(*args, k=1)\n'),
    ('pysig', 'negative_none_defaults', '.. py:function:: f(x=-1, y=None)\n'),
    ('pysig', 'annotated_default_spacing', '.. py:function:: f(x: int = 2, y=3)\n'),
    ('pysig', 'backslash_in_arglist_default', '.. py:function:: f(a\\, b)\n'),
    # ----- panel fix round A: exec-mode annotations, numeric source -----
    # ----- recovery order, and BoolOp defaults -----
    # PEP 646. `_parse_annotation` parses in EXEC mode, so `*Ts` is a legal
    # `Expr(Starred(...))` statement; CPython's `star_annotation` production
    # makes `*args` the only parameter slot that can carry one.
    ('pysig', 'star_annotation_pep646', '.. py:function:: f(*args: *Ts)\n'),
    ('pysig', 'star_annotation_bracketed_unpack', '.. py:function:: f(*args: *tuple[int, ...])\n'),
    ('pysig', 'star_annotation_neighbours', '.. py:function:: f(a, *args: *Ts, b)\n'),
    ('pysig', 'star_annotation_retann', '.. py:function:: f() -> *Ts\n'),
    # `visit_Constant` recovers numeric source text by AST position, so a
    # call's callee keeps its own spellings even when the arguments carry
    # numbers too.
    ('pysig', 'chained_call_numeric_default', '.. py:function:: f(x=a(0x10).b(16))\n'),
    ('pysig', 'called_call_numeric_default', '.. py:function:: f(x=g(0xFF)(255))\n'),
    ('pysig', 'octal_chain_numeric_default', '.. py:function:: f(x=P(0o755).mask(0o022))\n'),
    # `sphinx.pycode.ast` has a first-class `visit_BoolOp`, so `and`/`or`
    # defaults take the AST path (separators keep their `abbreviation`).
    # `_parse_annotation`'s walk has no BoolOp branch, so the same operator
    # in an ANNOTATION still falls back to one whole-text xref.
    ('pysig', 'boolop_default_keyword_only', '.. py:function:: f(a, *, x=A or B)\n'),
    ('pysig', 'boolop_default_positional_only', '.. py:function:: f(a=A and B, /)\n'),
    ('pysig', 'boolop_default_mixed_chain', '.. py:function:: f(x=a and b or c)\n'),
    ('pysig', 'boolop_annotation_falls_back', '.. py:function:: f(x: a or b)\n'),
    # PEP 695 empty bound: `_parse_annotation('')` is the empty node list,
    # so `if not annotation: continue` drops the whole type parameter.
    ('pysig', 'empty_type_param_bound', '.. py:function:: f[T:](x)\n'),
    ('pysig', 'empty_type_param_bound_default', '.. py:function:: f[T: = int](x)\n'),
    ('pysig', 'empty_type_param_bound_sibling', '.. py:function:: f[T:, U](x)\n'),
    # ----- wave-4.5 task 8: signature-config family ([SIG] A/B/C/D/E + -----
    # ----- U/L/F-U/P matrices as per-case confoverrides) -----
    ('pyconf', 'wrap_equal_no_flip', '.. py:function:: foo(aaaa)\n', {'maximum_signature_line_length': 9}),
    ('pyconf', 'wrap_over_flips', '.. py:function:: foo(aaaa)\n', {'maximum_signature_line_length': 8}),
    ('pyconf', 'wrap_retann_counts', '.. py:function:: foo(a) -> int\n', {'maximum_signature_line_length': 12}),
    ('pyconf', 'wrap_retann_equal_no_flip', '.. py:function:: foo(a) -> int\n', {'maximum_signature_line_length': 13}),
    ('pyconf', 'wrap_prefix_counts', '.. py:function:: Klass.foo(a)\n', {'maximum_signature_line_length': 11}),
    ('pyconf', 'wrap_whitespace_stripped', '.. py:function::    foo(aaaa)   \n', {'maximum_signature_line_length': 9}),
    ('pyconf', 'wrap_tp_span_subtracted', '.. py:function:: foo[T](aaaa)\n', {'maximum_signature_line_length': 10}),
    ('pyconf', 'wrap_both_flip', '.. py:function:: foo[T](aaaa)\n', {'maximum_signature_line_length': 7}),
    ('pyconf', 'wrap_neither_flips', '.. py:function:: foo[T](aaaa)\n', {'maximum_signature_line_length': 11}),
    ('pyconf', 'wrap_python_key_wins_high', '.. py:function:: foo(aaaa)\n', {'python_maximum_signature_line_length': 1000, 'maximum_signature_line_length': 1}),
    ('pyconf', 'wrap_python_key_wins_low', '.. py:function:: foo(aaaa)\n', {'python_maximum_signature_line_length': 1, 'maximum_signature_line_length': 1000}),
    ('pyconf', 'wrap_global_fallback', '.. py:function:: foo(aaaa)\n', {'maximum_signature_line_length': 1}),
    ('pyconf', 'wrap_falsy_zero_fallthrough', '.. py:function:: foo(aaaa)\n', {'python_maximum_signature_line_length': 0, 'maximum_signature_line_length': 1}),
    ('pyconf', 'wrap_defaults_never_flip', '.. py:function:: foo(aaaa)\n'),
    ('pyconf', 'single_line_parameter_list_option', '.. py:function:: foo[T](aaaa)\n   :single-line-parameter-list:\n', {'maximum_signature_line_length': 1}),
    ('pyconf', 'single_line_type_parameter_list_option', '.. py:function:: foo[T](aaaa)\n   :single-line-type-parameter-list:\n', {'maximum_signature_line_length': 1}),
    ('pyconf', 'trailing_comma_attr_both_lists', '.. py:function:: foo[T](aaaa)\n', {'maximum_signature_line_length': 1}),
    ('pyconf', 'trailing_comma_off', '.. py:function:: foo[T](aaaa)\n', {'maximum_signature_line_length': 1, 'python_trailing_comma_in_multi_line_signatures': False}),
    ('pyconf', 'annotation_qualified_default', '.. py:function:: f(x: pkg.Cls) -> pkg.Cls\n'),
    ('pyconf', 'unqualified_type_names', '.. py:function:: f(x: pkg.Cls) -> pkg.Cls\n', {'python_use_unqualified_type_names': True}),
    ('pyconf', 'short_literal_types', ".. py:function:: f(x: Literal['a', 'b'] = 'a')\n", {'python_display_short_literal_types': True}),
    ('pyconf', 'field_unqualified_type_names', '.. py:function:: f(x)\n\n   :param x: thing\n   :type x: pkg.Cls\n', {'python_use_unqualified_type_names': True}),
    # T2 ledger closure: the add_function_parentheses seam pinned at the
    # full parse_rst level (BlockParser -> inline roles), not just in the
    # role unit tests.
    ('pyconf', 'func_role_parens_off', 'Call :py:func:`mymod.myfunc` now.\n', {'add_function_parentheses': False}),
    ('pyconf', 'func_role_written_parens_removed', 'Call :py:func:`mymod.myfunc()` now.\n', {'add_function_parentheses': False}),
    ('pyconf', 'index_entry_parens_invariant', '.. py:function:: myfunc(x)\n\n   Body.\n', {'add_function_parentheses': False}),
    ('pyconf', 'toc_show_parents_hide', '.. py:class:: C\n\n   .. py:method:: m(x)\n', {'toc_object_entries_show_parents': 'hide'}),
    ('pyconf', 'toc_show_parents_all', '.. py:class:: C\n\n   .. py:method:: m(x)\n', {'toc_object_entries_show_parents': 'all'}),
    ('pyconf', 'toc_object_entries_off', '.. py:function:: f(x)\n', {'toc_object_entries': False}),
    # The `finally` in `ObjectDescription.run` gates `_toc_parts`/`_toc_name`
    # for EVERY object description, std kinds included.
    ('pyconf', 'toc_object_entries_off_confval', '.. confval:: myopt\n', {'toc_object_entries': False}),
    ('pyconf', 'toc_object_entries_on_confval', '.. confval:: myopt\n'),
    ('pyconf', 'toc_object_entries_off_envvar', '.. envvar:: MYVAR\n', {'toc_object_entries': False}),
    ('pyconf', 'add_module_names_off', '.. py:function:: f(x)\n   :module: optmod\n', {'add_module_names': False}),
    ('pyconf', 'strip_signature_backslash_on', '.. py:function:: f(a\\, b)\n', {'strip_signature_backslash': True}),
    # ----- wave 5a T10: the module shapes the read's target transforms
    # make, re-admitted from EXCLUDED now that the read runs them: the
    # module target's id moves to the node after it (PropagateTargets,
    # 260), through a following module target, which the index nodes
    # were moved past first (ReorderConsecutiveTargetAndIndexNodes, 220)
    # ([PY §1.6], [PY §5]) -----
    ('py', 'module_basic', '.. py:module:: mymod\n   :synopsis: A module.\n   :platform: Unix\n\n.. py:function:: f(x)\n\n   Body.\n'),
    ('py', 'module_content_and_sections', '.. py:module:: secmod\n\n   Module body content.\n'),
    ('py', 'duplicate_modules', '.. py:module:: dupmod\n\n.. py:module:: dupmod\n'),
    # ----- wave 5a T13a: a figure's image, stamped by the ImageCollector
    # (880) now that the read runs it; `:name:` lands on the figure
    # (Sphinx's Figure override, `sphinx/directives/patches.py`) -----
    ('sx_image', 'figure_name', '.. figure:: pic.png\n   :name: myfig\n\n   Caption.\n'),
    # ----- wave 5a T16b: the smart-quotes family. Read here with smart
    # quotes off, as every case is; tools/gen_smartquotes_fixture.py
    # --variant reads the corpus again with them on. The first 22 are the
    # research report's proposed cases, verbatim ([SQ] §6.2), the next 7
    # its blocked cases whose blockers have landed (§6.4): the Sphinx
    # `code` role (T7), FilterSystemMessages (T9b), AutoNumbering (T12),
    # Substitutions and Footnotes (T11), version-change content (T16a).
    # The last pins the Text docutils keeps for a run of escaped whitespace
    # between inline elements, which is context for the quote after it.
    # -----
    ('sx_smartquotes', 'basic_quotes', '"quoted" and \'single\' and it\'s and 80\'s and the \'80s.\n'),
    ('sx_smartquotes', 'dashes_ellipsis', "En -- dash, em --- dash, four ---- and five ----- dashes, ellipsis... and . . . spaced and .... four.\n"),
    ('sx_smartquotes', 'nested_and_adjacent_quotes', "\"Nested 'inner' quotes\" and 'nested \"inner\" quotes' and \"'Adjacent' words\" and '\"adjacent\" too'.\n"),
    ('sx_smartquotes', 'context_punctuation', "He said, \"Hi.\" She said, 'Hi.' Before:\"x\" (\"p\") ['b'] {\"c\"} <\"d\"> -\"e\"- --\"f\"-- ---'g'--- \"h\", \"i\"; \"j\"! \"k\"? \" spaced \"\n"),
    ('sx_smartquotes', 'apostrophes_decades', "The '90s, the 1990's, '20s, 'til, 'tis, Hallowe'en, rock'n'roll, 5'10\", O'Neil, dogs' bones.\n"),
    ('sx_smartquotes', 'inline_markup_adjacency', 'A *"emph"* and "*emph*" and **"strong"** and "**strong**".\n\nword*"emph"* and *emph*"after" and ``"literal"`` and "``literal``".\n\nx ``lit`` "after literal" and x ``lit``"after literal" and *emph*\'s.\n'),
    ('sx_smartquotes', 'backslash_escapes', r'''\"escaped double\" and \'escaped single\' and it\'s.

Escaped dashes \-\- and \-- and ellipsis \.\.\. and \... done.

Backslash then quote \\"x" and escaped space x\ "y" and '\a'.

Escaped letter "\a" and \`backtick\` done.
'''),
    ('sx_smartquotes', 'escaped_whitespace_context', 'a\\ "b" and "\\ c" and x\\\n"y" end\n'),
    ('sx_smartquotes', 'escaped_quote_context', 'Escaped-quote context \\""x" and \\\'\'y\' and x\\"-- z.\n'),
    ('sx_smartquotes', 'title_with_escapes', '\\"Title\\" -- \\-\\-\n==================\n\nBody.\n'),
    ('sx_smartquotes', 'literal_entities', "Entities &#34; &#39; &#46; &#45; &#96; &#92; &quot; stay?\n"),
    ('sx_smartquotes', 'docutils_roles', ':emphasis:`"e"` :strong:`\\"s\\"` :title-reference:`"t"` :sup:`"u"` :sub:`"d"` :emphasis:`\\"E\\"`\n'),
    ('sx_smartquotes', 'xref_explicit_titles', ':ref:`"T" -- x <nolabel>` :doc:`"D" <nodoc>` :ref:`\\"T\\" <nolabel>` :term:`"term" -- t` :ref:`a\\\\\'b <nolabel>`\n'),
    ('sx_smartquotes', 'xref_in_title_double_pass', 'Title :ref:`a\\\\\'b <nolabel>` x\n------------------------------\n'),
    ('sx_smartquotes', 'block_elements', '''"Title" -- here
===============

.. rubric:: "Rubric" -- r

.. topic:: "Topic" title

   "Topic" body.

.. sidebar:: "Side" title
   :subtitle: "Sub" title

   "Side" body.

.. admonition:: "Admonition" title

   "Admonition" body...

.. note:: "Note" -- body...

Term "one"
   Definition "one".

Term : "classifier" : 'c2'
   Definition.

:Field "name": Field "body".

| Line "one" ends
| "Line" two

   "Quote" body.

   -- "Attribution"
'''),
    ('sx_smartquotes', 'skipped_blocks', '''::

   "literal block" -- x...

.. parsed-literal::

   "parsed" *"literal"* :ref:`"T" <nolabel>`

.. code-block:: python

   x = "code"

.. math::

   "math"

.. comment "comment" -- x
'''),
    ('sx_smartquotes', 'option_list', '--opt=value      Desc "one" -- x.\n-x arg           Desc \'two\'.\n--long=<"q">     Desc it\'s.\n--a, --b         Two --options.\n'),
    ('sx_smartquotes', 'standalone_uri_and_email', "See https://example.org/a--b/c---d/e...f and user--x@example.org and https://example.org/it's.\n"),
    ('sx_smartquotes', 'inline_target', 'An _`"inline" target` and `"phrase" <https://example.org/p--q>`_ here.\n'),
    ('sx_smartquotes', 'language_classes', '''.. rst-class:: language-de

"Deutsch" und 'einfach'.

.. rst-class:: language-fr

"Français" et 'simple'.

.. rst-class:: language-xx

"Unknown" it's -- y... the '80s.

.. rst-class:: language-xx

"Unknown" again.

.. container:: language-ja

   "Japanese" 'x'.

"English" again.
'''),
    ('sx_smartquotes', 'py_docfields', '''.. py:function:: f(x="a", y='b') -> "R"

   Function "body" -- text.

   :param x: The "x" -- param
   :type x: str
   :param str y: The 'y'
   :returns: "ret" value
   :rtype: int
   :raises ValueError: if "bad"
'''),
    ('sx_smartquotes', 'deprecated_seealso_glossary', '''.. deprecated:: 2.0 "Deprecated" -- now

.. seealso:: "See" this.

.. glossary::

   "Term" -- x
      Def "x".
'''),
    ('sx_smartquotes', 'skipped_inline_nodes', 'A :literal:`"lit"` and :math:`"m"` and `"title ref"` and :code:`"code"`.\n'),
    ('sx_smartquotes', 'tables', '''+-----------+-----------+
| "grid"    | 'cell'    |
+===========+===========+
| it's      | a -- b    |
+-----------+-----------+

.. list-table:: "List" table

   * - "a"
     - 'b'
'''),
    ('sx_smartquotes', 'system_message_paragraphs', '.. bogus:: x\n\nText *unclosed "q".\n'),
    ('sx_smartquotes', 'substitution_definition_unreferenced', '.. |x| replace:: "plain" -- x\n.. |y| replace:: :ref:`"T" -- t <nolabel>` and "plain"\n'),
    ('sx_smartquotes', 'versionmodified_cross_paragraph', '.. versionadded:: 1.0\n   First paragraph ends here\n\n   "Second" paragraph.\n'),
    ('sx_smartquotes', 'substitution_in_context', 'Before |sub| after and |it|.\n\n.. |sub| replace:: "replaced" -- text\n.. |it| replace:: it\'s\n'),
    ('sx_smartquotes', 'footnote_context', 'Auto [#]_"quoted" and [1]_\'s.\n\n.. [#] Auto "footnote".\n.. [1] Numbered.\n'),
    ('sx_smartquotes', 'escaped_whitespace_between_inlines', '*a*\\ *"b"* and **c**\\ ``d``\\ "e" and *f*\\\n*"g"*\n'),
    # ===== sx_sphinx_roles (wave 5a T17a; roles/config report §6.1) =====
    # The role functions, the role directive and the reference-role split.
    ('sx_sphinx_roles', 'generic_docroles', ':command:`ls -l` :dfn:`term` :mailheader:`Content-Type` :makevar:`CFLAGS` :mimetype:`text/plain` :newsgroup:`comp.lang.python` :program:`sphinx-build` :regexp:`^a.*b$`\n'),
    ('sx_sphinx_roles', 'generic_docroles_escapes_case', ':command:`a\\*b \\`x\\``\n\n:program:`!prog` :dfn:`a <b>`\n\n:COMMAND:`upper` `suffix`:makevar:\n'),
    ('sx_sphinx_roles', 'kbd_compound', ':kbd:`Ctrl`\n\n:kbd:`Ctrl+C`\n\n:kbd:`Ctrl+Alt+Del`\n\n:kbd:`Ctrl-x Ctrl-f`\n'),
    ('sx_sphinx_roles', 'kbd_multiword', ':kbd:`Caps Lock`\n\n:kbd:`Ctrl+Page Up`\n\n:kbd:`Page Up+Ctrl`\n\n:kbd:`back  space`\n\n:kbd:`Num Lock+x`\n'),
    ('sx_sphinx_roles', 'kbd_separator_edges', ':kbd:`-`\n\n:kbd:`Ctrl+-`\n\n:kbd:`Ctrl++`\n\n:kbd:`Shift ^ A`\n\n:kbd:`a  b`\n\n:kbd:`M-x  M-y`\n\n:kbd:`a\\+b`\n'),
    ('sx_sphinx_roles', 'kbd_newline', ':kbd:`Ctrl\n+ Q`\n'),
    ('sx_sphinx_roles', 'guilabel_accelerators', ':guilabel:`&Cancel`\n\n:guilabel:`O&K`\n\n:guilabel:`Save && Exit`\n\n:guilabel:`A & B`\n\n:guilabel:`\\&Esc`\n\n:guilabel:`&&&Foo`\n\n:guilabel:`Plain`\n'),
    ('sx_sphinx_roles', 'menuselection', ':menuselection:`Start --> Programs`\n\n:menuselection:`&File --> &Open`\n\n:menuselection:`A-->B`\n\n:menuselection:`A --> B --> C`\n\n:menuselection:`A -> B`\n'),
    ('sx_sphinx_roles', 'samp_braces', ':samp:`print({x})`\n\n:samp:`a{b}c{d}e`\n\n:samp:`{}`\n\n:samp:`{a{b}c}`\n\n:samp:`a}b{c`\n\n:samp:`{unclosed`\n\n:samp:`plain`\n'),
    ('sx_sphinx_roles', 'samp_escapes_file', ':samp:`a\\\\{b\\\\}`\n\n:samp:`a\\{b\\}`\n\n:samp:`x\\\\\\\\y`\n\n:file:`/etc/{name}.conf`\n\n:file:`C:\\\\Users\\\\{user}`\n\n:SAMP:`Upper{X}`\n'),
    ('sx_sphinx_roles', 'abbr_explanations', ':abbr:`LIFO (last-in, first-out)`\n\n:abbr:`LIFO`\n\n:abbr:`LIFO ()`\n\n:abbr:`(only explanation)`\n\n:abbr:`A (b) (c)`\n\n:abbr:`X (multi\nline)`\n\n:abbr:`Y(z)`\n'),
    ('sx_sphinx_roles', 'manpage_no_url', ':manpage:`ls(1)`\n\n:manpage:`ls`\n\n:manpage:`ls.1`\n\n:manpage:`the ls page <ls(1)>`\n\n:manpage:`!ls(1)`\n\n:manpage:`git-commit(1posix)`\n\n:manpage:`a  b(8)`\n'),
    ('sx_sphinx_roles', 'manpage_url_page_section', ':manpage:`ls(1)`\n\n:manpage:`ls`\n\n:manpage:`the ls page <ls(1)>`\n\n:manpage:`!ls(1)`\n', {'manpages_url': 'https://man.example/{page}.{section}'}),
    ('sx_sphinx_roles', 'manpage_url_none_section', ':manpage:`ls(` :manpage:`ls()` :manpage:`ls.` :manpage:`a.b(3)` :manpage:`x(0)`\n', {'manpages_url': 'https://m/{page}/{section}/{path}'}),
    ('sx_sphinx_roles', 'index_role_forms', 'Para :index:`term` here.\n\n:index:`!main term`\n\n:index:`see <single: a; b>`\n\n:index:`pair <pair: x; y>`\n\n:index:`bad <bogus: x>`\n\n:index:`text <x>`\n'),
    ('sx_sphinx_roles', 'index_role_shorthand', ':index:`t <a, !b, , c>`\n\n:index:`!x`\n\n:index:`! spaced`\n\n:index:`see also <seealso: p; q>`\n\n:index:`d <double: m; n>`\n\n:index:`! <!z>`\n'),
    ('sx_sphinx_roles', 'index_role_id_not_registered', 'T\n=\n\n:index:`x`\n\nIndex 0\n-------\n\ntext\n'),
    ('sx_sphinx_roles', 'index_alias_unimplemented', ':I:`upper`\n\n:i:`alias`\n'),
    ('sx_sphinx_roles', 'pep_rfc_long_names', ':pep-reference:`8` and :PEP:`0` and :pep:`008` end.\n\n:rfc-reference:`2822` and :RFC:`0002822` and :RFC:`1` end.\n'),
    ('sx_sphinx_roles', 'pep_rfc_invalid_consumes_serial', ':pep:`abc`\n\n:rfc:`abc`\n\n:pep:`10000`\n\n:pep:`8#anchor`\n\n:pep-reference:`10000`\n'),
    ('sx_sphinx_roles', 'pep_rfc_edges', ':rfc:`1#section-` :rfc:`1#Section-2` :pep:`x < 8 >` :rfc:`2 #page-3`\n'),
    ('sx_sphinx_roles', 'code_role_sphinx', ':code:`x = 1`\n\n:code:`a\\*b`\n\n:code:`a\\\\b`\n'),
    ('sx_sphinx_roles', 'role_directive_code', '.. role:: python(code)\n   :language: python\n\n.. role:: plain(code)\n\n:python:`print(1)`\n\n:plain:`y`\n'),
    ('sx_sphinx_roles', 'role_directive_over_sphinx_roles', '.. role:: k(kbd)\n   :class: big\n\n.. role:: s(samp)\n\n.. role:: red\n\n.. role:: py3(code)\n   :language: python3\n   :class: x\n\n.. role:: g(guilabel)\n\n.. role:: m(menuselection)\n\n.. role:: d(download)\n\n.. role:: cmd(command)\n   :class: extra\n\n.. role:: ab(abbr)\n\n.. role:: mp(manpage)\n\n.. role:: idx(index)\n\n.. role:: p8(pep)\n\n:k:`Ctrl+C` :s:`a{b}` :red:`alert` :py3:`x=1` :g:`&OK` :m:`A --> B`\n\n:d:`f.txt` :cmd:`ls` :ab:`A (b)` :mp:`ls(1)` :idx:`entry` :p8:`8`\n'),
    ('sx_sphinx_roles', 'role_directive_over_reference_roles', '.. role:: f(py:func)\n\n.. role:: a(any)\n\n:f:`g` :a:`y`\n'),
    ('sx_sphinx_roles', 'unknown_domain_std_fallback', ':foo:ref:`lbl` :FOO:Doc:`index` :py:ref:`lbl` :js:doc:`index` :c:option:`-x`\n'),
    ('sx_sphinx_roles', 'disabled_xrefs', ':ref:`!label` :doc:`!page` :term:`!x` :any:`!y` :keyword:`!k` :numref:`!n`\n\n:option:`!-x` :envvar:`!HOME` :confval:`!c` :token:`!t`\n\n:py:func:`!f` :py:meth:`!m()` :func:`!g` :py:class:`!~a.B` :eq:`!e`\n'),
    ('sx_sphinx_roles', 'explicit_title_regex', ':doc:`a <b> <c>`\n\n:doc:`x \\<y>`\n\n:doc:`p\\ <q>`\n\n:manpage:`t <u(1)> <v(2)>`\n\n:download:`n <m <o>>`\n'),
    ('sx_sphinx_roles', 'non_reference_roles_ignore_titles', ':kbd:`a <b>`\n\n:guilabel:`x <y>`\n\n:samp:`x <{y}>`\n\n:abbr:`x <y> (z)`\n\n:program:`a\nb`\n'),
    ('sx_sphinx_roles', 'other_domain_xref_shapes', ':rst:dir:`code-block` :rst:role:`kbd` :math:numref:`e` :js:func:`f` :js:mod:`m` :c:func:`f` :cpp:func:`f`\n'),
    ('sx_sphinx_roles', 'unknown_roles', ':std:kbd:`x`\n\n:py:kbd:`x`\n\n:bogus:`x`\n\n:foo:bar:`x`\n'),
    ('sx_sphinx_roles', 'role_directive_errors', '.. role:: r(ref)\n   :class: special\n\n.. role:: x(bogus)\n\n:r:`lbl` :x:`w`\n'),
    # ===== sx_config (wave 5a T17a; roles/config report §6.1): the
    # read-side configuration keys T17a types and the directives that set
    # the same state; the rst_prolog/rst_epilog cases are T17b's =====
    ('sx_config', 'default_role_any', 'Text `x` and `a <b>` and `y`:literal:.\n', {'default_role': 'any'}),
    ('sx_config', 'default_role_obj_adapter', 'Text `x` and `a <b>` and `y`:literal:.\n', {'default_role': 'obj'}),
    ('sx_config', 'default_role_kbd', 'Text `Ctrl+x` and `a <b>` and `y`:literal:.\n', {'default_role': 'kbd'}),
    ('sx_config', 'default_role_guilabel', 'Text `x` and `a <b>` and `y`:literal:.\n', {'default_role': 'guilabel'}),
    ('sx_config', 'default_role_math', 'Text `x` and `a <b>` and `y`:literal:.\n', {'default_role': 'math'}),
    ('sx_config', 'default_role_code', 'Text `x` and `a <b>` and `y`:literal:.\n', {'default_role': 'code'}),
    ('sx_config', 'default_role_index', 'Text `x` and `a <b>` and `y`:literal:.\n', {'default_role': 'index'}),
    ('sx_config', 'default_role_pep_error', 'Text `x` and `a <b>` and `y`:literal:.\n', {'default_role': 'pep'}),
    ('sx_config', 'default_role_eq', 'Text `x` and `a <b>` and `y`:literal:.\n', {'default_role': 'eq'}),
    ('sx_config', 'default_role_nonexistent', 'Text `x` and `a <b>` and `y`:literal:.\n', {'default_role': 'nonexistent'}),
    ('sx_config', 'default_domain_c_roles', '.. default-domain:: c\n\n:func:`f` :type:`T` :macro:`M`\n'),
    ('sx_config', 'unprefixed_py_directives', '.. module:: m\n\n.. currentmodule:: m\n\n.. data:: d\n\n.. std:envvar:: E\n\n.. py:envvar:: F\n\n.. CLASS:: K\n\n.. function:: f(x)\n'),
    ('sx_config', 'highlight_language_read_time', '.. code-block::\n\n   y = 2\n\n.. code::\n\n   z = 3\n\nPara::\n\n    x = 1\n', {'highlight_language': 'python3'}),
    ('sx_config', 'highlight_directive_state', '.. highlight:: c\n   :linenothreshold: 2\n\n.. code-block::\n\n   int c;\n\n.. highlight:: none\n   :force:\n\n.. code-block::\n\n   plain\n'),
    ('sx_config', 'default_role_directive', 'A `x` here.\n\n.. default-role:: math\n\nB `a^2` here.\n\n.. default-role:: kbd\n\nC `Ctrl+X` here.\n\n.. default-role::\n\nD `z` here.\n\n.. default-role:: bogus\n\nE `w` here.\n\n.. default-role:: code\n\nF `q` here.\n'),
    ('sx_config', 'default_role_directive_with_conf', 'A `x` here.\n\n.. default-role::\n\nD `z` here.\n', {'default_role': 'any'}),
    ('sx_config', 'primary_domain_none', '.. function:: f(x)\n\n.. class:: C\n\n:func:`f` :class:`C` :data:`d` :mod:`m` :exc:`E` :type:`T` :obj:`o`\n', {'primary_domain': None}),
    ('sx_config', 'default_domain_nonexistent', '.. default-domain:: nonexistent\n\n:func:`f` :ref:`lbl`\n\n.. function:: g()\n'),
    # ===== sx_smartquotes, appended (wave 5a T17a; smart-quotes report
    # §6.4): Sphinx's generic roles, which smart quotes educate unless
    # their node is a literal =====
    ('sx_smartquotes', 'generic_sphinx_roles', ':abbr:`"A" (explanation "x")` :guilabel:`"G" --` :menuselection:`"A" --> "B"` :dfn:`"d"` :kbd:`"k"` :file:`"f"` :guilabel:`a\\\\"b`\n'),
    # ===== sx_config, appended (wave 5a T17b; roles/config report §6.1):
    # rst_prolog and rst_epilog — the generated message source, a prolog's
    # role, the epilog joining the last section, the prolog after docinfo
    # (DocInfo and the MetadataCollector, which removes the docinfo, have
    # landed) =====
    ('sx_config', 'rst_prolog_message_source', 'Title\n=====\n\nBody.\n', {'rst_prolog': '*unclosed prolog emphasis\n'}),
    ('sx_config', 'rst_prolog_role', 'Title\n=====\n\n:python:`print(1)`\n', {'rst_prolog': '.. role:: python(code)\n   :language: python\n'}),
    ('sx_config', 'rst_epilog_joins_last_section', 'Title\n=====\n\nBody.\n\nSub\n---\n\nLast.\n', {'rst_epilog': '*unclosed epilog emphasis\n'}),
    ('sx_config', 'rst_prolog_after_docinfo', ':author: Me\n:date: 2020\n\nSecond\n======\n\ntext\n', {'rst_prolog': '*unclosed prolog emphasis\n'}),
    # ===== sx_config, appended (wave 5a T17b, review fix round 1): the
    # lines of rst_prolog and rst_epilog as str.splitlines() gives them,
    # which Sphinx inserts without docutils' string2lines — a tab stays a
    # tab (which indents nothing), trailing whitespace stays in a
    # paragraph's inner line, a literal block and a line block, and \f
    # and \v end a line =====
    ('sx_config', 'rst_prolog_trailing_spaces_paragraph', 'T\n=\n\nText.\n', {'rst_prolog': 'Para one   \nline two\n'}),
    ('sx_config', 'rst_prolog_trailing_spaces_literal', 'T\n=\n\nText.\n', {'rst_prolog': '::\n\n   code   \n   more\n'}),
    ('sx_config', 'rst_prolog_tab_indented_line', 'T\n=\n\nText.\n', {'rst_prolog': '.. note::\n\tTabbed note.\n'}),
    ('sx_config', 'rst_prolog_form_feed_vertical_tab', 'T\n=\n\nText.\n', {'rst_prolog': 'one\x0ctwo\x0bthree\n'}),
    ('sx_config', 'rst_prolog_tab_inside_line', 'T\n=\n\nText.\n', {'rst_prolog': 'a\tb\n'}),
    ('sx_config', 'rst_prolog_tab_continuation', 'T\n=\n\nText.\n', {'rst_prolog': 'Para\n\tindented\n'}),
    ('sx_config', 'rst_prolog_tab_directive_content', 'T\n=\n\nText.\n', {'rst_prolog': '.. note::\n\n\tBody.\n'}),
    ('sx_config', 'rst_prolog_tab_in_literal', 'T\n=\n\nText.\n', {'rst_prolog': '::\n\n   a\tb\n'}),
    ('sx_config', 'rst_prolog_whitespace_mix', 'T\n=\n\nText |a|.\n', {'rst_prolog': 'Para one   \nline two\n   \n.. |a| replace:: A   \n\n::\n\n   code   \n   more\n'}),
    ('sx_config', 'rst_prolog_trailing_spaces_definition_list', 'T\n=\n\nText.\n', {'rst_prolog': 'term   \n   definition   \n'}),
    ('sx_config', 'rst_prolog_trailing_spaces_line_block', 'T\n=\n\nText.\n', {'rst_prolog': '| line one   \n| line two\n'}),
    ('sx_config', 'rst_prolog_trailing_spaces_role_option', 'T\n=\n\nUse :py:`x`.\n', {'rst_prolog': '.. role:: py(code)   \n   :language: python   \n'}),
    ('sx_config', 'rst_epilog_trailing_spaces', 'T\n=\n\nText.\n', {'rst_epilog': 'Last para   \nend   \n'}),
    # ===== sx_sphinx_roles, appended (wave 5a T17c): the download role
    # once the DownloadFileCollector (880) runs, which gives a URL target
    # its `refuri`; no file exists in this harness, so no `filename` =====
    ('sx_sphinx_roles', 'download_unreadable_and_url', ':download:`missing.txt`\n\n:download:`https://example.com/x.zip`\n\n:download:`!f.txt`\n\n:download:`the file <f.txt>`\n\n:download:`f  .txt`\n'),
    # ===== sx_parts (wave 5a T18a): the structure directives' document-
    # level effects (research report "structure directives" §6.2): `meta`
    # inserts at the head of the document, `title` sets the document's
    # `title` attribute, `header` and `footer` fill the decoration, and the
    # test directive's INFO message is filtered away. T18b appends the
    # contents, sectnum and target-notes cases =====
    ('sx_parts', 'meta_basic', 'Title\n=====\n\n.. meta::\n   :description: The reStructuredText plaintext markup language\n   :keywords: plaintext, markup language\n\nBody.\n'),
    ('sx_parts', 'meta_attrs', 'Title\n=====\n\nBody.\n\n.. meta::\n   :description lang=en: An amusing story\n   :description lang=fr: Une histoire amusante\n   :http-equiv=Content-Type: text/html; charset=ISO-8859-1\n   :name=keywords scheme=X: a, b\n   :property=og:title: OG <&> "q"\n'),
    ('sx_parts', 'meta_before_title', '.. meta::\n   :keywords: first\n\nTitle\n=====\n\nBody.\n'),
    ('sx_parts', 'meta_in_section_nested', 'Title\n=====\n\nSub\n---\n\n.. note::\n\n   .. meta::\n      :keywords: nested\n'),
    ('sx_parts', 'meta_errors', 'Title\n=====\n\n.. meta::\n\n.. meta::\n   :empty:\n\n.. meta::\n   :description bad: x\n\n.. meta::\n   not a field\n\n.. meta::\n   :ok: fine\n   trailing paragraph\n'),
    ('sx_parts', 'title_errors', '.. title::\n\n.. title:: one\n   :x: y\n\n.. title:: first\n.. title:: second\n\nT\n=\n\nb\n'),
    ('sx_parts', 'header_footer', '.. header:: Top *header* text\n\n.. footer:: Bottom footer |date|\n\n.. |date| replace:: today-ish\n\nTitle\n=====\n\nBody.\n\n.. header:: Second header para\n'),
    ('sx_parts', 'header_footer_errors', '.. header::\n\n.. footer::\n\nTitle\n=====\n\nBody.\n'),
    ('sx_parts', 'header_in_section', 'Title\n=====\n\nBody.\n\nSub\n---\n\n.. footer:: Deep footer\n\n.. meta::\n   :keywords: k\n'),
    ('sx_parts', 'meta_only_metas', '.. meta::\n   :a: 1\n\n.. meta::\n   :b: 2\n'),
    ('sx_parts', 'meta_bad_tokens', '.. meta::\n   :name=: x\n\n.. meta::\n   :description lang="unterminated: x\n\n.. meta::\n   :description =x: y\n\n.. meta::\n   :a b="c"d: e\n\n.. meta::\n   :a b=: e\n'),
    ('sx_parts', 'meta_line_after_blank_lines', 'Para.\n\n.. meta::\n   :d bad: x\n\n\nPara.\n'),
    ('sx_parts', 'title_no_section', '.. title:: Only Title\n\nJust a paragraph.\n'),
    ('sx_parts', 'test_directive', '.. restructuredtext-test-directive:: arg\n   :option: v\n\n   content\n\nAfter.\n'),
    ('sx_parts', 'header_with_targets', '.. header:: See `x <https://x.example/>`_ and y_.\n\n.. _y: https://y.example/\n\nTitle\n=====\n\nBody.\n'),
    # ===== sx_plain, appended (wave 5a T18a): docutils' delimiter class
    # holds ranges, the dashes and the ellipsis among them =====
    ('sx_plain', 'inline_dash_and_ellipsis_after_end_string', 'Types of *b*—but, **b**–x, ``b``… and *b*―y.\n'),
    ('sx_plain', 'inline_dash_and_ellipsis_before_start_string', 'x —*b* y, x—*b*—y and x…``b``…y.\n'),
    # ===== sx_parts, appended (wave 5a T18a): metas and the decoration
    # are PreBibliographic, so a field list after them, or before a meta,
    # is still the docinfo DocInfo (340) makes and the metadata collector
    # (880) pops =====
    ('sx_parts', 'meta_before_docinfo', '.. meta::\n   :keywords: k\n\n:author: Me\n:date: 2020\n\nTitle\n=====\n\nBody.\n'),
    ('sx_parts', 'header_before_docinfo', '.. header:: H\n\n:author: Me\n\nTitle\n=====\n\nBody.\n'),
    ('sx_parts', 'docinfo_then_meta', ':author: Me\n\n.. meta::\n   :keywords: k\n\nTitle\n=====\n\nBody.\n'),
    # ===== sx_parts, appended (wave 5a T18a, fix round 3): docutils
    # appends a top-level bullet list to the document before it parses the
    # first item, so a meta in the item goes after the metas before the
    # list and before the list =====
    ('sx_parts', 'meta_in_list_after_meta', '.. meta::\n   :a: AAAAFIRST\n\n- item\n\n  .. meta::\n     :b: BBBBSECOND\n'),
    # ===== sx_parts, appended (wave 5a T18b): the pending transforms
    # TargetNotes (540), SectNum (710) and Contents (720) (research report
    # "structure directives" §6.2, the contents, sectnum and target-notes
    # cases; `contents_xref_titles` without its `:doc:` role and toctree,
    # which need a second document, and `contents_title_markup` without
    # its image; the report's per-case `language` cases stay out, since the
    # harness pins `language` 'en' for every app) =====
    ('sx_parts', 'contents_basic', 'Title\n=====\n\n.. contents::\n\nSection A\n---------\n\nText A.\n\nSub A1\n~~~~~~\n\nText A1.\n\nSection B\n---------\n\nText B.\n'),
    ('sx_parts', 'contents_local', 'Title\n=====\n\n.. contents::\n   :local:\n\nSection A\n---------\n\nText A.\n\nSub A1\n~~~~~~\n\nText A1.\n\nSection B\n---------\n\nText B.\n'),
    ('sx_parts', 'contents_depth1', 'Title\n=====\n\n.. contents::\n   :depth: 1\n\nSection A\n---------\n\nText A.\n\nSub A1\n~~~~~~\n\nText A1.\n\nSection B\n---------\n\nText B.\n'),
    ('sx_parts', 'contents_title_arg', 'Title\n=====\n\n.. contents:: Table of *Contents*\n\nSection A\n---------\n\nText A.\n\nSub A1\n~~~~~~\n\nText A1.\n\nSection B\n---------\n\nText B.\n'),
    ('sx_parts', 'contents_backlinks_top', 'Title\n=====\n\n.. contents::\n   :backlinks: top\n\nSection A\n---------\n\nText A.\n\nSub A1\n~~~~~~\n\nText A1.\n\nSection B\n---------\n\nText B.\n'),
    ('sx_parts', 'contents_backlinks_none', 'Title\n=====\n\n.. contents::\n   :backlinks: none\n\nSection A\n---------\n\nText A.\n\nSub A1\n~~~~~~\n\nText A1.\n\nSection B\n---------\n\nText B.\n'),
    ('sx_parts', 'contents_class', 'Title\n=====\n\n.. contents:: On this page\n   :local:\n   :class: this-page Fancy\n\nSection A\n---------\n\nText A.\n\nSub A1\n~~~~~~\n\nText A1.\n\nSection B\n---------\n\nText B.\n'),
    ('sx_parts', 'contents_before_title', '.. contents::\n\nTitle\n=====\n\nIntro.\n\nSection A\n---------\n\nText A.\n\nSub A1\n~~~~~~\n\nText A1.\n\nSection B\n---------\n\nText B.\n'),
    ('sx_parts', 'contents_local_toplevel', '.. contents::\n   :local:\n   :depth: 1\n\nOne\n===\n\n1a\n--\n\nTwo\n===\n'),
    ('sx_parts', 'contents_no_sections', 'Para before.\n\n.. contents::\n\nPara after.\n'),
    ('sx_parts', 'contents_local_no_subsections', 'Title\n=====\n\n.. contents::\n   :local:\n\nOnly text.\n'),
    ('sx_parts', 'contents_in_sidebar', 'Title\n=====\n\n.. sidebar:: Side\n\n   .. contents::\n      :local:\n\nSec\n---\n\nx\n'),
    ('sx_parts', 'contents_inside_only', 'Title\n=====\n\n.. only:: html\n\n   .. contents::\n      :local:\n\n.. only:: latex\n\n   .. topic:: T\n\n      body\n\nSec\n---\n\nx\n'),
    ('sx_parts', 'contents_only_sections', 'Title\n=====\n\n.. contents::\n\n.. only:: html\n\n   Inside Only\n   -----------\n\n   x\n\nAfter\n-----\n'),
    ('sx_parts', 'contents_in_admonition', 'Title\n=====\n\n.. note::\n\n   .. contents::\n\nSec\n---\n\nx\n'),
    ('sx_parts', 'contents_bad_options', 'Title\n=====\n\n.. contents::\n   :depth: -1\n\n.. contents::\n   :backlinks: bogus\n\n.. contents::\n   :depth: two\n\nSec\n---\n\nx\n'),
    ('sx_parts', 'contents_name_clash', 'Contents\n========\n\n.. contents::\n\n.. contents::\n\nSec\n---\n\nx\n'),
    ('sx_parts', 'contents_then_section_named_contents', 'Title\n=====\n\n.. contents::\n\nContents\n--------\n\nx\n'),
    ('sx_parts', 'contents_label_clash_with_sections', 'Title\n=====\n\n.. contents::\n\n.. _contents:\n\nSec\n---\n\nsee contents_ and `Contents`_.\n'),
    ('sx_parts', 'contents_removed_topic_label', 'Para.\n\n.. contents::\n\n.. _contents:\n\nPara two, see contents_.\n'),
    ('sx_parts', 'contents_and_explicit_target_ids', 'Title\n=====\n\n.. contents::\n\n.. _lbl:\n\nSection A\n---------\n\nSection B\n---------\n\nSection B\n---------\n'),
    ('sx_parts', 'contents_xref_titles', 'Title\n=====\n\n.. contents::\n\n.. _lab:\n\nSee :ref:`lab`\n--------------\n\nThe :py:func:`len` function\n---------------------------\n\nAn ``:abbr:`` :abbr:`LIFO (last-in, first-out)` title\n-----------------------------------------------------\n'),
    ('sx_parts', 'contents_index_role_title', 'Title\n=====\n\n.. contents::\n\nThe :index:`spam` section\n-------------------------\n\nx\n'),
    ('sx_parts', 'contents_title_markup', 'Title\n=====\n\n.. contents::\n\nA `link <https://example.org/>`_ title\n--------------------------------------\n\nFootnote [#f]_ and *emph* and ``lit``\n-------------------------------------\n\n`Internal`_ ref\n---------------\n\n.. _Internal:\n\nInternal\n--------\n\n.. [#f] Note.\n'),
    ('sx_parts', 'sectnum_basic', 'Title\n=====\n\n.. sectnum::\n\nSection A\n---------\n\nText A.\n\nSub A1\n~~~~~~\n\nText A1.\n\nSection B\n---------\n\nText B.\n'),
    ('sx_parts', 'sectnum_options', 'Title\n=====\n\n.. sectnum::\n   :depth: 2\n   :prefix: A.\n   :suffix: )\n   :start: 3\n\nSection A\n---------\n\nText A.\n\nSub A1\n~~~~~~\n\nText A1.\n\nSection B\n---------\n\nText B.\n'),
    ('sx_parts', 'sectnum_alias', 'Title\n=====\n\n.. section-numbering::\n   :depth: 1\n\nSection A\n---------\n\nText A.\n\nSub A1\n~~~~~~\n\nText A1.\n\nSection B\n---------\n\nText B.\n'),
    ('sx_parts', 'sectnum_depth0', 'Title\n=====\n\n.. sectnum::\n   :depth: 0\n\nSection A\n---------\n\nText A.\n\nSub A1\n~~~~~~\n\nText A1.\n\nSection B\n---------\n\nText B.\n'),
    ('sx_parts', 'sectnum_after_sections', 'Title\n=====\n\nIntro.\n\nSection A\n---------\n\nText A.\n\nSub A1\n~~~~~~\n\nText A1.\n\nSection B\n---------\n\nText B.\n\n.. sectnum::\n'),
    ('sx_parts', 'sectnum_two', 'Title\n=====\n\n.. sectnum::\n\n.. sectnum::\n   :prefix: X\n\nSection A\n---------\n\nText A.\n\nSub A1\n~~~~~~\n\nText A1.\n\nSection B\n---------\n\nText B.\n'),
    ('sx_parts', 'sectnum_with_contents', 'Title\n=====\n\n.. sectnum::\n\n.. contents::\n\nSection A\n---------\n\nText A.\n\nSub A1\n~~~~~~\n\nText A1.\n\nSection B\n---------\n\nText B.\n'),
    ('sx_parts', 'sectnum_contents_depth', 'Title\n=====\n\n.. sectnum::\n   :depth: 2\n\n.. contents::\n   :local:\n   :depth: 1\n\nA\n-\n\nA1\n~~\n\nB\n-\n'),
    ('sx_parts', 'sectnum_bad_options', 'Title\n=====\n\n.. sectnum::\n   :depth: x\n\n.. sectnum::\n   :prefix:\n\n.. sectnum:: arg\n\nSec\n---\n\nx\n'),
    ('sx_parts', 'target_notes_basic', 'Title\n=====\n\nSee Python_ and Docutils_ and Python_ again, and an anonymous__ link and\nan `embedded <https://embedded.example/>`_ one; unused_ is not referenced.\n\n.. _Python: https://www.python.org/\n.. _Docutils: https://docutils.sourceforge.io/\n.. _unused: https://unused.example/\n.. __: https://anon.example/\n.. _alias: Python_\n\nNotes\n-----\n\n.. target-notes::\n'),
    ('sx_parts', 'target_notes_class', 'Title\n=====\n\nSee Python_ here.\n\n.. _Python: https://www.python.org/\n\n.. target-notes::\n   :class: custom\n'),
    ('sx_parts', 'target_notes_dup_uri', 'Title\n=====\n\nSee one_ and two_ and `three <https://same.example/>`__.\n\n.. _one: https://same.example/\n.. _two: https://same.example/\n\n.. target-notes::\n'),
    ('sx_parts', 'target_notes_with_footnotes', 'Title\n=====\n\nManual [#a]_ and Python_.\n\n.. [#a] Auto footnote.\n\n.. _Python: https://www.python.org/\n\n.. target-notes::\n'),
    ('sx_parts', 'target_notes_bad', 'Title\n=====\n\n.. target-notes:: arg\n\n.. target-notes::\n   :name: x\n\n.. target-notes::\n\n   content\n'),
    ('sx_parts', 'meta_title_together', '.. title:: HTML Page Title\n.. meta::\n   :description: d\n\n.. header:: H\n\nTitle\n=====\n\n.. contents::\n   :local:\n\n.. sectnum::\n\nSub\n---\n\nSee Python_.\n\n.. _Python: https://www.python.org/\n\n.. target-notes::\n\n.. footer:: F\n'),
    # ===== sx_directives, appended (wave 5a T18c; structure-directives
    # report §3.9): Sphinx's extra directives under the default conf
    # (`show_authors` off, so the author directives give nothing) —
    # `cssclass`, the `version-*` spellings, the author directives,
    # `tabularcolumns`, `centered`, `acks` (a non-list's warning is a
    # logger record, not in the tree) and the std domain's `productionlist`,
    # in both spellings =====
    ('sx_directives', 'cssclass_pending', 'Title\n=====\n\n.. cssclass:: myclass otherclass\n\nParagraph after.\n'),
    ('sx_directives', 'cssclass_content', '.. cssclass:: a B\n\n   Para one.\n\n   Para two.\n'),
    ('sx_directives', 'cssclass_invalid', '.. cssclass:: !!!\n'),
    ('sx_directives', 'cssclass_last', 'Para.\n\n.. cssclass:: x\n'),
    ('sx_directives', 'version_added_alias', '.. version-added:: 1.2\n\n   Some text.\n'),
    ('sx_directives', 'version_changed_alias', '.. version-changed:: 2.0 Inline *text*.\n'),
    ('sx_directives', 'version_deprecated_alias', '.. version-deprecated:: 3.0\n'),
    ('sx_directives', 'version_removed_alias', '.. version-removed:: 4.0\n\n   * a list first\n'),
    ('sx_directives', 'version_alias_no_argument', '.. version-added::\n'),
    ('sx_directives', 'authors_hidden', '.. sectionauthor:: Jane Doe <jane@example.org>\n\n.. moduleauthor:: Mod Author\n\n.. codeauthor:: Code *Author*\n\nPara.\n'),
    ('sx_directives', 'authors_errors', '.. sectionauthor::\n\n.. codeauthor:: X\n\n   content\n\n.. moduleauthor:: Y\n   :opt: z\n'),
    ('sx_directives', 'tabularcolumns', '.. tabularcolumns:: |l|L|\n\n+---+\n| a |\n+---+\n'),
    ('sx_directives', 'tabularcolumns_multiline', '.. tabularcolumns:: |l|\n   L|   \n'),
    ('sx_directives', 'tabularcolumns_errors', '.. tabularcolumns::\n\n.. tabularcolumns:: |l|\n\n   content\n'),
    ('sx_directives', 'centered', '.. centered:: Centered *text* here\n'),
    ('sx_directives', 'centered_problem', '.. centered:: *unclosed and `bad\n\nAfter.\n'),
    ('sx_directives', 'centered_errors', '.. centered::\n\n.. centered:: x\n\n   content\n'),
    ('sx_directives', 'centered_multiline', '.. centered:: line one\n   line two\n'),
    ('sx_directives', 'acks', '.. acks::\n\n   * Alice\n   * Bob *the builder*\n'),
    ('sx_directives', 'acks_not_a_list', 'Title\n=====\n\n.. acks::\n\n   not a list\n'),
    ('sx_directives', 'acks_two_lists', '.. acks::\n\n   * a\n\n   - b\n'),
    ('sx_directives', 'acks_target_kept', '.. acks::\n\n   .. _t:\n\n   * a\n\nSee t_.\n'),
    ('sx_directives', 'acks_problem_in_item', '.. acks::\n\n   * *unclosed\n'),
    ('sx_directives', 'productionlist', '.. productionlist::\n   try_stmt: `try1_stmt` | `try2_stmt`\n   try1_stmt: "try" ":" `suite`\n            : ("except" [`expression` ["as" `identifier`]] ":" `suite`)+\n'),
    ('sx_directives', 'productionlist_group', '.. productionlist:: mygroup\n   a: `b` | `other:c` | `~grp:d` | `:e`\n   b: "x"\n'),
    ('sx_directives', 'productionlist_line_continuation', '.. productionlist::\n   a: b \\\n      c\n   d: e\n'),
    ('sx_directives', 'productionlist_stops_at_a_line_without_colon', '.. productionlist::\n   a: b\n   no colon here\n   c: d\n'),
    ('sx_directives', 'productionlist_duplicate_name', '.. productionlist::\n   a: b\n   a: c\n'),
    ('sx_directives', 'productionlist_name_ids', '.. productionlist::\n   Foo Bar: x\n   \u00e9t\u00e9: y\n   !!!: z\n   ???: w\n'),
    ('sx_directives', 'productionlist_std_prefix', '.. std:productionlist::\n   a: b\n'),
    ('sx_directives', 'productionlist_on_the_marker_line', '.. productionlist:: a: `b`\n   b: c\n'),
    ('sx_directives', 'productionlist_errors', '.. productionlist::\n\n.. productionlist:: a: b\n\n   content\n'),
    ('sx_directives', 'productionlist_tokens', '.. productionlist::\n   x: `a b` `-c` `a-b` `_x` `1` `~y` `~:z` `g:` `:` `\u00e9`\n'),
    ('sx_directives', 'productionlist_unnamed', '.. productionlist::\n   : a\n   : b\n'),
    ('sx_directives', 'productionlist_in_note', '.. note::\n\n   .. productionlist::\n      a: b\n'),
    # ===== sx_smartquotes, appended (wave 5a T18c; smart-quotes report
    # §6.4): `centered` is a text element smart quotes educate =====
    ('sx_smartquotes', 'centered_hlist', '.. centered:: "Centered" text\n\n.. hlist::\n\n   * "a"\n   * \'b\'\n'),
    # ===== sx_config, appended (wave 5a T19b2; ruling r1.1's eight cases):
    # raw rst_prolog/rst_epilog lines that docutils' line tests read
    # stripped — trailing whitespace on a title, an underline, an overline
    # title, a transition and a substitution definition, a tab after spaces
    # in an indent, a whitespace-only line in a literal block, and a
    # tab-only line;
    ('sx_config', 'ws_title_in_epilog', 'T\n=\n\nText.\n', {'rst_epilog': 'Sub   \n---\n\nText.\n'}),
    ('sx_config', 'ws_underline', 'T\n=\n\nText.\n', {'rst_epilog': 'Sub\n---   \n\nText.\n'}),
    ('sx_config', 'ws_overline_title', 'T\n=\n\nText.\n', {'rst_prolog': '=====\nTitle   \n=====\n\nPara.\n'}),
    ('sx_config', 'ws_transition', 'T\n=\n\nText.\n', {'rst_prolog': 'Para one.\n\n----------   \n\nPara two.\n'}),
    ('sx_config', 'ws_substitution_image', 'T\n=\n\nText |b|.\n', {'rst_prolog': '.. |b| replace:: B   \n   continued   \n'}),
    ('sx_config', 'tab_after_spaces', 'T\n=\n\nText.\n', {'rst_prolog': 'Para\n\n   \tquote\n'}),
    ('sx_config', 'ws_literal_blank_inner', 'T\n=\n\nText.\n', {'rst_prolog': '::\n\n   code\n      \n   more\n'}),
    ('sx_config', 'tab_only_line', 'T\n=\n\nText.\n', {'rst_prolog': 'Para\n\t\nmore\n'}),
    # the same rules where a block reads them: a tab-only line before a
    # blank line makes an empty paragraph, and a list item's and a glossary
    # definition's line of spaces keeps what their indentation leaves =====
    ('sx_config', 'tab_only_line_before_blank', 'T\n=\n\nText.\n', {'rst_prolog': 'Para\n\t\n\nmore\n'}),
    ('sx_config', 'ws_literal_blank_in_list_item', 'T\n=\n\nText.\n', {'rst_prolog': '- item::\n\n      code\n          \n      more\n'}),
    ('sx_config', 'ws_literal_blank_in_glossary', 'T\n=\n\nText.\n', {'rst_prolog': '.. glossary::\n\n   term\n      def::\n\n         code\n             \n         more\n'}),
    # ===== sx_config, appended (wave 5a T19b2 review round 1): a line of
    # spaces and a tab that `lstrip()` empties is blank to `get_indented` —
    # it neither sets the block's indentation nor ends the block, a literal
    # block drops it at its end, and a block ending on it ends with a blank
    # finish =====
    ('sx_config', 'ws_tab_line_in_literal', 'T\n=\n\nText.\n', {'rst_prolog': '::\n\n      code\n  \t\n      more\n'}),
    ('sx_config', 'ws_tab_line_in_block_quote', 'T\n=\n\nText.\n', {'rst_prolog': 'Para\n\n      a\n  \t\n      b\n'}),
    ('sx_config', 'ws_tab_line_ends_literal', 'T\n=\n\nText.\n', {'rst_prolog': '::\n\n      code\n  \t\n'}),
    ('sx_config', 'ws_tab_line_ends_literal_before_para', 'T\n=\n\nText.\n', {'rst_prolog': '::\n\n      code\n  \t\n\nPara.\n'}),
    ('sx_config', 'ws_tab_line_ends_block_quote', 'T\n=\n\nText.\n', {'rst_prolog': 'Para\n\n      a\n  \t\n'}),
    ('sx_config', 'ws_tab_line_ends_block_quote_at_para', 'T\n=\n\nText.\n', {'rst_prolog': 'Para\n\n      a\n  \t\nNext.\n'}),
    ('sx_config', 'ws_wide_tab_line_in_literal', 'T\n=\n\nText.\n', {'rst_prolog': '::\n\n   code\n        \t\n   more\n'}),
    ('sx_config', 'ws_tab_line_opens_block_quote', 'T\n=\n\nText.\n', {'rst_prolog': 'Para\n\n  \t\n      a\n'}),
    # and where the block is narrower than the line: a block quote ends on
    # the tab's paragraph, a literal block drops the line at either end,
    # and a block of such lines alone is no block
    ('sx_config', 'ws_tab_line_ends_narrow_block_quote', 'T\n=\n\nText.\n', {'rst_prolog': 'Para\n\n  a\n  \t\n'}),
    ('sx_config', 'ws_tab_line_ends_narrow_block_quote_at_para', 'T\n=\n\nText.\n', {'rst_prolog': 'Para\n\n  a\n  \t\nNext.\n'}),
    ('sx_config', 'ws_tab_line_in_narrow_block_quote', 'T\n=\n\nText.\n', {'rst_prolog': 'Para\n\n  a\n  \t\n  b\n'}),
    ('sx_config', 'ws_tab_line_ends_narrow_literal', 'T\n=\n\nText.\n', {'rst_prolog': '::\n\n  code\n  \t\n'}),
    ('sx_config', 'ws_tab_line_in_narrow_literal', 'T\n=\n\nText.\n', {'rst_prolog': '::\n\n  code\n  \t\n  more\n'}),
    ('sx_config', 'ws_tab_line_then_blank_ends_block_quote', 'T\n=\n\nText.\n', {'rst_prolog': 'Para\n\n  a\n  \t\n\nNext.\n'}),
    ('sx_config', 'ws_tab_line_alone_after_paragraph', 'T\n=\n\nText.\n', {'rst_prolog': 'Para\n\n  \t\n'}),
    ('sx_config', 'ws_tab_line_alone_after_literal_marker', 'T\n=\n\nText.\n', {'rst_prolog': '::\n\n  \t\n\nPara.\n'}),
    ('sx_config', 'ws_tab_line_after_literal_blank', 'T\n=\n\nText.\n', {'rst_prolog': '::\n\n  code\n\n  \t\n'}),
    ('sx_config', 'ws_tab_line_opens_narrow_block_quote', 'T\n=\n\nText.\n', {'rst_prolog': 'Para\n\n  \t\n  a\n'}),
    ('sx_config', 'ws_tab_line_opens_narrow_literal', 'T\n=\n\nText.\n', {'rst_prolog': '::\n\n  \t\n  code\n'}),
    ('sx_config', 'ws_tab_line_in_directive', 'T\n=\n\nText.\n', {'rst_prolog': '.. note::\n\n   a\n  \t\n   b\n'}),
    ('sx_config', 'ws_tab_line_in_list_item', 'T\n=\n\nText.\n', {'rst_prolog': '- a\n\n  b\n \t\n  c\n'}),
    ('sx_config', 'ws_tab_line_in_field', 'T\n=\n\nText.\n', {'rst_prolog': ':f: a\n\n   b\n  \t\n   c\n'}),
    ('sx_config', 'ws_tab_line_in_definition', 'T\n=\n\nText.\n', {'rst_prolog': 'term\n   a\n  \t\n   b\n'}),
    # ===== sx_directives, appended (wave 5a T19b3): `replace` keeps its
    # content's first paragraph and its messages and rejects any other node;
    # content of messages alone, or of nothing, leaves the definition empty
    # without the "single paragraph" ERROR =====
    ('sx_directives', 'replace_date_only', 'T\n=\n\n.. |x| replace::\n\n   .. date::\n'),
    ('sx_directives', 'replace_title_only', 'T\n=\n\n.. |x| replace::\n\n   .. title:: Tt\n'),
    ('sx_directives', 'replace_meta_only', 'T\n=\n\n.. |x| replace::\n\n   .. meta::\n      :keywords: k\n'),
    ('sx_directives', 'replace_header_only', 'T\n=\n\n.. |x| replace::\n\n   .. header:: H\n'),
    ('sx_directives', 'replace_footer_only', 'T\n=\n\n.. |x| replace::\n\n   .. footer:: F\n'),
    ('sx_directives', 'replace_highlight_only', 'T\n=\n\n.. |x| replace::\n\n   .. highlight:: python\n'),
    ('sx_directives', 'replace_date_then_para', 'T\n=\n\n.. |x| replace::\n\n   .. date::\n\n   Para.\n'),
    ('sx_directives', 'replace_two_paragraphs', 'T\n=\n\n.. |x| replace::\n\n   One.\n\n   Two.\n'),
    # ===== sx_body, appended (wave 5a T19b3): Sphinx filters an enumerated
    # list's start-value INFO, which docutils reports before the items =====
    ('sx_body', 'enum_start_unindent', 'T\n=\n\n3. a *b\n4. c\nPara.\n'),
    # ===== sx_directives, appended (wave 5a T19b3): csv-table's dialect is
    # strict, so an unterminated quoted field and text after a closing quote
    # are CSV errors that drop the table, its title included; a quote inside
    # an unquoted field is text =====
    ('sx_directives', 'csv_unterminated_quote', 'T\n=\n\n.. csv-table:: Tbl\n\n   "abc\n'),
    ('sx_directives', 'csv_text_after_quote', 'T\n=\n\n.. csv-table:: Tbl\n\n   "a"b, c\n'),
    ('sx_directives', 'csv_quote_inside_field', 'T\n=\n\n.. csv-table::\n\n   a"b, c\n'),
    ('sx_directives', 'csv_inch_mark', 'T\n=\n\n.. csv-table::\n\n   5" screen, x\n'),
    ('sx_directives', 'csv_unterminated_over_rows', 'T\n=\n\n.. csv-table::\n\n   a, "b\n   c, d\n'),
    ('sx_directives', 'csv_header_unterminated', 'T\n=\n\n.. csv-table::\n   :header: "abc\n\n   a, b\n'),
    ('sx_directives', 'csv_header_and_data_errors', 'T\n=\n\n.. csv-table::\n   :header: "a"b\n\n   "c\n'),
    ('sx_directives', 'csv_delim_after_quote', 'T\n=\n\n.. csv-table::\n   :delim: ;\n\n   "a"b; c\n'),
    ('sx_directives', 'csv_space_delim_after_quote', 'T\n=\n\n.. csv-table::\n   :delim: space\n\n   "a"b c\n'),
    ('sx_directives', 'csv_quote_option_after_quote', "T\n=\n\n.. csv-table::\n   :quote: '\n\n   'a'b, c\n"),
    ('sx_directives', 'csv_escape_after_quote', 'T\n=\n\n.. csv-table::\n   :escape: \\\n\n   "a"b, c\n'),
    ('sx_directives', 'csv_escape_unterminated', 'T\n=\n\n.. csv-table::\n   :escape: \\\n\n   "a\\\n'),
    ('sx_directives', 'csv_quote_then_space', 'T\n=\n\n.. csv-table::\n\n   "a" , c\n'),
    ('sx_directives', 'csv_doubled_quote', 'T\n=\n\n.. csv-table::\n\n   "a""b", c\n'),
    ('sx_directives', 'csv_quoted_empty_then_text', 'T\n=\n\n.. csv-table::\n\n   ""x, c\n'),
    ('sx_directives', 'csv_named_title_dropped', 'T\n=\n\n.. csv-table:: Tbl\n   :name: tbl\n\n   "abc\n'),
    # ===== sx_directives, appended (wave 5a T19b3): a toctree keeps a
    # `:numbered:` past i64 as the Python int it is =====
    ('sx_directives', 'toctree_numbered_past_i64', 'T\n=\n\n.. toctree::\n   :numbered: 99999999999999999999\n'),
    ('sx_directives', 'toctree_numbered_below_i64', 'T\n=\n\n.. toctree::\n   :numbered: -99999999999999999999\n'),
    ('sx_directives', 'toctree_numbered_padded_past_i64', 'T\n=\n\n.. toctree::\n   :numbered: +0099_999_999_999_999_999_999\n'),
    # ===== sx_directives, appended (wave 5a T19b4a): a production's token
    # with a tilde and a hyphenated group, CPython's form, refers to the
    # group's token and shows the name after the colon; a token with two
    # colons matches no token and stays text =====
    ('sx_directives', 'productionlist_tilde_hyphen_group_multi_colon', '.. productionlist:: python-grammar\n   atom: `~python-grammar:atom` | `a:b:c`\n'),
    # ===== sx_sphinx_roles, appended (wave 5a T19b5a): the token role's
    # process_link: the target loses its leading tildes; an implicit `~`
    # title keeps what follows its one colon, or loses the `~` =====
    ('sx_sphinx_roles', 'token_tilde_group', ':token:`~g:a`\n'),
    ('sx_sphinx_roles', 'token_tilde_bare', ':token:`~a`\n'),
    ('sx_sphinx_roles', 'token_group_no_tilde', ':token:`g:a`\n'),
    ('sx_sphinx_roles', 'token_plain', ':token:`a`\n'),
    ('sx_sphinx_roles', 'token_tilde_explicit_and_double', ':token:`x <~g:a>`\n\n:token:`~~a`\n\n:token:`~:a`\n'),
    # ===== sx_sphinx_roles, appended (wave 5a T19b5a): the c and cpp
    # roles' process_link: an implicit `~` title keeps its last `.` (c) or
    # `::` (cpp) component and the target loses its tildes; an anonymous
    # name reads `[anonymous]` in an implicit title; cpp `:any:` drops a
    # `()`; every ref_context key is copied onto the node =====
    ('sx_sphinx_roles', 'c_tilde', ':c:func:`~PyObject_Call`\n\n:c:member:`~PyTypeObject.tp_name`\n\n:c:func:`x <~f>`\n\n:c:type:`~~a.b`\n'),
    ('sx_sphinx_roles', 'cpp_tilde_any_parens', ':cpp:func:`~ns::f`\n\n:cpp:any:`~ns::g()`\n\n:cpp:any:`x <g()>`\n\n:cpp:class:`~a.b::c`\n'),
    ('sx_sphinx_roles', 'c_anonymous', ':c:func:`@a.f`\n\n:cpp:type:`@1x::@_y z@@q @`\n\n:c:func:`x <@a>`\n\n:c:type:`@aé @b-c`\n'),
    ('sx_sphinx_roles', 'c_ref_context', '.. py:module:: m\n\n:c:func:`h`\n\n:cpp:func:`k`\n\n.. program:: prog\n\n:c:data:`d`\n'),
    ('sx_sphinx_roles', 'c_empty_title', ':c:func:`\\ `\n\n:cpp:any:`\\ `\n'),
    # ===== sx_directives, appended (wave 5a final review, D-transforms-1):
    # a figure passes a `pending` first child through, as a target, so a
    # `.. rst-class::` first in its content sets its caption's class (the
    # legend of the review's probe is outside this corpus's kinds; its
    # stream is pinned in tests/e2e_cli.rs) =====
    ('sx_directives', 'figure_rst_class_caption', 'Doc\n===\n\n.. figure:: x.png\n\n   .. rst-class:: cap\n\n   The caption.\n'),
    ('sx_directives', 'figure_rst_class_only', 'Doc\n===\n\n.. figure:: x.png\n\n   .. rst-class:: cap\n'),
    ('sx_directives', 'figure_rst_class_label', 'Doc\n===\n\n.. _f2:\n\n.. figure:: x.png\n\n   .. rst-class:: cap\n\n   Second caption.\n\nSee :ref:`f2`.\n'),
    ('sx_directives', 'figure_target_caption', 'Doc\n===\n\n.. figure:: x.png\n\n   .. _t1:\n\n   The caption.\n'),
    # ===== sx_writer =====
    ('sx_writer', 'admonition_collapsible',
     '.. note::\n   :collapsible:\n\n   Open by default.\n\n'
     '.. warning::\n   :collapsible: closed\n\n   Closed.\n\n'
     '.. admonition:: Custom *title*\n   :collapsible: open\n   :class: extra\n\n   Body.\n\n'
     '.. seealso::\n   :collapsible:\n\n   A see-also.\n\n'
     '.. tip::\n\n   Not collapsible.\n'),
    ('sx_writer', 'headings_deep',
     'One\n===\n\nTwo\n---\n\nThree\n~~~~~\n\nFour\n^^^^\n\nFive\n"""""\n\nSix\n\'\'\'\'\'\n\n'
     'Seven\n+++++\n\nEight\n:::::\n\nText.\n\nSecond two\n----------\n\nText.\n'),
    ('sx_writer', 'py_multiline_signature_optional',
     '.. py:function:: first(alpha, beta[, gamma])\n\n'
     '.. py:function:: second(alpha[, beta[, gamma]]) -> int\n\n'
     '.. py:function:: third(alpha, beta, /, gamma, *, delta=None)\n\n'
     '.. py:function:: fourth([alpha, beta])\n\n'
     '.. py:function:: fifth(alpha, beta[, gamma])\n   :single-line-parameter-list:\n\n'
     '.. py:function:: f(a)\n',
     {'maximum_signature_line_length': 20}),
    ('sx_writer', 'py_multiline_signature_no_trailing_comma',
     '.. py:function:: first(alpha, beta[, gamma])\n\n'
     '.. py:function:: second(alpha[, beta[, gamma]]) -> int\n\n'
     '.. py:class:: Third(alpha, beta, gamma=None)\n\n'
     '   .. py:method:: method(alpha, beta, gamma)\n',
     {'maximum_signature_line_length': 20, 'python_trailing_comma_in_multi_line_signatures': False}),
    ('sx_writer', 'permalinks_off',
     'Title\n=====\n\nSection\n-------\n\n'
     '.. py:function:: f(x)\n\n   Text.\n\n'
     '.. table:: A table caption\n\n   ===  ===\n   a    b\n   ===  ===\n   1    2\n   ===  ===\n\n'
     '.. code-block:: python\n   :caption: A code caption\n\n   x = 1\n\n'
     '.. glossary::\n\n   term\n      Definition.\n\n'
     '.. option:: --flag\n\n   An option.\n\n'
     '.. toctree::\n   :caption: A toctree caption\n\n   self\n',
     {'html_permalinks': False}),
    ('sx_writer', 'compact_lists_off',
     '- one\n- two\n\n1. first\n2. second\n\n- outer\n\n  - inner a\n  - inner b\n\n'
     '- paragraph one\n\n  paragraph two\n\n:field: value\n:other: more\n',
     {'html_compact_lists': False}),
    ('sx_writer', 'code_block_options', SX_WRITER_CODE_BLOCKS),
    ('sx_writer', 'code_linenos_table', SX_WRITER_CODE_BLOCKS, {'html_codeblock_linenos_style': 'table'}),
    ('sx_writer', 'code_c_states', SX_WRITER_C_STATES),
    ('sx_writer', 'code_c_lex_error', SX_WRITER_C_LEX_ERROR),
    ('sx_writer', 'code_pycon_pytb', SX_WRITER_PYCON_PYTB),
    ('sx_writer', 'highlight_options_per_language',
     '.. code-block:: c\n\n   size_t n; uint8_t b; atomic_int a; pid_t p;\n\n'
     '.. code-block:: python\n\n      deep = 1\n   shallow = 2\n\n'
     '.. code-block:: pycon\n\n   >>> x = 1\n   1\n\n'
     '.. code-block:: text\n\n      deep text\n   shallow text\n\n'
     'Para::\n\n      deep = 1\n   shallow = 2\n',
     {'highlight_options': {
         'c': {'stdlibhighlighting': False, 'c99highlighting': False,
               'c11highlighting': False, 'platformhighlighting': False},
         'python': {'stripall': True},
         'pycon': {'python3': True, 'stripnl': False},
         'text': {'ensurenl': False},
         'default': {'tabsize': 4},
     }}),
    ('sx_writer', 'highlight_options_flat',
     'Para::\n\n      deep = 1\n   shallow = 2\n\n'
     '.. code-block:: python\n\n      deep = 1\n   shallow = 2\n',
     {'highlight_options': {'stripall': True}}),
    ('sx_writer', 'pygments_style_sphinx',
     '.. code-block:: python\n\n   def f(x):\n       return "s" + str(x)  # comment\n',
     {'pygments_style': 'sphinx'}),
    ('sx_writer', 'pygments_style_none',
     '.. code-block:: python\n\n   def f(x):\n       return "s" + str(x)  # comment\n',
     {'pygments_style': 'none'}),
    ('sx_writer', 'footer_bare', 'Title\n=====\n\nText.\n',
     {'html_show_copyright': False, 'html_show_sphinx': False}),
    ('sx_writer', 'html_title_empty', 'Title\n=====\n\nText.\n', {'html_title': ''}),
    ('sx_writer', 'sidebars_empty', 'Title\n=====\n\nText.\n', {'html_sidebars': {'**': []}}),
    ('sx_writer', 'theme_options_alt', 'Title\n=====\n\nText.\n',
     {'html_baseurl': 'https://docs.example.org/alt',
      'html_theme_options': {
          'logo': 'brand.svg',
          'logo_name': 'Brand <Name>',
          'github_user': 'example',
          'github_repo': 'alt',
          'github_button': 'false',
          'github_banner': 'ribbon.png',
          'travis_button': 'example/ci',
          'codecov_button': 'true',
          'show_relbar_top': 'true',
          'canonical_url': 'https://old.example.org/',
          'tidelift_url': 'https://example.org/tidelift',
          'nosidebar': 'false',
      }}),
    ('sx_writer', 'theme_logo_without_name', 'Title\n=====\n\nText.\n',
     {'html_theme_options': {'logo': 'mark.png', 'show_powered_by': 0}}),
    ('sx_writer', 'logo_favicon_missing', 'Title\n=====\n\nText.\n',
     {'html_logo': 'missing-logo.png', 'html_favicon': 'missing-favicon.ico'}),
    ('sx_writer', 'logo_favicon_urls', 'Title\n=====\n\nText.\n',
     {'html_logo': 'https://example.org/logo.png', 'html_favicon': 'https://example.org/favicon.ico'}),
    ('sx_writer', 'theme_options_colors', 'Title\n=====\n\nText.\n',
     {'html_theme_options': {
         'show_relbar_bottom': True,
         'body_bg': '#fefefe', 'sidebar_header': '#101010', 'sidebar_link': '#202020',
         'anchor_hover_fg': '#303030', 'footnote_border': '#404040', 'pre_bg': '#f8f8f8',
         'head_font_family': 'Helvetica, sans-serif', 'admonition_xref_bg': '#505050',
         'admonition_bg': '#606060', 'note_bg': '#707070', 'seealso_bg': '#808080',
         'danger_bg': '#901010', 'danger_border': '#902020', 'danger_shadow': '#903030',
         'error_bg': '#a01010', 'error_border': '#a02020', 'error_shadow': '#a03030',
         'caution_bg': '#b01010', 'caution_border': '#b02020',
         'attention_bg': '#c01010', 'attention_border': '#c02020',
         'warn_bg': '#d01010', 'warn_border': '#d02020',
         'important_bg': '#e0e010', 'tip_bg': '#e0e020', 'hint_bg': '#e0e030',
         'shadow': '#111111', 'topic_bg': '#222222', 'narrow_sidebar_link': '#333333',
         'sidebar_hr': '#444444', 'relbar_border': '#555555',
     }}),
    ('sx_writer', 'basic_theme_page', 'Title\n=====\n\nSection\n-------\n\nText.\n',
     {'html_theme': 'basic', 'copyright': '2019, Basic <Author>', 'html_show_sourcelink': False}),
    ('sx_writer', 'basic_theme_nosidebar', 'Title\n=====\n\nText.\n',
     {'html_theme': 'basic', 'html_theme_options': {'nosidebar': True}}),
    ('sx_writer', 'compact_lists_off_refonly',
     'Title\n=====\n\n'
     '* :ref:`genindex`\n* :ref:`search`\n* :doc:`index`\n\n'
     'A mixed list keeps its paragraphs.\n\n'
     '* :ref:`genindex`\n* plain text\n\n'
     'Each bullet list is checked on its own.\n\n'
     '* outer item\n\n  * :ref:`search`\n  * :doc:`index`\n\n'
     'An enumerated list is not a bullet list.\n\n'
     '1. :ref:`genindex`\n2. :doc:`index`\n',
     {'html_compact_lists': False}),
]


# Wave-4.5 exclusion ledger: py-domain candidate cases this corpus must NOT
# carry, each with the evidence for why. The assert in main() keeps CASES
# disjoint from this set; removing an entry requires re-probing the reason.
EXCLUDED = {
    # -- T6 documented divergence: retann ending in ')' --
    "py.function_greedy_retann": (
        "f(x) -> (int, str): py_sig_re swallows the parenthesized retann "
        "into the arglist; sphinx's def-wrapped grammar then treats the "
        "stray ')' as closing the def and KEEPS params [x], our arglist "
        "grammar rejects it (silent Syntax) and pseudo-parses — documented "
        "T6 deviation 2, node-shape divergence"
    ),
    # -- T5 documented conservative divergences (src/py/arglist.rs module
    #    docs): expression forms outside the task-3 unparser subset --
    "py.function_default_complex": (
        "f(x=1 + 2j): complex literals are outside the task-3 expression "
        "subset -> Err(Syntax) -> pseudo fallback renders the raw text "
        "where sphinx ast_unparse renders '1 + 2j' — TEXTUAL divergence "
        "(T5 report)"
    ),
    "py.function_default_exotic_exprs": (
        "lambda / comparison / slice / f-string / dict-unpack defaults: "
        "sphinx renders (or warns via NotImplementedError/ValueError) "
        "where our expression parser errs silently into the pseudo "
        "fallback — silent-vs-warn + shape divergence (T5 report)"
    ),
    # -- T3 documented conservative divergences (src/py/expr.rs) --
    "py.function_default_exotic_strings": (
        r"\N{...} escapes and lone-surrogate \u escapes in string "
        "defaults: unsupported by the task-3 unparser -> Err -> pseudo "
        "fallback (T3 report)"
    ),
    "py.function_sig_complexity_budget": (
        "expressions beyond the 200-node MAX_DEPTH complexity budget err "
        "into the fallback where CPython/sphinx succeed (T3 review fix 2)"
    ),
    # -- real sphinx crashes: nothing to record --
    "sx_std.confval_bad_type_markup": (
        ".. confval:: t + :type: *bad — the one-child system_message "
        "inside the generated field_list CRASHES sphinx 9.1.0 "
        "(DocFieldTransformer 'assert len(field) == 2'); no oracle output "
        "exists by definition (T7 report)"
    ),
}


def make_app(base: Path, conf: dict) -> SphinxTestApp:
    if base.exists():
        shutil.rmtree(base)
    base.mkdir(parents=True)
    (base / "conf.py").write_text(CONF_PY, encoding="utf-8")
    (base / "index.rst").write_text("Placeholder\n===========\n", encoding="utf-8")
    assert not (set(conf) & set(CONFOVERRIDES)), (
        f"per-case conf must not override the fixture base settings: {conf}"
    )
    return SphinxTestApp(
        buildername="dummy",
        srcdir=base,
        status=io.StringIO(),
        warning=io.StringIO(),
        confoverrides={**CONFOVERRIDES, **conf},
    )


_MISSING = object()


def role_functions():
    """Every role function docutils' registries hold, once each: the local
    `_roles` (where Sphinx registers its roles) and the canonical
    `_role_registry`."""
    from docutils.parsers.rst import roles

    functions = {}
    for role in [*roles._roles.values(), *roles._role_registry.values()]:
        functions[id(role)] = role
    return list(functions.values())


@contextmanager
def probe_namespace():
    """One probe's own `docutils_namespace()`: the role and directive
    registries it starts from are restored when it ends, so a case's
    `.. role::` or `.. default-role::` cannot leak into the next case.

    So are the `options` and `content` attributes of every registered role
    function (wave 5a T17a). A Sphinx role instance stores each call's
    options there (`SphinxRole.__call__`: `self.options = options`), and a
    `.. role::` directive parses its option block against the base role's
    `options` (`convert_directive_function`): in a running process, a role
    used before admits no option. Each case is read as the first document
    of a fresh build, where every role is as `register_local_role` left it
    (`{'class': ...}`), whatever the cases before it called.

    Leaving a `docutils_namespace()` also unregisters every node class Sphinx
    registered with docutils (`additional_nodes`), which in a real build stay
    registered for the whole run, and docutils' visitors dispatch on those
    registrations (a `TitleCollector` walk over an `index` node in a title
    needs `visit_index`). The ones registered when the probe starts, the
    app's, are registered again when it ends."""
    registered = list(additional_nodes)
    attributes = [
        (role, name, getattr(role, name, _MISSING))
        for role in role_functions()
        for name in ("options", "content")
    ]
    try:
        with docutils_namespace():
            yield
    finally:
        for node in registered:
            register_node(node)
        for role, name, value in attributes:
            if value is _MISSING:
                if name in getattr(role, "__dict__", {}):
                    delattr(role, name)
            else:
                setattr(role, name, dict(value) if isinstance(value, dict) else value)


def probe(app: SphinxTestApp, base: Path, rst_text: str, docname: str = "index"):
    """harness3 (probes doc): parse one snippet exactly like Builder.read_doc,
    in its own `probe_namespace()`."""
    env = app.env
    env.clear_doc(docname)
    env.ref_context.clear()
    env.prepare_settings(docname)
    parser = RSTParser()
    parser._config = app.config
    parser._env = env
    filename = (
        env.doc2path(docname)
        if docname in app.project.docnames
        else base / f"{docname}.rst"
    )
    with probe_namespace():
        doctree = _parse_str_to_doctree(
            rst_text,
            filename=Path(filename),
            default_role=app.config.default_role,
            default_settings=env.settings,
            env=env,
            events=app.events,
            parser=parser,
            transforms=app.registry.get_transforms(),
        )
    env.current_document.docname = ""
    return doctree


def normalize(pseudo_xml: str, base: Path) -> str:
    text = pseudo_xml.replace(str(base / "index.rst"), SOURCE_TOKEN)
    assert str(base) not in text, f"srcdir path leaked into pseudo_xml:\n{text}"
    return text


def check_effective_settings(app: SphinxTestApp, doctree) -> dict:
    """Assert the settings combination this fixture claims, and return the
    header record. Guards against a future Sphinx/docutils default shifting
    silently underneath the harness. NOTE: smartquotes is a Sphinx CONFIG
    gate (SphinxSmartQuotes.is_available checks config.smartquotes); the
    docutils settings.smart_quotes value stays True and is intentionally
    not what we assert."""
    s = doctree.settings
    effective = {
        "report_level": s.report_level,
        "halt_level": s.halt_level,
        "auto_id_prefix": s.auto_id_prefix,
        "id_prefix": s.id_prefix,
        "language": s.language_code,
        "smartquotes": bool(app.config.smartquotes),
        "doctitle_xform": bool(s.doctitle_xform),
        "sectsubtitle_xform": bool(s.sectsubtitle_xform),
    }
    expected = {
        "report_level": 2,
        "halt_level": 5,
        "auto_id_prefix": "id",
        "id_prefix": "",
        "language": "en",
        "smartquotes": False,
        "doctitle_xform": False,
        "sectsubtitle_xform": False,
    }
    assert effective == expected, f"settings drifted: {effective} != {expected}"
    effective["keep_warnings"] = True
    effective["extensions"] = []
    effective["docname"] = "index"
    return effective


def case_parts(case):
    """A case tuple is (family, name, rst[, conf]); absent conf = defaults."""
    family, name, rst = case[0], case[1], case[2]
    conf = case[3] if len(case) == 4 else {}
    assert isinstance(conf, dict), f"{family}.{name}: conf must be a dict"
    return family, name, rst, conf


def generate_sphinx_snippets() -> int:
    names = [f"{c[0]}.{c[1]}" for c in CASES]
    assert len(names) == len(set(names)), "family-qualified case names must be unique"
    # Anti-truncation floors. Both the global floor and the per-family ones
    # below were set in wave 3 against a corpus a fraction of this size and
    # had gone dead (the wave-4 final panel filed the global >= 40 against
    # 314 cases; the family floors summed to 119). Wave-4.5 task 16 raises
    # them to ~85-90% of the committed corpus, the same bar task 14 applied
    # to the env fixture: enough headroom to reorganize a family, not enough
    # to delete one silently. Corpus policy is EXTEND-only, so a regen that
    # trips a floor means cases were lost, not that the floor is stale.
    # Wave 5a (T19b10) raises sx_directives and sx_parts, which T18a-T18c
    # grew, to the same bar (136 and 58 cases at the time). The final
    # review's fix wave raises the global floor (765 cases) and sx_config
    # (69 cases) to it too.
    assert len(CASES) >= 680, f"corpus degenerated: {len(CASES)} cases"

    for reason in EXCLUDED.values():
        assert reason.strip(), "every exclusion entry needs its reason"
    hit = set(names) & set(EXCLUDED)
    assert not hit, f"excluded cases must not join the corpus: {sorted(hit)}"

    floors = {
        "sx_plain": 140,
        "sx_admonitions": 34,
        "sx_body": 30,
        "sx_image": 8,
        "sx_directives": 118,
        "sx_roles": 19,
        "sx_std": 25,
        "py": 49,
        "pysig": 30,
        "pyconf": 30,
        "sx_smartquotes": 26,
        "sx_sphinx_roles": 28,
        "sx_config": 60,
        "sx_parts": 50,
        "sx_writer": 22,
    }
    counts: dict = {}
    for case in CASES:
        counts[case[0]] = counts.get(case[0], 0) + 1
    assert set(counts) == set(floors), f"unexpected families: {sorted(counts)}"
    for family, floor in floors.items():
        assert counts.get(family, 0) >= floor, (
            f"family {family}: {counts.get(family, 0)} < floor {floor}"
        )

    # Group cases by DISTINCT conf: one SphinxTestApp per group (mirrors the
    # [SIG] appendix probe scripts without spinning one app per case). The
    # default group ({}) always exists and provides the settings header.
    groups: dict = {}  # conf_key -> (conf, [(family, name, rst), ...])
    for case in CASES:
        family, name, rst, conf = case_parts(case)
        key = json.dumps(conf, sort_keys=True)
        groups.setdefault(key, (conf, []))[1].append((family, name, rst))
    assert "{}" in groups, "the default-conf group must exist"

    settings_record = None
    results: dict = {}  # "family.name" -> case record
    bad = []
    for key in sorted(groups, key=lambda k: (k != "{}", k)):
        conf, group_cases = groups[key]
        # resolve(): on macOS mkdtemp returns /var/... while Sphinx resolves
        # the srcdir to /private/var/...; path normalization must match.
        base = Path(tempfile.mkdtemp(prefix="sphinx_oracle_srcdir_")).resolve() / "src"
        with docutils_namespace(), patch_docutils(str(base)):
            app = make_app(base, conf)
            try:
                # The base settings assertions hold for EVERY app: per-case
                # conf keys never touch the pinned docutils settings.
                record = check_effective_settings(app, probe(app, base, "sanity\n"))
                if key == "{}":
                    settings_record = record

                for family, name, rst in group_cases:
                    doctree = probe(app, base, rst)
                    stray = {n.tagname for n in doctree.findall()} - SUPPORTED_KINDS
                    if stray:
                        bad.append(f"{family}.{name}: unsupported kinds {sorted(stray)}")
                        continue
                    pseudo = normalize(doctree.pformat(), base)
                    # A `title` directive's attribute sorts between `source`
                    # and `translation_progress` (wave 5a T18a).
                    title = doctree.get("title")
                    start_tag = (
                        DOCUMENT_START_TAG
                        if title is None
                        else f'<document source="{SOURCE_TOKEN}" title="{title}" '
                        f"{TRANSLATION_PROGRESS}>"
                    )
                    assert pseudo.startswith(f"{start_tag}\n"), (
                        f"{family}.{name}: unexpected document start tag:\n{pseudo}"
                    )
                    record_case = {
                        "name": f"{family}.{name}",
                        "family": family,
                        "rst": rst,
                        "pseudo_xml": pseudo,
                    }
                    if conf:
                        record_case["conf"] = conf
                    results[f"{family}.{name}"] = record_case

                # In-process determinism check: a second pass over the group
                # must be byte-identical (catches cross-case env leakage).
                for family, name, rst in group_cases:
                    case_name = f"{family}.{name}"
                    if case_name not in results:
                        continue  # scope violation above
                    again = normalize(probe(app, base, rst).pformat(), base)
                    assert again == results[case_name]["pseudo_xml"], (
                        f"{case_name}: second parse differs (cross-case state "
                        f"leak?)\n--- first ---\n{results[case_name]['pseudo_xml']}"
                        f"\n--- second ---\n{again}"
                    )
            finally:
                app.cleanup()
                shutil.rmtree(base.parent, ignore_errors=True)

    if bad:
        print("CORPUS SCOPE VIOLATIONS:", file=sys.stderr)
        for b in bad:
            print(f"  {b}", file=sys.stderr)
        return 1

    # Emit in CASES order regardless of the conf grouping above.
    out_cases = [results[name] for name in names]

    fixture = {
        "docutils_version": docutils.__version__,
        "sphinx_version": sphinx.__version__,
        "generator": "tools/gen_sphinx_fixture.py",
        "harness": (
            "sphinx.util.docutils._parse_str_to_doctree with env.settings + "
            "registry transforms (probes-doc 'harness3'; byte-identical to a "
            "full dummy-builder build + env.get_doctree)"
        ),
        "settings": settings_record,
        "conf_semantics": (
            "a case's optional 'conf' dict is confoverrides applied on top "
            "of the base settings above; absent = defaults. The consumers "
            "map every key onto the parse options (ParseOptions.py or "
            "ParseOptions.read) and error on unmapped keys."
        ),
        "normalizations": [
            f"srcdir index.rst absolute path -> {SOURCE_TOKEN}",
        ],
        "cases": out_cases,
    }
    out_path = (
        Path(__file__).resolve().parent.parent
        / "tests"
        / "fixtures"
        / "sphinx_doctree_differential.json"
    )
    with open(out_path, "w", encoding="utf-8") as f:
        json.dump(fixture, f, indent=2, sort_keys=True, ensure_ascii=False)
        f.write("\n")
    print(
        f"wrote {out_path}: {len(out_cases)} cases, "
        f"sphinx {sphinx.__version__}, docutils {docutils.__version__}"
    )
    return 0


# ---------------------------------------------------------------------------
# --corpus html-oracle-docutils
# ---------------------------------------------------------------------------
#
# The HTML oracle's docutils snippets (the inputs of
# tests/fixtures/doctree_differential.json, each committed under the oracle's
# core profile with the conf.py the oracle built it with), read by a real
# dummy-builder build. Where the snippet corpus above pins one-snippet parses
# under the fixture's own settings, this corpus pins what Sphinx's read phase
# makes of the oracle's inputs under the oracle's settings
# (`keep_warnings = False`): the post-read doctree a build pickles, and the
# doctree the dummy builder's write loop resolves from it.

REPO_ROOT = Path(__file__).resolve().parent.parent
HTML_ORACLE_ROOT = REPO_ROOT / "tests" / "fixtures" / "html_oracle" / "core"
HTML_ORACLE_SOURCE_SET = "docutils_snippets"
# The ledger's built docutils snippets; its one other docutils snippet,
# docutils-0500, is a `reference-crash` (Sphinx 9.1.0 crashes reading it).
HTML_ORACLE_DOCUTILS_CASES = 829
SRCDIR_TOKEN = "<SRCDIR>"


def html_oracle_docutils_cases() -> tuple:
    """The core ledger's docutils snippets the oracle built, in case_id order,
    and the ids of the ones it skipped: `reference-crash` cases, inputs that
    crash Sphinx 9.1.0 and that Ultra does not model (wave 5a, decision 13)."""
    ledger = json.loads((HTML_ORACLE_ROOT / "index.json").read_text(encoding="utf-8"))
    snippets = [
        case for case in ledger["cases"] if case["source_set"] == HTML_ORACLE_SOURCE_SET
    ]
    statuses = {case["status"] for case in snippets}
    assert statuses <= {"built", "reference-crash"}, (
        f"unexpected {HTML_ORACLE_SOURCE_SET} statuses: {sorted(statuses)}"
    )
    assert {case["profile"] for case in snippets} == {"core"}, "core profile only"
    built = sorted(
        (case for case in snippets if case["status"] == "built"),
        key=lambda case: case["case_id"],
    )
    assert len(built) == HTML_ORACLE_DOCUTILS_CASES, (
        f"{len(built)} built {HTML_ORACLE_SOURCE_SET} cases, "
        f"expected {HTML_ORACLE_DOCUTILS_CASES}"
    )
    skipped = sorted(
        case["case_id"] for case in snippets if case["status"] == "reference-crash"
    )
    return built, skipped


def normalize_srcdir(text: str, base: Path) -> str:
    """The temp srcdir -> `<SRCDIR>`, the HTML oracle's own token; generation
    fails if any spelling of the srcdir survives."""
    text = text.replace(str(base), SRCDIR_TOKEN)
    for spelling in {str(base), str(base.parent)}:
        assert spelling not in text, f"srcdir path leaked:\n{text}"
    return text


def build_html_oracle_case(case: dict) -> dict:
    """Build one oracle input tree, copied from its committed input files
    (each checked against the ledger's sha256), with its own conf.py and the
    dummy builder: the post-read doctree (`env.get_doctree`) and the doctree
    the write loop resolves (`env.get_and_resolve_doctree`)."""
    base = Path(tempfile.mkdtemp(prefix="sphinx_oracle_docutils_")).resolve() / "src"
    base.mkdir(parents=True)
    try:
        inputs = {}
        for entry in case["input_files"]:
            data = (HTML_ORACLE_ROOT / entry["storage_path"]).read_bytes()
            assert hashlib.sha256(data).hexdigest() == entry["sha256"], (
                f"{case['case_id']}: {entry['storage_path']} does not match the ledger"
            )
            target = base / entry["logical_path"]
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(data)
            inputs[entry["logical_path"]] = data.decode("utf-8")
        assert set(inputs) == {"conf.py", "index.rst"}, (
            f"{case['case_id']}: unexpected input files {sorted(inputs)}"
        )
        with docutils_namespace(), patch_docutils(str(base)):
            app = SphinxTestApp(
                buildername="dummy",
                srcdir=base,
                status=io.StringIO(),
                warning=io.StringIO(),
            )
            try:
                app.build()
                post_read = app.env.get_doctree("index").pformat()
                resolved = app.env.get_and_resolve_doctree("index", app.builder).pformat()
            finally:
                app.cleanup()
        return {
            "name": case["case_id"],
            "rst": inputs["index.rst"],
            "conf": inputs["conf.py"],
            "post_read": normalize_srcdir(post_read, base),
            "resolved": normalize_srcdir(resolved, base),
        }
    finally:
        shutil.rmtree(base.parent, ignore_errors=True)


def generate_html_oracle_docutils() -> int:
    cases, skipped = html_oracle_docutils_cases()
    out_cases = [build_html_oracle_case(case) for case in cases]
    # In-process determinism check: a second pass (fresh srcdirs, fresh apps)
    # must be byte-identical.
    again = [build_html_oracle_case(case) for case in cases]
    if out_cases != again:
        print("DETERMINISM VIOLATION: two in-process passes differ", file=sys.stderr)
        return 1

    fixture = {
        "docutils_version": docutils.__version__,
        "sphinx_version": sphinx.__version__,
        "generator": "tools/gen_sphinx_fixture.py --corpus html-oracle-docutils",
        "harness": (
            "one SphinxTestApp(buildername='dummy') + app.build() per case, over "
            "the case's committed input tree (its own conf.py); post_read = "
            "env.get_doctree('index').pformat(), resolved = "
            "env.get_and_resolve_doctree('index', builder).pformat()"
        ),
        "ledger": "tests/fixtures/html_oracle/core/index.json",
        "source_set": HTML_ORACLE_SOURCE_SET,
        "skipped_reference_crashes": skipped,
        "normalizations": [f"srcdir absolute path -> {SRCDIR_TOKEN}"],
        "cases": out_cases,
    }
    out_path = REPO_ROOT / "tests" / "fixtures" / "sphinx_docutils_doctree_differential.json"
    with open(out_path, "w", encoding="utf-8") as f:
        json.dump(fixture, f, indent=2, sort_keys=True, ensure_ascii=False)
        f.write("\n")
    print(
        f"wrote {out_path}: {len(out_cases)} cases (skipped {skipped}), "
        f"sphinx {sphinx.__version__}, docutils {docutils.__version__}"
    )
    return 0


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--corpus",
        choices=["sphinx-snippets", "html-oracle-docutils"],
        default="sphinx-snippets",
        help="sphinx-snippets (default) writes sphinx_doctree_differential.json; "
        "html-oracle-docutils writes sphinx_docutils_doctree_differential.json",
    )
    args = parser.parse_args(argv)
    if args.corpus == "html-oracle-docutils":
        return generate_html_oracle_docutils()
    return generate_sphinx_snippets()


if __name__ == "__main__":
    sys.exit(main())
