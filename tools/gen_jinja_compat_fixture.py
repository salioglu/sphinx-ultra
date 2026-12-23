#!/usr/bin/env python3
"""Generate tests/fixtures/jinja_compat.json with Jinja2 3.1.6.

Regenerate with the locked core oracle profile:

    PYTHONNOUSERSITE=1 uv run --locked --python 3.12 \
        --project tools/oracle_profiles/core \
        python tools/gen_jinja_compat_fixture.py --out tests/fixtures/jinja_compat.json

`--check` in place of `--out ...` writes nothing and exits 1 when the
committed fixture differs.

src/html/jinja/ renders Sphinx's Jinja2 templates with minijinja. Each case
here is a set of small templates and a context, rendered by Jinja2 in the
environment Sphinx builds (sphinx/jinja2glue.py, `BuiltinTemplateLoader.init`),
with what the template layer does with it in `expect`:

- `same`: it prints Jinja2's text.
- `error`: Jinja2 fails, and so does the layer.
- `X:<row>`: it rejects the template when it is loaded; `at` names the
  template, the line and the construct of its report.
- `E:<row>`: it fails when the construct runs, with the same report.
- `D:<row>`: it prints another text, listed in `DOCUMENTED_DIVERGENCES`
  (src/html/jinja/mod.rs).
- `N:15`: the same, with a notice.

A row is one of the table of template constructs in the design of the HTML
writer. The context is PY-JSON, the encoding of tools/gen_pytext_fixture.py,
and `{"__py__": "markup", "text": ...}` for a `markupsafe.Markup`; every case
also has a global `tick()` that counts its calls from 1.

Cases are only appended.
"""

import argparse
import copy
import gettext
import json
import logging
import sys
from collections import Counter
from importlib.metadata import version
from pathlib import Path
from pprint import pformat

from jinja2 import DictLoader, pass_context
from jinja2.sandbox import SandboxedEnvironment
from markupsafe import Markup
from sphinx.jinja2glue import _slice_index, _tobool, _todim, _toint, accesskey, idgen, warning

VERSIONS = {"jinja2": "3.1.6", "markupsafe": "3.0.3", "sphinx": "9.1.0"}
for package, expected in VERSIONS.items():
    assert version(package) == expected, (package, version(package))

ROOT = Path(__file__).resolve().parent.parent
FIXTURE_PATH = ROOT / "tests" / "fixtures" / "jinja_compat.json"

CASES = []


def add_case(name, templates, entry, context):
    CASES.append({"name": name, "templates": templates, "entry": entry, "context": context})


# ==== Blocks in macros, and the rewrites that were considered for them.


def g5_case(name, templates, entry, ctx=None):
    add_case(name, templates, entry, ctx or {})


# --- the real shape: basic/layout.html:16-36 reduced --------------------------------
BASE_ORIG = """\
{%- set delim = ' >' %}
{%- macro bar(p='macro-arg') %}
<ul>
  {%- set v = 'macro-local' %}
  {%- block x %}
  <li>base x v={{ v }} p={{ p }} delim={{ delim }} n={{ tick() }}</li>
  {%- endblock %}
</ul>
{%- endmacro %}
<body>
{%- block one %}{{ bar() }}{% endblock %}
{%- block two %}{{ bar() }}{% endblock %}
</body>
"""
CHILD = """\
{%- extends "base.html" %}
{%- block x %}
  <li>child x v={{ v }} p={{ p }} delim={{ delim }} n={{ tick() }}</li>[{{ super() }}]
{%- endblock %}
"""
CHILD_NOCALL = """\
{%- extends "base.html" %}
{%- block one %}{% endblock %}
{%- block two %}{% endblock %}
"""
G5_CTX = {'v': 'root-v'}

# 1. original shape
g5_case('g5_orig_base', {'base.html': BASE_ORIG}, 'base.html', G5_CTX)
g5_case('g5_orig_child', {'base.html': BASE_ORIG, 'child.html': CHILD}, 'child.html', G5_CTX)
g5_case('g5_orig_child_nocall', {'base.html': BASE_ORIG, 'child.html': CHILD_NOCALL}, 'child.html', G5_CTX)

# 2. mechanism A: lazy self.NAME() in the macro, block parked in a dead branch
BASE_SELF = """\
{%- set delim = ' >' %}
{%- if false %}{%- block x %}
  <li>base x v={{ v }} p={{ p }} delim={{ delim }} n={{ tick() }}</li>
  {%- endblock %}{% endif %}
{%- macro bar(p='macro-arg') %}
<ul>
  {%- set v = 'macro-local' %}
  {{- self.x() }}
</ul>
{%- endmacro %}
<body>
{%- block one %}{{ bar() }}{% endblock %}
{%- block two %}{{ bar() }}{% endblock %}
</body>
"""
g5_case('g5_self_base', {'base.html': BASE_SELF}, 'base.html', G5_CTX)
g5_case('g5_self_child', {'base.html': BASE_SELF, 'child.html': CHILD}, 'child.html', G5_CTX)

# 2b. self.NAME() at top level / inside another block (control: does self.x() work at all)
BASE_SELF_TOP = """\
{%- if false %}{%- block x %}<li>base x n={{ tick() }}</li>{%- endblock %}{% endif %}
<body>{{ self.x() }}|{% block one %}{{ self.x() }}{% endblock %}</body>
"""
g5_case('g5_self_toplevel_base', {'base.html': BASE_SELF_TOP}, 'base.html', G5_CTX)
g5_case('g5_self_toplevel_child', {'base.html': BASE_SELF_TOP, 'child.html': CHILD}, 'child.html', G5_CTX)

# 3. mechanism B: {% call %} with self.x() in the caller body
BASE_CALL = """\
{%- if false %}{%- block x %}<li>base x n={{ tick() }}</li>{%- endblock %}{% endif %}
{%- macro bar() %}<ul>{{ caller() }}</ul>{%- endmacro %}
<body>{% call bar() %}{{ self.x() }}{% endcall %}</body>
"""
g5_case('g5_callblock_base', {'base.html': BASE_CALL}, 'base.html', G5_CTX)

# 4. mechanism C: eager hoisting: set-capture before the macro
BASE_HOIST = """\
{%- set delim = ' >' %}
{%- set __mb_x %}{%- block x %}
  <li>base x v={{ v }} p={{ p }} delim={{ delim }} n={{ tick() }}</li>
  {%- endblock %}{% endset %}{%- macro bar(p='macro-arg') %}
<ul>
  {%- set v = 'macro-local' %}
  {{- __mb_x }}
</ul>
{%- endmacro %}
<body>
{%- block one %}{{ bar() }}{% endblock %}
{%- block two %}{{ bar() }}{% endblock %}
</body>
"""
g5_case('g5_hoist_base', {'base.html': BASE_HOIST}, 'base.html', G5_CTX)
g5_case('g5_hoist_child', {'base.html': BASE_HOIST, 'child.html': CHILD}, 'child.html', G5_CTX)
g5_case('g5_hoist_child_nocall', {'base.html': BASE_HOIST, 'child.html': CHILD_NOCALL}, 'child.html', G5_CTX)

# 5. mechanism D: lazy "macro becomes a block": body parked as a block in a dead branch,
#    call sites rewritten NAME() -> self.__m_NAME()
BASE_M2B = """\
{%- set delim = ' >' %}
{%- if false %}{%- block __m_bar %}
<ul>
  {%- set v = 'macro-local' %}
  {%- block x %}
  <li>base x v={{ v }} p={{ p }} delim={{ delim }} n={{ tick() }}</li>
  {%- endblock %}
</ul>
{%- endblock %}{% endif %}
<body>
{%- block one %}{{ self.__m_bar() }}{% endblock %}
{%- block two %}{{ self.__m_bar() }}{% endblock %}
</body>
"""
g5_case('g5_m2b_base', {'base.html': BASE_M2B}, 'base.html', G5_CTX)
g5_case('g5_m2b_child', {'base.html': BASE_M2B, 'child.html': CHILD}, 'child.html', G5_CTX)
g5_case('g5_m2b_child_nocall', {'base.html': BASE_M2B, 'child.html': CHILD_NOCALL}, 'child.html', G5_CTX)

# 6. alabaster's shape: the child calls the parent's macro from its own block (alabaster/layout.html:47)
CHILD_CALLS = """\
{%- extends "base.html" %}
{%- block one %}<div>{{ bar() }}</div>{% endblock %}
{%- block two %}{% endblock %}
{%- block x %}<li>child x n={{ tick() }}</li>{% endblock %}
"""
CHILD_CALLS_M2B = CHILD_CALLS.replace('{{ bar() }}', '{{ self.__m_bar() }}')
g5_case('g5_orig_childcalls', {'base.html': BASE_ORIG, 'child.html': CHILD_CALLS}, 'child.html', G5_CTX)
g5_case('g5_hoist_childcalls', {'base.html': BASE_HOIST, 'child.html': CHILD_CALLS}, 'child.html', G5_CTX)
g5_case('g5_m2b_childcalls', {'base.html': BASE_M2B, 'child.html': CHILD_CALLS_M2B}, 'child.html', G5_CTX)

# 7. a block inside a macro that is defined in the CHILD (user-template shape)
BASE_PLAIN = "<body>{% block one %}{% endblock %}</body>\n"
CHILD_OWN_MACRO = """\
{%- extends "base.html" %}
{%- macro mine() %}<i>{% block y %}child y{% endblock %}</i>{% endmacro %}
{%- block one %}{{ mine() }}{% endblock %}
"""
CHILD_OWN_MACRO_HOIST = """\
{%- extends "base.html" %}
{%- set __mb_y %}{% block y %}child y{% endblock %}{% endset %}{%- macro mine() %}<i>{{ __mb_y }}</i>{% endmacro %}
{%- block one %}{{ mine() }}{% endblock %}
"""
g5_case('g5_childmacro_orig', {'base.html': BASE_PLAIN, 'child.html': CHILD_OWN_MACRO}, 'child.html')
g5_case('g5_childmacro_hoist', {'base.html': BASE_PLAIN, 'child.html': CHILD_OWN_MACRO_HOIST}, 'child.html')

# 8. hoisted block that reads a variable set at top level AFTER the macro definition
BASE_LATE = """\
{%- macro bar() %}[{% block x %}late={{ late }}{% endblock %}]{% endmacro %}
{%- set late = 'set-after-macro' %}
<body>{{ bar() }}</body>
"""
BASE_LATE_HOIST = """\
{%- set __mb_x %}{% block x %}late={{ late }}{% endblock %}{% endset %}{%- macro bar() %}[{{ __mb_x }}]{% endmacro %}
{%- set late = 'set-after-macro' %}
<body>{{ bar() }}</body>
"""
g5_case('g5_late_orig', {'base.html': BASE_LATE}, 'base.html')
g5_case('g5_late_hoist', {'base.html': BASE_LATE_HOIST}, 'base.html')

# --- a block inside a false {% if %} of an overriding block (alabaster/layout.html:44-86)
BASE_DOC = """\
<html>
{%- block content %}
<div class="document">
  {%- block document %}
  <div class="basedoc">{% block body %} {% endblock %}</div>
  {%- endblock %}
</div>
{%- endblock %}
</html>
"""
MID_DOC = """\
{%- extends "base.html" %}
{%- block content %}
{%- if fixed|lower == 'true' %}
<div class="fixed">
  {%- block document %}
  <div class="middoc">
    {%- block relbar_top %}<nav>top</nav>{% endblock %}
    {% block body %} {% endblock %}
  </div>
  {%- endblock %}
</div>
{%- else %}
{{ super() }}
{%- endif %}
{%- endblock %}
"""
PAGE = """\
{%- extends "mid.html" %}
{% block body %}BODY{% endblock %}
"""
T3 = {'base.html': BASE_DOC, 'mid.html': MID_DOC, 'page.html': PAGE}
g5_case('q2_falseif_false', T3, 'page.html', {'fixed': False})
g5_case('q2_falseif_true', T3, 'page.html', {'fixed': 'true'})
g5_case('q2_falseif_mid_only', T3, 'mid.html', {'fixed': False})

# dead old-style sidebar branch after hoisting: blocks in an else branch that never runs
BASE_DEAD = """\
{%- set __mb_sidebartoc %}{%- block sidebartoc %}
{%- include "localtoc.html" %}
{%- endblock %}{% endset %}{%- macro sidebar() %}
  {%- if sidebars != None %}
    {%- for t in sidebars %}
    {%- include t %}
    {%- endfor %}
  {%- else %}
    {{- __mb_sidebartoc }}
  {%- endif %}
{%- endmacro %}
<body>{{ sidebar() }}</body>
"""
BASE_DEAD_ORIG = """\
{%- macro sidebar() %}
  {%- if sidebars != None %}
    {%- for t in sidebars %}
    {%- include t %}
    {%- endfor %}
  {%- else %}
    {%- block sidebartoc %}
    {%- include "localtoc.html" %}
    {%- endblock %}
  {%- endif %}
{%- endmacro %}
<body>{{ sidebar() }}</body>
"""
SB = {'localtoc.html': '<toc/>', 'a.html': '<a/>'}
g5_case('q2_dead_orig_new', {'base.html': BASE_DEAD_ORIG, **SB}, 'base.html', {'sidebars': ['a.html']})
g5_case('q2_dead_orig_old', {'base.html': BASE_DEAD_ORIG, **SB}, 'base.html', {'sidebars': None})
g5_case('q2_dead_hoist_new', {'base.html': BASE_DEAD, **SB}, 'base.html', {'sidebars': ['a.html']})
g5_case('q2_dead_hoist_old', {'base.html': BASE_DEAD, **SB}, 'base.html', {'sidebars': None})
# child overrides an old-style block (classic-theme style) with super()
CHILD_DEAD = '{% extends "base.html" %}{% block sidebartoc %}<mine>{{ super() }}</mine>{% endblock %}'
g5_case('q2_dead_orig_old_child', {'base.html': BASE_DEAD_ORIG, 'child.html': CHILD_DEAD, **SB}, 'child.html', {'sidebars': None})
g5_case('q2_dead_hoist_old_child', {'base.html': BASE_DEAD, 'child.html': CHILD_DEAD, **SB}, 'child.html', {'sidebars': None})


# --- 9. macro-with-block defined in an extending template: the m2b alternative
CHILD_OWN_MACRO_M2B = """\
{%- extends "base.html" %}
{%- if false %}{% block __m_mine %}<i>{% block y %}child y{% endblock %}</i>{% endblock %}{% endif %}
{%- block one %}{{ self.__m_mine() }}{% endblock %}
"""
g5_case('g5_childmacro_m2b', {'base.html': BASE_PLAIN, 'child.html': CHILD_OWN_MACRO_M2B}, 'child.html')

# --- 10. agogo's shape: the child defines its own macro whose blocks carry the names of blocks
#     that sit in the ROOT template's macro (agogo/layout.html:27-41 over basic/layout.html:56,65)
ROOT_AG = """\
{%- macro sidebar() %}[root {% block sidebartoc %}root toc{% endblock %}]{% endmacro %}
<body>{% block content %}{{ sidebar() }}{% endblock %}</body>
"""
ROOT_AG_HOIST = """\
{%- set __mb_sidebartoc %}{% block sidebartoc %}root toc{% endblock %}{% endset %}{%- macro sidebar() %}[root {{ __mb_sidebartoc }}]{% endmacro %}
<body>{% block content %}{{ sidebar() }}{% endblock %}</body>
"""
CHILD_AG = """\
{%- extends "base.html" %}
{%- macro ag() %}<ag>{% block sidebartoc %}agogo toc n={{ tick() }}{% endblock %}</ag>{% endmacro %}
{%- block content %}{{ ag() }}{{ ag() }}{% endblock %}
"""
CHILD_AG_HOIST = """\
{%- extends "base.html" %}
{%- set __mb_sidebartoc %}{% block sidebartoc %}agogo toc n={{ tick() }}{% endblock %}{% endset %}{%- macro ag() %}<ag>{{ __mb_sidebartoc }}</ag>{% endmacro %}
{%- block content %}{{ ag() }}{{ ag() }}{% endblock %}
"""
g5_case('g5_agogo_orig', {'base.html': ROOT_AG, 'child.html': CHILD_AG}, 'child.html')
g5_case('g5_agogo_hoist', {'base.html': ROOT_AG_HOIST, 'child.html': CHILD_AG_HOIST}, 'child.html')

# --- 11. m2b limits: a call site inside an included template, and a macro with arguments
BASE_M2B_INC = """\
{%- if false %}{% block __m_bar %}<ul>{% block x %}base x{% endblock %}</ul>{% endblock %}{% endif %}
<body>{% include "inc.html" %}</body>
"""
BASE_ORIG_INC = """\
{%- macro bar() %}<ul>{% block x %}base x{% endblock %}</ul>{% endmacro %}
<body>{% include "inc.html" %}</body>
"""
g5_case('g5_orig_call_from_include', {'base.html': BASE_ORIG_INC, 'inc.html': '{{ bar() }}'}, 'base.html')
g5_case('g5_m2b_call_from_include', {'base.html': BASE_M2B_INC, 'inc.html': '{{ self.__m_bar() }}'}, 'base.html')
BASE_HOIST_INC = """\
{%- set __mb_x %}{% block x %}base x{% endblock %}{% endset %}{%- macro bar() %}<ul>{{ __mb_x }}</ul>{% endmacro %}
<body>{% include "inc.html" %}</body>
"""
g5_case('g5_hoist_call_from_include', {'base.html': BASE_HOIST_INC, 'inc.html': '{{ bar() }}'}, 'base.html')

# --- 12. side effects: warning()/accesskey() inside a macro-internal block
BASE_SIDE = """\
{%- macro bar() %}<{% block x %}{{ accesskey('I') }}{% endblock %}>{% endmacro %}
{{ accesskey('I') }}|{{ bar() }}
"""
BASE_SIDE_HOIST = """\
{%- set __mb_x %}{% block x %}{{ accesskey('I') }}{% endblock %}{% endset %}{%- macro bar() %}<{{ __mb_x }}>{% endmacro %}
{{ accesskey('I') }}|{{ bar() }}
"""
g5_case('g5_side_orig', {'base.html': BASE_SIDE}, 'base.html')
g5_case('g5_side_hoist', {'base.html': BASE_SIDE_HOIST}, 'base.html')

# ==== The constructs a user template may use. Each case is one template `t`,
# plus the templates it loads.

Q4_CTX = {
    's': 'Hello/World.rst', 'sp': '  pad  ', 'n': 3, 'f': 2.5, 'xs': ['b', 'a', 'c'], 'ns': [3, 1, 2],
    'd': {'zeta': 1, 'alpha': 2}, 'none': None, 't': True, 'html': '<b>x & y</b>', 'rows': [{'k': 'a', 'v': 1}, {'k': 'b', 'v': 2}, {'k': 'a', 'v': 3}],
    'tree': [{'t': 'a', 'c': [{'t': 'a1', 'c': []}]}, {'t': 'b', 'c': []}], 'empty': [], 'count': 2, 'one': 1,
}


def q4_case(name, template, extra=None, ctx=None):
    add_case(name, {'t': template, **(extra or {})}, 't', Q4_CTX if ctx is None else ctx)


def q4_expr(name, e):
    q4_case(name, '{{ ' + e + ' }}')


# ---- A. Python methods called on values
for meth, e in [
    ('startswith', "s.startswith('Hello')"), ('endswith', "s.endswith('.rst')"), ('lower', 's.lower()'),
    ('upper', 's.upper()'), ('strip', 'sp.strip()'), ('rstrip_arg', "s.rstrip('t')"), ('lstrip', 'sp.lstrip()'),
    ('split', "s.split('/')"), ('split_index', "s.split('/')[0]"), ('rsplit', "s.rsplit('.', 1)[0]"),
    ('replace', "s.replace('/', '-')"), ('format', "'{}-{}'.format(n, s)"), ('format_named', "'{a}'.format(a=n)"),
    ('join', "', '.join(xs)"), ('title', 's.title()'), ('capitalize', 's.capitalize()'), ('find', "s.find('W')"),
    ('count', "s.count('l')"), ('isdigit', "'12'.isdigit()"), ('splitlines', "'a\\nb'.splitlines()"),
    ('partition', "s.partition('/')[2]"), ('zfill', "'7'.zfill(3)"), ('encode', "s.encode('utf-8')"),
]:
    q4_expr(f'A_str_{meth}', e)
q4_expr('A_str_percent_tuple', "'%s-%s' % (n, s)")
q4_expr('A_str_percent_single', "'%s!' % s")
q4_expr('A_str_percent_dict', "'%(a)s' % {'a': n}")
q4_expr('A_str_mul', "'ab' * n")
q4_expr('A_str_in', "'World' in s")
q4_expr('A_str_index', 's[0]')
q4_expr('A_str_slice', 's[:5]')
q4_expr('A_str_slice_neg', 's[-4:]')
q4_expr('A_str_reverse_slice', 's[::-1]')
q4_expr('A_str_plus', "s + '!'")
q4_expr('A_str_plus_int', "'n=' + n")
q4_expr('A_str_tilde_int', "'n=' ~ n")
for meth, e in [('items', 'd.items()|list'), ('keys', 'd.keys()|list'), ('values', 'd.values()|list'),
                ('get', "d.get('zeta')"), ('get_default', "d.get('nope', 'dflt')"), ('get_missing', "d.get('nope')"),
                ('subscript', "d['zeta']"), ('attr', 'd.zeta'), ('in', "'zeta' in d"), ('length', 'd|length'),
                ('print', 'd'), ('copy', 'd.copy()'), ('setdefault', "d.setdefault('q', 1)")]:
    q4_expr(f'A_dict_{meth}', e)
q4_case('A_dict_for_items', '{% for k, v in d.items() %}{{ k }}={{ v }};{% endfor %}')
q4_case('A_dict_for_keys', '{% for k in d %}{{ k }};{% endfor %}')
for meth, e in [('index', "xs.index('a')"), ('count', "xs.count('a')"), ('neg_index', 'xs[-1]'), ('slice', 'xs[1:]'),
                ('print', 'xs'), ('plus', "xs + ['z']"), ('in', "'a' in xs"), ('copy', 'xs.copy()')]:
    q4_expr(f'A_list_{meth}', e)
q4_case('A_list_append_set', "{% set acc = [] %}{% set _ = acc.append(1) %}{{ acc }}")
q4_case('A_list_pop', "{% set acc = [1, 2] %}{% set _ = acc.pop() %}{{ acc }}")
q4_case('A_dict_update_set', "{% set acc = {} %}{% set _ = acc.update({'a': 1}) %}{{ acc }}")

# ---- B. statements
q4_case('B_do', "{% set acc = [] %}{% do acc.append(1) %}{{ acc }}")
q4_case('B_trans_plain', '{% trans %}Hello world{% endtrans %}')
q4_case('B_trans_var', '{% trans %}Hello {{ s }}!{% endtrans %}')
q4_case('B_trans_bound', '{% trans who=s|upper %}Hello {{ who }}!{% endtrans %}')
q4_case('B_trans_trimmed', '{% trans trimmed %}\n  Hello\n  world\n{% endtrans %}')
q4_case('B_trans_percent', '{% trans %}100% of %s{% endtrans %}')
q4_case('B_trans_percent_var', '{% trans %}100% of {{ s }}{% endtrans %}')
q4_case('B_trans_html', '{% trans %}<a href="{{ s }}">Download</a>{% endtrans %}')
q4_case('B_trans_pluralize_one', '{% trans count=one %}{{ count }} item{% pluralize %}{{ count }} items{% endtrans %}')
q4_case('B_trans_pluralize_many', '{% trans count=count %}{{ count }} item{% pluralize %}{{ count }} items{% endtrans %}')
q4_case('B_trans_pluralize_named', '{% trans a=s, n=count %}{{ a }}: one{% pluralize n %}{{ a }}: {{ n }}{% endtrans %}')
q4_case('B_trans_context', '{% trans "menu" %}Open{% endtrans %}')
q4_case('B_trans_ws_control', 'a {%- trans -%}  Hello  {%- endtrans -%} b')
q4_case('B_with', '{% with a = 1, b = n %}{{ a + b }}{% endwith %}{{ a }}')
q4_case('B_set_block', '{% set cap %}<i>{{ s }}</i>{% endset %}{{ cap|upper }}')
q4_case('B_set_block_filter', '{% set cap | upper %}abc{% endset %}{{ cap }}')
q4_case('B_set_tuple', '{% set a, b = 1, 2 %}{{ a }}{{ b }}')
q4_case('B_filter_block', '{% filter upper %}abc {{ s }}{% endfilter %}')
q4_case('B_call_block', '{% macro box(t) %}<div title="{{ t }}">{{ caller() }}</div>{% endmacro %}{% call box("x") %}body {{ n }}{% endcall %}')
q4_case('B_call_block_args', '{% macro each(xs) %}{% for x in xs %}{{ caller(x) }}{% endfor %}{% endmacro %}{% call(x) each(xs) %}[{{ x }}]{% endcall %}')
q4_case('B_raw', '{% raw %}{{ not_a_var }} {% trans %}{% endraw %}')
q4_case('B_autoescape_block', '{% autoescape true %}{{ html }}{% endautoescape %}|{{ html }}')
q4_case('B_import_as', '{% import "m" as m %}{{ m.f(2) }}', {'m': '{% macro f(x) %}<{{ x * 2 }}>{% endmacro %}'})
q4_case('B_from_import', '{% from "m" import f %}{{ f(2) }}', {'m': '{% macro f(x) %}<{{ x * 2 }}>{% endmacro %}'})
q4_case('B_from_import_as', '{% from "m" import f as g, v %}{{ g(2) }}{{ v }}', {'m': '{% macro f(x) %}<{{ x * 2 }}>{% endmacro %}{% set v = 7 %}'})
q4_case('B_import_with_context', '{% import "m" as m with context %}{{ m.f() }}', {'m': '{% macro f() %}<{{ n }}>{% endmacro %}'})
q4_case('B_import_sees_context_default', '{% import "m" as m %}{{ m.f() }}', {'m': '{% macro f() %}<{{ n }}>{% endmacro %}'})
q4_case('B_include', 'a{% include "i" %}b', {'i': '[{{ n }}]'})
q4_case('B_include_without_context', 'a{% include "i" without context %}b', {'i': '[{{ n }}]'})
q4_case('B_include_with_context', 'a{% include "i" with context %}b', {'i': '[{{ n }}]'})
q4_case('B_include_ignore_missing', 'a{% include "nope" ignore missing %}b')
q4_case('B_include_ignore_missing_without_context', 'a{% include "nope" ignore missing without context %}b')
q4_case('B_include_list', 'a{% include ["nope", "i"] %}b', {'i': '[{{ n }}]'})
q4_case('B_include_sees_set', '{% set loc = 5 %}{% include "i" %}', {'i': '[{{ loc }}]'})
q4_case('B_include_sees_loopvar', '{% for x in xs %}{% include "i" %}{% endfor %}', {'i': '[{{ x }}]'})
q4_case('B_break', '{% for x in xs %}{% if x == "a" %}{% break %}{% endif %}{{ x }}{% endfor %}')
q4_case('B_continue', '{% for x in xs %}{% if x == "a" %}{% continue %}{% endif %}{{ x }}{% endfor %}')
q4_case('B_block_scoped', '{% for x in xs %}{% block item scoped %}[{{ x }}]{% endblock %}{% endfor %}')
q4_case('B_block_unscoped_in_for', '{% for x in xs %}{% block item %}[{{ x }}]{% endblock %}{% endfor %}')
q4_case('B_block_sees_outer_set', '{% block outer %}{% set loc = "L" %}{% block inner %}[{{ loc }}]{% endblock %}{% endblock %}')
q4_case('B_block_required', '{% extends "p" %}{% block need %}ok{% endblock %}', {'p': '<{% block need required %}{% endblock %}>'})
q4_case('B_endblock_name', '{% block a %}x{% endblock a %}')
q4_case('B_for_else', '{% for x in empty %}{{ x }}{% else %}none{% endfor %}')
q4_case('B_for_if', '{% for x in ns if x > 1 %}{{ x }}{% endfor %}')
q4_case('B_for_recursive', '{% for i in tree recursive %}<{{ i.t }}{% if i.c %}{{ loop(i.c) }}{% endif %}>{% endfor %}')
q4_case('B_for_unpack', '{% for a, (b, c) in [(1, (2, 3))] %}{{ a }}{{ b }}{{ c }}{% endfor %}')
q4_case('B_for_range', '{% for i in range(3) %}{{ i }}{% endfor %}')
q4_case('B_macro_defaults', '{% macro f(a, b=2) %}{{ a }}-{{ b }}{% endmacro %}{{ f(1) }}|{{ f(1, b=3) }}|{{ f(a=5) }}')
q4_case('B_macro_varargs', '{% macro f() %}{{ varargs|join(",") }}{% endmacro %}{{ f(1, 2) }}')
q4_case('B_macro_kwargs', '{% macro f() %}{{ kwargs|dictsort|join(",") }}{% endmacro %}{{ f(a=1) }}')
q4_case('B_macro_name_attr', '{% macro f(a) %}{% endmacro %}{{ f.name }}')
q4_case('B_namespace', '{% set ns2 = namespace(n=0) %}{% for x in xs %}{% set ns2.n = ns2.n + 1 %}{% endfor %}{{ ns2.n }}')
q4_case('B_set_in_for_leaks', '{% set tot = 0 %}{% for x in ns %}{% set tot = tot + x %}{% endfor %}{{ tot }}')
q4_case('B_elif', '{% if n == 1 %}a{% elif n == 3 %}b{% else %}c{% endif %}')
q4_case('B_line_comment_hash', '## not a comment\n{{ n }}')
q4_case('B_extends_dynamic', '{% extends parent %}{% block b %}child{% endblock %}', {'p': '<{% block b %}{% endblock %}>'}, {'parent': 'p'})
q4_case('B_extends_conditional', '{% if t %}{% extends "p" %}{% endif %}{% block b %}child{% endblock %}', {'p': '<{% block b %}{% endblock %}>'})
q4_case('B_super', '{% extends "p" %}{% block b %}[{{ super() }}]{% endblock %}', {'p': '<{% block b %}base{% endblock %}>'})
q4_case('B_super_super', '{% extends "m" %}{% block b %}[{{ super.super() }}]{% endblock %}',
     {'m': '{% extends "p" %}{% block b %}mid{% endblock %}', 'p': '<{% block b %}base{% endblock %}>'})
q4_case('B_super_twice', '{% extends "p" %}{% block b %}{{ super() }}{{ super() }}{% endblock %}', {'p': '<{% block b %}base{% endblock %}>'})
q4_case('B_super_in_set', '{% extends "p" %}{% block b %}{% set x = super() %}{{ x|upper }}{% endblock %}', {'p': '<{% block b %}base{% endblock %}>'})
q4_case('B_self_block', '{% block a %}x{% endblock %}|{{ self.a() }}')
q4_case('B_child_toplevel_set', '{% extends "p" %}{% set title = "T" %}', {'p': '<{{ title }}>'})
q4_case('B_child_macro_used_in_block', '{% extends "p" %}{% macro f() %}M{% endmacro %}{% block b %}{{ f() }}{% endblock %}', {'p': '<{% block b %}{% endblock %}>'})
q4_case('B_output_outside_blocks_in_child', '{% extends "p" %}IGNORED{% block b %}x{% endblock %}', {'p': '<{% block b %}{% endblock %}>'})

# ---- C. loop attributes
for attr in ['index', 'index0', 'revindex', 'revindex0', 'first', 'last', 'length', 'depth', 'depth0']:
    q4_case(f'C_loop_{attr}', '{% for x in xs %}{{ loop.' + attr + ' }},{% endfor %}')
q4_case('C_loop_cycle', '{% for x in xs %}{{ loop.cycle("odd", "even") }},{% endfor %}')
q4_case('C_loop_previtem', '{% for x in xs %}{{ loop.previtem }},{% endfor %}')
q4_case('C_loop_nextitem', '{% for x in xs %}{{ loop.nextitem }},{% endfor %}')
q4_case('C_loop_changed', '{% for r in rows %}{% if loop.changed(r.k) %}{{ r.k }}{% endif %}{% endfor %}')
q4_case('C_loop_outer', '{% for x in xs %}{% set outer = loop %}{% for y in ns %}{{ outer.index }}{{ loop.index }} {% endfor %}{% endfor %}')

# ---- D. filters (every Jinja2 3.1 builtin) and tests
FILTERS = {
    'abs': '(-n)|abs', 'attr': 'd|attr("zeta")', 'batch': 'ns|batch(2)|list', 'capitalize': 's|capitalize',
    'center': '"ab"|center(6)', 'count': 'xs|count', 'd': 'undefined_name|d("x")', 'default': 'undefined_name|default("x")',
    'default_boolean': '""|default("x", true)', 'dictsort': 'd|dictsort', 'e': 'html|e', 'escape': 'html|escape',
    'filesizeformat': '123456|filesizeformat', 'first': 'xs|first', 'float': '"2.5"|float', 'forceescape': 'html|forceescape',
    'format': '"%s-%s"|format(n, s)', 'groupby': 'rows|groupby("k")|list', 'indent': '"a\\nb"|indent(2)', 'int': '"42"|int',
    'int_bad': '"x"|int', 'items': 'd|items|list', 'join': 'xs|join(", ")', 'join_attr': 'rows|join(",", attribute="k")',
    'last': 'xs|last', 'length': 'xs|length', 'list': 's[:3]|list', 'lower': 's|lower', 'map_attr': 'rows|map(attribute="k")|list',
    'map_filter': 'xs|map("upper")|list', 'max': 'ns|max', 'min': 'ns|min', 'pprint': 'xs|pprint', 'random': '[5]|random',
    'reject': 'ns|reject("odd")|list', 'rejectattr': 'rows|rejectattr("k", "eq", "a")|list', 'replace': 's|replace("/", "-")',
    'reverse': 'xs|reverse|list', 'reverse_str': 's|reverse', 'round': 'f|round', 'round_2': '2.675|round(2)', 'safe': 'html|safe',
    'select': 'ns|select("odd")|list', 'selectattr': 'rows|selectattr("k", "eq", "a")|list', 'slice': 'ns|slice(2)|list',
    'sort': 'xs|sort', 'sort_attr': 'rows|sort(attribute="v", reverse=true)|map(attribute="v")|list', 'string': 'n|string',
    'striptags': 'html|striptags', 'sum': 'ns|sum', 'sum_attr': 'rows|sum(attribute="v")', 'title': 's|title', 'tojson': 'd|tojson',
    'trim': 'sp|trim', 'truncate': 's|truncate(8)', 'unique': '[1, 1, 2]|unique|list', 'upper': 's|upper',
    'urlencode': '"a b&c/d"|urlencode', 'urlize': '"see https://example.org now"|urlize', 'wordcount': '"a b c"|wordcount',
    'wordwrap': '"aaa bbb ccc"|wordwrap(7)', 'xmlattr': '{"class": "x", "id": none}|xmlattr',
}
for name, e in FILTERS.items():
    q4_expr(f'D_filter_{name}', e)
TESTS = {
    'boolean': 't is boolean', 'callable': 'range is callable', 'defined': 's is defined', 'divisibleby': 'n is divisibleby(3)',
    'eq': 'n is eq(3)', 'equalto': 'n is equalto(3)', 'escaped': 'html is escaped', 'even': 'n is even', 'false': 't is false',
    'filter': '"upper" is filter', 'float': 'f is float', 'ge': 'n is ge(3)', 'gt': 'n is gt(2)', 'in': 'n is in([1, 3])',
    'integer': 'n is integer', 'iterable': 'xs is iterable', 'iterable_str': 's is iterable', 'le': 'n is le(3)', 'lower': '"a" is lower',
    'lt': 'n is lt(4)', 'mapping': 'd is mapping', 'ne': 'n is ne(4)', 'none': 'none is none', 'number': 'n is number',
    'odd': 'n is odd', 'sameas': 't is sameas(true)', 'sequence': 'xs is sequence', 'sequence_str': 's is sequence',
    'string': 's is string', 'test': '"odd" is test', 'true': 't is true', 'undefined': 'nope is undefined', 'upper': '"A" is upper',
    'not_defined': 'nope is not defined',
}
for name, e in TESTS.items():
    q4_expr(f'D_test_{name}', e)
GLOBALS = {'range': 'range(1, 4)|list', 'dict': 'dict(a=1)', 'lipsum': 'lipsum(1)|length > 10', 'cycler': 'cycler("a", "b").next()',
           'joiner': 'joiner(",")()', 'namespace': 'namespace(a=1).a'}
for name, e in GLOBALS.items():
    q4_expr(f'D_global_{name}', e)

# ---- E. whitespace control
q4_case('E_ws_block_both', 'a \n {%- if t -%} \n b \n {%- endif -%} \n c')
q4_case('E_ws_var_both', 'a \n {{- n -}} \n c')
q4_case('E_ws_comment_both', 'a \n {#- x -#} \n c')
q4_case('E_ws_plus', 'a\n  {%+ if t %}b{% endif +%}\nc')
q4_case('E_ws_trailing_newline', 'a\n')
q4_case('E_ws_two_trailing_newlines', 'a\n\n')

# ---- F. expressions
for name, e in {
    'tilde': 's ~ n', 'floordiv': '7 // 2', 'div': '7 / 2', 'mod': '7 % 3', 'pow': '2 ** 10', 'neg': '-n', 'chained_cmp': '1 < n < 5',
    'in_list': 'n in [1, 3]', 'not_in': 'n not in [1, 2]', 'inline_if': '"y" if t else "n"', 'inline_if_no_else': '"y" if not t',
    'and_value': 's and n', 'or_value': 'empty or "dflt"', 'not': 'not t', 'none_lower': 'none', 'none_upper': 'None',
    'true_upper': 'True', 'true_lower': 'true', 'implicit_concat': '"a" "b"', 'tuple_literal': '(1, 2)', 'tuple_single': '(1,)',
    'dict_literal': "{'a': 1, 'b': [1, 2]}", 'list_literal': '[1, "a", none, true, 2.5]', 'float_print': 'f', 'float_whole': '4 / 2',
    'float_exp': '1e20', 'big_int': '2 ** 70', 'int_div_print': '10 // 3', 'undefined_print': 'nope',
    'undefined_attr': 'nope.attr', 'none_attr': 'none.attr', 'attr_missing': 'd.nope', 'attr_missing_default': 'd.nope|default("x")',
    'str_compare': '"a" < "b"', 'list_eq': 'xs == ["b", "a", "c"]', 'string_escape': '"a\\tb\\u00e9"', 'single_quote_str': "'it''s'",
    'filter_chain': 's|lower|replace("/", "-")|upper', 'filter_on_literal': '"abc"|upper', 'test_negated': 'n is not none',
    'call_kwargs': 'dict(a=1, b=2)|length', 'subscript_var': 'd[xs[1] ~ "lpha"]', 'slice_step': 'ns[::2]', 'len_str': 's|length',
    'bool_print': 't', 'bool_lower': 't|lower', 'none_print_default': 'none|default("x")', 'int_plus_float': 'n + f',
    'str_int_cmp': 'n == "3"', 'float_round_print': '(0.1 + 0.2)', 'mul_float': '1.1 * 3',
}.items():
    q4_expr(f'F_{name}', e)


# ==== Failures: what is unknown, missing or malformed.


def misc_case(name, template, ctx=None, extra=None):
    add_case(name, {'t': template, **(extra or {})}, 't', ctx or {'s': 'abc'})


misc_case('M_warn_undefined_global', "{{ warn('deprecated') }}")  # basic/defindex.html:2
misc_case('M_unknown_filter_live', '{{ s|nope }}')
misc_case('M_unknown_filter_dead_branch', '{% if false %}{{ s|nope }}{% endif %}ok')
misc_case('M_unknown_test_dead_branch', '{% if false %}{{ s is nope }}{% endif %}ok')
misc_case('M_unknown_function_dead_branch', '{% if false %}{{ nope() }}{% endif %}ok')
misc_case('M_unknown_method_dead_branch', "{% if false %}{{ s.startswith('a') }}{% endif %}ok")
misc_case('M_unknown_method_live', "{{ s.startswith('a') }}")
misc_case('M_unknown_tag', '{% frobnicate %}')
misc_case('M_block_in_macro_dead', '{% macro m() %}{% block b %}x{% endblock %}{% endmacro %}ok')
misc_case('M_trans_dead_branch', '{% if false %}{% trans %}x{% endtrans %}{% endif %}ok')
misc_case('M_missing_include', '{% include "nope.html" %}')
misc_case('M_missing_extends', '{% extends "nope.html" %}')
misc_case('M_undefined_call', '{{ undefined_fn() }}')
misc_case('M_duplicate_block', '{% block a %}{% endblock %}{% block a %}{% endblock %}')
misc_case('M_unclosed_block', '{% block a %}x')
misc_case('M_style_undefined', '{{ style }}|{{ style.x }}')
misc_case('M_do_function_call', '{% do tick() %}{{ tick() }}')
misc_case('M_do_expression', '{% do 1 + 1 %}ok')
misc_case('M_block_in_call_body', '{% macro m() %}<{{ caller() }}>{% endmacro %}{% call m() %}{% block b %}x{% endblock %}{% endcall %}')
misc_case('M_block_in_call_body_child', '{% extends "p" %}{% block b %}child{% endblock %}',
     extra={'p': '{% macro m() %}<{{ caller() }}>{% endmacro %}{% call m() %}{% block b %}x{% endblock %}{% endcall %}'})

# ==== Sphinx's filters and globals, and the values Python prints.

# genindex-shaped entries: (key, [(name, (links, subitems, category_key))])  -> slice_index weighs 1 + len(value[1][1])
ENTRIES = [
    ('alpha', ([('', 'a.html#x')], [('sub one', [('', 'a.html#y')]), ('sub two', [('', 'a.html#z')])], None)),
    ('beta', ([('', 'b.html#x')], [], None)),
    ('gamma', ([('', 'c.html#x')], [], None)),
    ('delta', ([('', 'd.html#x')], [('sub', [('', 'd.html#y')])], None)),
    ('epsilon', ([('', 'e.html#x')], [], None)),
]
APPENDED_CTX = {'d': {'zeta': 1, 'alpha': 2}, 'n': 3, 's': 'Hello/World.rst', 'none': None, 't': True,
       'entries': ENTRIES, 'copyright': ('2019, First', '2020, Second'), 'one': ('only',), 'empty': (),
       'nested': [('a', 1), {'k': ('x', 2.5)}], 'title': '&lt;no title&gt; <b>x</b> &amp;amp; &notit; <!-- c -->y',
       'm': Markup('<b>safe</b>'), 'plain': '<b>plain</b>', 'pagename': 'guide/intro', 'file_suffix': '.html'}
APPENDED_CASES = [
    ('s_tobool', "{{ 'True'|tobool }}|{{ 'yes'|tobool }}|{{ 'ON'|tobool }}|{{ '1'|tobool }}|{{ 'no'|tobool }}|{{ ''|tobool }}|{{ 0|tobool }}|{{ 2|tobool }}|{{ none|tobool }}|{{ nope|tobool }}|{{ [0]|tobool }}|{{ []|tobool }}"),
    ('s_toint', "{{ '42'|toint }}|{{ ' 7 '|toint }}|{{ 'x'|toint }}|{{ '1_000'|toint }}|{{ 3.9|toint }}|{{ t|toint }}|{{ '-5'|toint }}|{{ ''|toint }}"),
    ('s_todim', "{{ none|todim }}|{{ 0|todim }}|{{ '0'|todim }}|{{ '00'|todim }}|{{ 230|todim }}|{{ '230'|todim }}|{{ '80%'|todim }}|{{ 'none'|todim }}|{{ ''|todim }}|{{ '-1'|todim }}|{{ 2.5|todim }}"),
    ('s_slice_index_2', "{% for column in entries|slice_index(2) %}[{% for e in column %}{{ e[0] }},{% endfor %}]{% endfor %}"),
    ('s_slice_index_3', "{% for column in entries|slice_index(3) %}[{% for e in column %}{{ e[0] }},{% endfor %}]{% endfor %}"),
    ('s_slice_index_1', "{% for column in entries|slice_index(1) %}[{% for e in column %}{{ e[0] }},{% endfor %}]{% endfor %}"),
    ('s_accesskey', "{{ accesskey('I') }}|{{ accesskey('I') }}|{{ accesskey('') }}|{{ accesskey('N') }}|{{ accesskey('N') }}"),
    ('s_idgen', "{% set g = idgen() %}{{ g.current() }}{{ g.next() }}{{ g.next() }}{{ g.current() }}{% set h = idgen() %}{{ h.next() }}"),
    ('s_warning', "a{{ warning('careful') }}b"),
    ('s_gettext', "{{ _('Search') }}|{{ gettext('x') }}|{{ ngettext('one', 'many', 1) }}|{{ ngettext('one', 'many', 2) }}|{{ ngettext('one', 'many', 0) }}|{{ pgettext('ctx', 'm') }}|{{ npgettext('ctx', 'one', 'many', 3) }}|{{ npgettext('ctx', 'one', 'many', 1) }}"),
    ('s_tuple_print', "&#169;{{ copyright }}.|{{ one }}|{{ empty }}|{{ nested }}"),
    ('s_tuple_iter', "{% for line in copyright %}{{ line }}{% if not loop.last %}<br/>{% endif %}{% endfor %}|{{ copyright|length }}|{{ copyright[0] }}|{{ copyright is iterable and copyright is not string }}|{{ empty is iterable }}"),
    ('s_float_repr', "{{ 1e16 }}|{{ 1e-5 }}|{{ 0.1 }}|{{ 100.0 }}|{{ 1.5e300 }}|{{ [0.5, 1e20] }}|{{ 3 / 2 }}|{{ 1e15 }}"),
    ('s_str_in_container', '''{{ ["it's", 'a"b', "x\\ny", "é", "both'\\""] }}|{{ {"k": "it's"} }}'''),
    ('s_none_bool_in_container', "{{ [none, true, false, 1, 'a'] }}|{{ {'a': none} }}|{{ none }}|{{ true }}"),
    ('s_markup_e', "{{ m|e }}|{{ plain|e }}|{{ m }}|{{ (m|e) ~ plain }}|{{ plain|e|e }}"),
    ('s_striptags_entities', "{{ title|striptags|e }}|{{ title|striptags }}"),
    ('s_dict_items_tuple', "{{ d.items()|list }}|{% for pair in d.items() %}{{ pair }}{% endfor %}|{{ d.items()|first }}"),
    ('r23_crlf_source', "a\r\n{% if t %}b{% endif %}\r\nc\rd\r\n"),
    ('r23_crlf_in_trans', "{% trans trimmed %}\r\n  Hello\r\n  world\r\n{% endtrans %}"),
    ('x4_call_inside_macro', "{% macro inner() %}<{% block b %}x{% endblock %}>{% endmacro %}{% macro outer() %}[{{ inner() }}]{% endmacro %}{{ outer() }}"),
    ('x4_child_defines_sidebar', '{% extends "base" %}{% macro sidebar() %}mine{% endmacro %}{% block c %}{{ sidebar() }}{% endblock %}', {'base': '<{% block c %}{% endblock %}>'}),
    ('n15_from_import', '{% from "m" import f %}{{ f() }}', {'m': '{% macro f() %}<{{ n }}>{% endmacro %}'}),
    ('f14_include_without_context_expr', 'a{% include name without context %}b{%- include "i" ignore missing without context -%} c', {'i': '[{{ n }}|{{ accesskey("Q") }}]'}),
    ('s_trans_unreferenced_var', "{% trans x=n %}plain{% endtrans %}"),
    ('s_trans_pluralize_first_var', "{% trans a=n, b=one %}{{ a }} thing{% pluralize %}{{ a }} things{% endtrans %}"),
    ('s_trans_call_count', "{% trans count=d|length %}{{ count }} key{% pluralize %}{{ count }} keys{% endtrans %}"),
    ('s_debug_is_text', "{{ debug() is string }}"),
    ('s_title_filter', "{{ 'hello wORLD/foo-bar (baz) [q] <z> x{y}'|title }}"),
    ('s_sequence_test', "{{ s is sequence }}|{{ d is sequence }}|{{ [1] is sequence }}|{{ copyright is sequence }}|{{ 3 is sequence }}|{{ none is sequence }}|{{ nope is sequence }}"),
]
for name, template, *extra in APPENDED_CASES:
    ctx = {**APPENDED_CTX, 'name': 'i'} if name.startswith('f14') else APPENDED_CTX
    add_case(name, {'t': template, **(extra[0] if extra else {})}, 't', ctx)

# ==== Constructs found while the preprocessing was written: name, templates
# with the entry first.

BLOCK_MACRO = '{% macro box() %}[{% block b %}x{% endblock %}]{% endmacro %}'
BOX_AND_PLAIN = BLOCK_MACRO + '{% macro plain() %}P{% endmacro %}'
KID = {'k': '{% extends "m" %}', 'm': BOX_AND_PLAIN}
P_AND_Q = {'p': '{% macro f() %}<p>{% endmacro %}', 'q': '{% macro f() %}<q>{% endmacro %}'}
PARENT = '<{% block y %}p{% endblock %}>'
SAFE = Markup('<b>safe</b>')
COPYRIGHT = ('2019, First', '2020, Second')
# The first half of what basic/layout.html asks.
COPYRIGHT_LINES = '{% if copyright is iterable %}y{% else %}n{% endif %}'
TESTED = {'text': 'ab', 'capitals': 'AB', 'list': ['a'], 'tuple': ('a',), 'dict': {'a': 1}, 'none': None, 'm': SAFE}


def tests_of(test):
    values = "text capitals '' list [] tuple dict m nope 3 2.5 true false none".split()
    return '|'.join(f'{{{{ {value} is {test} }}}}' for value in values)


CONTROLLER_CASES = [
    ('x4_block_macro_redefined', {
        'c': '{% extends "p" %}{% macro box() %}[{% block d %}C{% endblock %}]{% endmacro %}{% block c %}{{ box() }}{% endblock %}',
        'p': '{% macro box() %}[{% block b %}P{% endblock %}]{% endmacro %}<{% block c %}{% endblock %}>',
    }),
    ('x4_block_macro_name_used', {
        't': '{% macro m() %}[{% block y %}v{% endblock %}]{% endmacro %}{% if m is defined %}{{ m() }}{% endif %}',
    }),
    ('x4_block_call_outside_block', {
        'c': '{% extends "p" %}{% macro m() %}[{% block y %}v{% endblock %}]{% endmacro %}{% set r = m() %}{% block o %}{{ r }}{% endblock %}',
        'p': '<{% block o %}p{% endblock %}>',
    }),
    ('x18_map_round', {'t': '{{ [2.5]|map("round")|first }}'}),
    ('x18_filter_block_pprint', {'t': '{% filter pprint %}ab{% endfilter %}'}),
    ('e11_import_block_macro_call', {'t': '{% import "m" as m %}{{ m.box() }}', 'm': BLOCK_MACRO}),
    ('d26_plural_count_twice', {
        't': '{% trans c=tick() %}{{ c }} item{% pluralize %}{{ c }} items{% endtrans %}|{{ tick() }}',
    }),
    ('d27_block_in_toplevel_with', {
        'c': '{% extends "p" %}{% with q=1 %}{% block y %}v{% endblock %}{% endwith %}', 'p': PARENT,
    }),
    ('d27_block_in_toplevel_filter', {
        'c': '{% extends "p" %}{% filter upper %}{% block y %}v{% endblock %}{% endfilter %}', 'p': PARENT,
    }),
    ('d28_import_block_macro_truth', {'t': '{% from "m" import box %}{% if box %}y{% endif %}', 'm': BLOCK_MACRO}),
    ('x4_filter_name_is_not_the_macro', {
        't': '{% macro title() %}[{% block y %}v{% endblock %}]{% endmacro %}{{ "ab cd"|title() }}{{ title() }}',
    }),
    # Names only minijinja has.
    ('err_filter_split', {'t': "{{ s|split('/') }}"}, {'s': 'a/b'}),
    ('err_test_startingwith', {'t': "{% if s is startingwith('a') %}y{% endif %}"}, {'s': 'a/b'}),
    # The text of a value.
    ('s_string_list', {'t': "{{ ['a']|string }}"}),
    ('s_string_dict', {'t': '{{ d|string }}'}, {'d': {'zeta': 1, 'alpha': 2}}),
    ('s_string_scalars', {'t': "{{ 1e20|string }}|{{ none|string }}|{{ nope|string }}|{{ m|string|e }}"}, {'m': SAFE}),
    ('s_join_floats_and_lists', {'t': "{{ [1e20, ['a']]|join(',') }}"}),
    ('s_join', {'t': '{{ xs|join }}'}, {'xs': ['b', 'a']}),
    ('s_join_separator', {'t': "{{ xs|join(', ') }}"}, {'xs': ['b', 'a']}),
    ('s_join_safe', {'t': "{{ [m, '<']|join('&')|e }}|{{ 'ab'|join(none) }}|{{ nope|join(',') }}"}, {'m': SAFE}),
    ('s_join_autoescape', {
        't': "{% autoescape true %}{{ ['<', ['a']]|join('&') }}|{{ [m, '<', 1e20]|join('&') }}|{{ ['<', 1]|join(m) }}|{{ [m, m]|join(m) }}{% endautoescape %}",
    }, {'m': SAFE}),
    # Names only Jinja2 has, behind a filter that applies them.
    ('e20_map_truncate', {'t': "{{ xs|map('truncate')|list }}"}, {'xs': ['b', 'a']}),
    ('e20_select_callable', {'t': "{{ xs|select('callable')|list }}"}, {'xs': ['b', 'a']}),
    # Keyword arguments.
    ('s_kw_default', {'t': "{{ nope|default(default_value='x') }}"}),
    ('s_kw_default_boolean', {'t': "{{ ''|d(default_value='x', boolean=true) }}"}),
    ('s_kw_gettext_alias', {'t': "{{ _(message='x') }}"}),
    ('s_kw_gettext', {'t': "{{ gettext(message='x') }}"}),
    ('s_kw_ngettext', {'t': "{{ ngettext(msgid1='a', msgid2='b', n=2) }}{{ ngettext('a', msgid2='b', n=1) }}"}),
    ('s_kw_pgettext', {'t': "{{ pgettext(context='c', message='x') }}"}),
    ('s_kw_npgettext', {'t': "{{ npgettext(context='c', msgid1='a', msgid2='b', n=2) }}"}),
    ('s_kw_accesskey', {'t': "{{ accesskey(key='I') }}"}),
    ('s_kw_warning', {'t': "a{{ warning(message='careful') }}b"}),
    ('s_kw_slice_index', {
        't': '{% for column in entries|slice_index(slices=2) %}[{% for e in column %}{{ e[0] }},{% endfor %}]{% endfor %}',
    }, {'entries': ENTRIES}),
    ('s_kw_join', {'t': "{{ xs|join(d=', ') }}"}, {'xs': ['b', 'a']}),
    # Tests of Jinja2 that minijinja answers otherwise.
    ('s_test_iterable', {'t': tests_of('iterable')}, TESTED),
    ('s_test_number', {'t': tests_of('number')}, TESTED),
    ('s_test_lower', {'t': tests_of('lower') + "|{{ 'a1' is lower }}|{{ '1' is lower }}|{{ '\u01c5a' is lower }}|{{ '\u00aa' is lower }}"}, TESTED),
    ('s_test_upper', {'t': tests_of('upper') + "|{{ 'A1' is upper }}|{{ '1' is upper }}|{{ '\u01c5A' is upper }}|{{ '\u2160' is upper }}"}, TESTED),
    ('s_copyright_none_iterable', {'t': COPYRIGHT_LINES}, {'copyright': None}),
    ('s_copyright_string_iterable', {'t': COPYRIGHT_LINES}, {'copyright': '2024, Me'}),
    ('s_copyright_tuple_iterable', {'t': COPYRIGHT_LINES}, {'copyright': COPYRIGHT}),
    ('s_length_undefined', {'t': '{{ nope|length }}'}),
    # A list, dict or float as text elsewhere.
    ('d29_tilde_list', {'t': "{{ 'x' ~ ['a', 1e20] }}"}),
    ('d29_upper_list', {'t': "{{ ['a']|upper }}"}),
    # What an operator makes of a tuple.
    ('d30_tuple_plus', {'t': '{{ copyright + one }}'}, {'copyright': COPYRIGHT, 'one': ('only',)}),
    ('d30_tuple_times', {'t': '{{ one * 2 }}'}, {'one': ('only',)}),
    ('d30_tuple_slice', {'t': '{{ copyright[:1] }}'}, {'copyright': COPYRIGHT}),
    ('d30_tuple_equals_list', {'t': "{{ one == ['only'] }}"}, {'one': ('only',)}),
    # Objects printed directly.
    ('d31_print_dict_items', {'t': '{{ d.items() }}'}, {'d': {'zeta': 1, 'alpha': 2}}),
    ('d31_print_dict_keys', {'t': '{{ d.keys() }}'}, {'d': {'zeta': 1, 'alpha': 2}}),
    ('d31_print_macro', {'t': '{% macro f() %}{% endmacro %}{{ f }}'}),
    ('d31_print_loop', {'t': '{% for x in xs %}{{ loop }}{% endfor %}'}, {'xs': ['b', 'a', 'c']}),
    ('d31_print_namespace', {'t': '{{ namespace(a=1) }}'}),
    # A negative divisor.
    ('d32_floor_division', {'t': '{{ 7 // -2 }}'}),
    ('d32_modulo', {'t': '{{ 7 % -2 }}'}),
    ('d33_tilde_safe', {'t': "{% autoescape true %}{{ m ~ '<' }}{% endautoescape %}"}, {'m': SAFE}),
    ('d34_slice_of_none', {'t': '{{ none[1:] }}'}),
    ('d34_map_is_sequence', {'t': "{{ xs|map('upper') is sequence }}"}, {'xs': ['b', 'a']}),
    # `+` with a safe string.
    ('d35_titlesuffix', {
        't': '{% extends "p" %}{% block x %}{{ titlesuffix|e }}{% endblock %}',
        'p': '{%- set titlesuffix = " &#8212; "|safe + docstitle|e %}{% block x %}{% endblock %}',
    }, {'docstitle': 'P & Q'}),
    ('d35_text_plus_safe', {'t': '{{ "<h1>" + title|e }}'}, {'title': 'P & Q'}),
    # Scopes.
    ('d36_set_in_include', {'t': '{% include "a" %}[{{ q }}]', 'a': '{% set q=1 %}'}),
    ('d36_set_before_super', {
        'c': '{% extends "p" %}{% block f %}{% set v="child" %}{{ super() }}{% endblock %}',
        'p': '{% block f %}{{ v }}{% endblock %}',
    }, {'v': 'ctx'}),
    ('d36_macro_default', {'t': '{% macro f(a, b=a) %}{{ b }}{% endmacro %}{{ f(1) }}'}),
    ('d36_with', {'t': '{% set a=5 %}{% with a=1, b=a %}{{ b }}{% endwith %}'}),
    ('d36_loop_last_of_string', {'t': "{% for c in 'ab' %}{{ c }}{% if not loop.last %},{% endif %}{% endfor %}"}),
    ('d37_accesskey_in_include', {'t': "{% include \"i\" %}{{ accesskey('I') }}", 'i': "{{ accesskey('I') }}"}),
    # Escapes in a string literal.
    ('d38_escaped_slash', {'t': r'{{ "<\/script>" }}'}),
    ('d38_escaped_bell', {'t': r"{{ '\a' }}"}),
    # An integer outside the 64-bit signed range.
    ('s_big_int', {'t': '{{ n }}'}, {'n': 2**63}),
    ('s_big_int_in_list', {'t': '{{ [n] }}'}, {'n': 2**63}),
    ('s_big_int_is_number', {'t': '{{ n is number }}'}, {'n': 2**63}),
    ('x4_block_macro_under_computed_extends', {
        'c': '{% extends p %}{% macro box() %}CHILD{% block j %}{% endblock %}{% endmacro %}',
        'a': '{% macro box() %}[{% block i %}base{% endblock %}]{% endmacro %}<{{ box() }}>',
    }, {'p': 'a'}),
    ('err_extends_itself', {'t': '{% extends "t" %}'}),
    ('err_extends_cycle', {'t': '{% extends "p" %}', 'p': '{% extends "t" %}'}),
    ('err_include_itself', {'t': 'x{% include "t" %}'}),
    ('err_undefined_method', {'t': '{{ nope.x() }}'}),
    ('err_undefined_call_in_macro', {'t': '{% macro m() %}{{ nope() }}{% endmacro %}{{ m() }}'}),
    # The import of a macro that holds a block.
    ('e28_from_call', {'t': '{% from "m" import box %}<{{ box() }}>', 'm': BOX_AND_PLAIN}),
    ('e28_from_alias', {'t': '{% from "m" import box as b %}<{{ b() }}>', 'm': BOX_AND_PLAIN}),
    ('e28_from_with_context', {'t': '{% from "m" import box with context %}<{{ box() }}>', 'm': BOX_AND_PLAIN}),
    ('e28_from_computed_name', {'t': '{% set t = "m" %}{% from t import box %}<{{ box() }}>', 'm': BOX_AND_PLAIN}),
    ('e28_from_beside_plain', {'t': '{% from "m" import plain, box %}<{{ plain() }}>', 'm': BOX_AND_PLAIN}),
    ('s28_from_plain_only', {'t': '{% from "m" import plain %}<{{ plain() }}>', 'm': BOX_AND_PLAIN}),
    ('s28_from_dead_branch', {'t': '{% if false %}{% from "m" import box %}{% endif %}<ok>', 'm': BOX_AND_PLAIN}),
    ('s28_from_missing_name', {'t': '{% from "m" import nosuch %}<{{ nosuch is defined }}>', 'm': BOX_AND_PLAIN}),
    ('d28_import_truth', {'t': '{% import "m" as m %}<{% if m.box %}y{% else %}n{% endif %}>', 'm': BOX_AND_PLAIN}),
    # The template of the tag is an expression with a state.
    ('s28_from_stateful', {
        't': '{% from ("p" if accesskey("a") else "q") import f with context %}{{ f() }}', **P_AND_Q,
    }),
    ('s28_import_stateful', {
        't': '{% import ("p" if accesskey("a") else "q") as m with context %}{{ m.f() }}', **P_AND_Q,
    }),
    ('s28_from_loop_changed', {
        't': '{% for i in [1, 1, 2] %}{% from ("p" if loop.changed(i) else "q") import f with context %}'
             '{{ f() }}{% endfor %}', **P_AND_Q,
    }),
    # The macro is one of a template the imported one extends.
    ('e28_from_inherited', {'t': '{% from "k" import box %}<{% if box %}y{% else %}n{% endif %}>', **KID}),
    ('e28_from_inherited_twice', {'t': '{% from "k2" import box %}<{{ box() }}>', 'k2': '{% extends "k" %}', **KID}),
    ('s28_from_inherited_plain', {'t': '{% from "k" import plain %}<{{ plain() }}>', **KID}),
    ('d28_import_inherited', {'t': '{% import "k" as k %}<{% if k.box %}y{% else %}n{% endif %}>', **KID}),
    ('x28_from_redefined', {
        't': '{% from "k" import box %}<{{ box() }}>',
        'k': '{% extends "m" %}{% macro box() %}plain{% endmacro %}', 'm': BOX_AND_PLAIN,
    }),
    # Only the import tag of a macro or call body names the outer variable.
    ('s28_from_in_macro_or', {
        't': '{% set n = "p" %}{% macro o() %}{% from n or "q" import f with context %}{{ f() }}{% endmacro %}{{ o() }}',
        **P_AND_Q,
    }),
    ('s28_import_in_macro_ternary', {
        't': '{% set n = 1 %}{% macro o() %}{% import ("p" if n else "q") as m with context %}{{ m.f() }}'
             '{% endmacro %}{{ o() }}', **P_AND_Q,
    }),
    ('s28_from_in_macro', {
        't': '{% set n = "p" %}{% macro o() %}{% from n import f with context %}{{ f() }}{% endmacro %}{{ o() }}',
        **P_AND_Q,
    }),
    ('s28_from_in_call_body', {
        't': '{% set n = "p" %}{% macro w() %}[{{ caller() }}]{% endmacro %}'
             '{% call w() %}{% from n import f with context %}{{ f() }}{% endcall %}', **P_AND_Q,
    }),
    ('s28_from_caller', {
        't': '{% macro o() %}{% from caller() import f with context %}{{ f() }}{% endmacro %}'
             '{% call o() %}p{% endcall %}', **P_AND_Q,
    }),
    ('s28_from_markers', {'t': 'a \n {%- from "p" import f with context -%} \n b{{ f() }}', **P_AND_Q}),
]
for name, templates, *context in CONTROLLER_CASES:
    add_case(name, templates, next(iter(templates)), *(context or [{}]))

# ==== What the template layer does with the cases that are neither `same` nor
# `error`: class and row, the construct its report names (the texts of
# src/html/jinja/), the cases. A case is reported at line 1 of its entry, or
# at the template and line in AT.

UNREACHABLE_BLOCK = (
    "block-holding macro called from a macro, an included template or below a computed extends")
PYTHON_METHOD_OR_OPERATOR = "Python method or operator"
JINJA2_ONLY = "Jinja2 feature minijinja lacks"

EXPECT = [
    ("X:2", "trans with a context string", "B_trans_context"),
    ("X:4", "block in a macro with arguments",
     "g5_orig_base g5_orig_child g5_orig_child_nocall g5_orig_childcalls"),
    ("X:4", "block in a call body", "M_block_in_call_body M_block_in_call_body_child"),
    ("X:4", "macro named relbar or sidebar",
     "q2_dead_hoist_new q2_dead_hoist_old q2_dead_hoist_old_child x4_child_defines_sidebar"),
    ("X:4", "call to a block-holding macro inside a macro", "x4_call_inside_macro"),
    ("X:4", "block-holding macro of an extended template defined again",
     "x4_block_macro_redefined x28_from_redefined"),
    ("X:4", "name of a block-holding macro used other than as a call without arguments",
     "x4_block_macro_name_used"),
    ("X:4", "call to a block outside the blocks of an extending template", "x4_block_call_outside_block"),
    ("X:4", "block-holding macro in a template with a computed extends",
     "x4_block_macro_under_computed_extends"),
    ("X:12", "do statement", "B_do M_do_function_call M_do_expression"),
    ("X:13", "break or continue statement", "B_break B_continue"),
    ("X:18", "round or pprint filter",
     "D_filter_pprint D_filter_round D_filter_round_2 x18_map_round x18_filter_block_pprint"),
    ("X:24", "block in a set block of an extending template", "g5_childmacro_hoist g5_agogo_hoist"),
    ("E:5", UNREACHABLE_BLOCK, "g5_self_base g5_self_child g5_callblock_base g5_orig_call_from_include"),
    ("E:11", PYTHON_METHOD_OR_OPERATOR,
     """A_str_startswith A_str_endswith A_str_lower A_str_upper A_str_strip A_str_rstrip_arg A_str_lstrip
     A_str_split A_str_split_index A_str_rsplit A_str_replace A_str_format A_str_format_named A_str_join
     A_str_title A_str_capitalize A_str_find A_str_count A_str_isdigit A_str_splitlines A_str_partition
     A_str_zfill A_str_encode A_str_percent_tuple A_str_percent_single A_str_percent_dict A_dict_copy
     A_dict_setdefault A_list_index A_list_count A_list_copy A_list_append_set A_list_pop A_dict_update_set
     M_unknown_method_live e11_import_block_macro_call"""),
    ("E:20", JINJA2_ONLY,
     """B_macro_varargs B_macro_kwargs D_filter_center D_filter_filesizeformat D_filter_forceescape
     D_filter_join_attr D_filter_random D_filter_sum_attr D_filter_tojson D_filter_truncate
     D_filter_urlencode D_filter_urlize D_filter_wordcount D_filter_wordwrap D_filter_xmlattr
     D_test_callable D_global_lipsum D_global_cycler D_global_joiner e20_map_truncate
     e20_select_callable"""),
    ("E:20", PYTHON_METHOD_OR_OPERATOR, "B_super_super D_filter_int_bad"),
    ("E:28", "import of a block-holding macro",
     """d28_import_block_macro_truth e28_from_call e28_from_alias e28_from_with_context
     e28_from_computed_name e28_from_beside_plain e28_from_inherited e28_from_inherited_twice"""),
    ("D:10", None, "D_filter_dictsort D_filter_items D_filter_groupby"),
    ("D:16", None, "g5_m2b_base g5_m2b_child B_block_unscoped_in_for B_block_sees_outer_set"),
    ("D:19", None, "D_filter_attr"),
    ("D:25", None, "F_tuple_literal F_tuple_single"),
    ("D:26", None, "d26_plural_count_twice"),
    ("D:27", None, "d27_block_in_toplevel_with d27_block_in_toplevel_filter"),
    ("D:28", None, "d28_import_truth d28_import_inherited"),
    ("D:29", None, "d29_tilde_list d29_upper_list"),
    ("D:30", None, "d30_tuple_plus d30_tuple_times d30_tuple_slice d30_tuple_equals_list"),
    ("D:31", None,
     "d31_print_dict_items d31_print_dict_keys d31_print_macro d31_print_loop d31_print_namespace"),
    ("D:32", None, "d32_floor_division d32_modulo"),
    ("D:33", None, "d33_tilde_safe"),
    ("D:34", None, "d34_slice_of_none d34_map_is_sequence"),
    ("D:35", None, "d35_titlesuffix d35_text_plus_safe"),
    ("D:36", None,
     "d36_set_in_include d36_set_before_super d36_macro_default d36_with d36_loop_last_of_string"),
    ("D:37", None, "d37_accesskey_in_include"),
    ("D:38", None, "d38_escaped_slash d38_escaped_bell"),
    ("N:15", None, "B_import_sees_context_default n15_from_import"),
]
AT = {
    "g5_orig_base": ("base.html", 2),
    "g5_orig_child": ("base.html", 2),
    "g5_orig_child_nocall": ("base.html", 2),
    "g5_orig_childcalls": ("base.html", 2),
    "M_block_in_call_body_child": ("p", 1),
    "q2_dead_hoist_new": ("base.html", 3),
    "q2_dead_hoist_old": ("base.html", 3),
    "q2_dead_hoist_old_child": ("base.html", 3),
    "g5_childmacro_hoist": ("child.html", 2),
    "g5_agogo_hoist": ("child.html", 2),
    "g5_self_base": ("base.html", 8),
    "g5_self_child": ("base.html", 8),
    "g5_callblock_base": ("base.html", 3),
    "g5_orig_call_from_include": ("inc.html", 1),
    "x28_from_redefined": ("k", 1),
}
# The rows of `X` that Jinja2 rejects as well.
SHARED_ROWS = ("X:12", "X:13")


def py_json(value):
    if type(value) is int and not -(2**63) <= value < 2**63:
        return {"__py__": "int", "digits": str(value)}
    if value is None or isinstance(value, (bool, int)):
        return value
    if isinstance(value, Markup):
        return {"__py__": "markup", "text": str(value)}
    if isinstance(value, str):
        return value
    if isinstance(value, float):
        return {"__py__": "float", "repr": repr(value)}
    if isinstance(value, list):
        return [py_json(item) for item in value]
    if isinstance(value, tuple):
        return {"__py__": "tuple", "items": [py_json(item) for item in value]}
    if isinstance(value, dict):
        return {"__py__": "dict", "items": [[py_json(key), py_json(item)] for key, item in value.items()]}
    raise SystemExit(f"{value!r} has no PY-JSON form")


def make_env(templates):
    """Sphinx's environment (sphinx/jinja2glue.py:200-213) over `templates`."""
    env = SandboxedEnvironment(loader=DictLoader(templates), extensions=['jinja2.ext.i18n'])
    env.filters['tobool'] = _tobool
    env.filters['toint'] = _toint
    env.filters['todim'] = _todim
    env.filters['slice_index'] = _slice_index
    env.globals['debug'] = pass_context(pformat)
    env.globals['warning'] = warning
    env.globals['accesskey'] = pass_context(accesskey)
    env.globals['idgen'] = idgen
    env.install_gettext_translations(gettext.NullTranslations())
    calls = [0]

    def tick():
        calls[0] += 1
        return calls[0]

    env.globals['tick'] = tick
    return env


def render(case):
    # Many cases share one context, and a template can change its lists and dicts.
    context = copy.deepcopy(case["context"])
    try:
        return {"ok": make_env(case["templates"]).get_template(case["entry"]).render(context)}
    except Exception as exc:  # noqa: BLE001
        return {"err": f"{type(exc).__name__}: {exc}"}


def rows():
    names = [case["name"] for case in CASES]
    assert len(set(names)) == len(names), Counter(names).most_common(3)
    classes = {}
    for expect, construct, listed in EXPECT:
        for name in listed.split():
            assert name in names and name not in classes, name
            classes[name] = (expect, construct)
    assert all(classes.get(name, ("", None))[1] for name in AT), "AT names a case without a report"

    for case in CASES:
        name = case["name"]
        jinja2 = render(case)
        fails = "err" in jinja2
        expect, construct = classes.get(name, ("error" if fails else "same", None))
        if fails != (expect == "error" or expect in SHARED_ROWS):
            raise SystemExit(f"{name}: expected {expect}, but Jinja2 gives {jinja2}")
        row = {
            "name": name,
            "templates": case["templates"],
            "entry": case["entry"],
            "context": py_json(case["context"]),
            "jinja2": jinja2,
            "expect": expect,
        }
        if construct:
            template, line = AT.get(name, (case["entry"], 1))
            row["at"] = {"template": template, "line": line, "construct": construct}
        yield row


def generated() -> bytes:
    lines = [json.dumps(row) for row in rows()]
    header = json.dumps({**VERSIONS, "cases": len(lines)})
    return (f'{{"header": {header},\n "cases": [\n' + ",\n".join(lines) + "\n]}\n").encode("ascii")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--out", type=Path, help="the fixture to write")
    mode.add_argument("--check", action="store_true", help="write nothing; exit 1 on any difference")
    args = parser.parse_args()
    # `warning()` logs; the fixture does not hold what it says.
    logging.getLogger("sphinx").addHandler(logging.NullHandler())

    want = generated()
    if args.check:
        # A Windows checkout may hold CRLF line ends.
        if not FIXTURE_PATH.is_file() or FIXTURE_PATH.read_bytes().replace(b"\r\n", b"\n") != want:
            print(f"differs: {FIXTURE_PATH.relative_to(ROOT).as_posix()}", file=sys.stderr)
            return 1
        return 0

    args.out.write_bytes(want)
    counts = Counter(row["expect"] for row in json.loads(want)["cases"])
    print(f"{sum(counts.values())} cases: {dict(counts)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
