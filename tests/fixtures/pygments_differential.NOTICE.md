# Pygments differential notices

`tools/gen_pygments_fixture.py` writes `pygments_differential.json`: inputs, and
what Pygments 2.21.0 and Sphinx 9.1.0 make of them. The inputs come from these
sources:

| Cases | Material | License / provenance |
| --- | --- | --- |
| `token_cases` with an id `python:pygments/…` or `pycon:pygments/…` | Windows of at most 400 characters of Pygments' Python files and of the sessions in their docstrings, cut by the generator | BSD-2-Clause, Pygments 2.21.0 |
| `token_cases` with an id `python:sphinx/…` or `pycon:sphinx/…` | The same of Sphinx's Python files | BSD-2-Clause, Sphinx 9.1.0 |
| `token_cases` and `bridge_cases` with an id `<case>#<number>` | The code blocks of the core HTML oracle's cases | those of the cases, see `html_oracle/NOTICE.md` |
| All others. No C input is cut from a file | Snippets written by hand in the generator | repository license |

An id `<id>:mutated` names the case `<id>` with one character inserted. The
number in `python:<file>:<number>` and `pycon:<file>:<number>` is the line where
the window starts.
