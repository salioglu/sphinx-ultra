#!/usr/bin/env python3
"""Generate vendor/pygments-2.21.0/styles/ from the locked core profile.

Regenerate, or check that the committed files are what this writes, with:

    PYTHONNOUSERSITE=1 uv run --locked --python 3.12 \
        --project tools/oracle_profiles/core python tools/gen_pygments_styles.py [--check]

Three stylesheets are what Sphinx 9.1.0's `create_pygments_style_file`
writes to `_static/pygments.css` (sphinx/builders/html/__init__.py:812-816):
`PygmentsBridge('html', style).get_stylesheet()` (sphinx/highlighting.py),
encoded as UTF-8, no newline added. The styles are alabaster 1.0.0's
`alabaster.support.Alabaster` (its theme's `pygments_style`), `sphinx` (the
`basic` theme's default) and `none`.

`style_names.txt` is `sorted(pygments.styles.STYLE_MAP)`, one name per line,
each ended by `\\n`: the names `pygments_style` accepts without a dot
(`sphinx` and `none` are Sphinx's own and are not in it).

`--check` writes nothing; it exits 1 naming every file that is missing or
differs from what this would write. After a regeneration, run
tools/vendor_theme_files.py so vendor/PROVENANCE.json records the new hashes.
"""

import argparse
import platform
import sys
from importlib.metadata import version
from pathlib import Path

EXPECTED = {"Sphinx": "9.1.0", "alabaster": "1.0.0", "Pygments": "2.21.0"}
EXPECTED_PYTHON = "3.12.2"

for dist, want in EXPECTED.items():
    have = version(dist)
    assert have == want, f"{dist} {have}, expected {want}"
assert platform.python_version() == EXPECTED_PYTHON, platform.python_version()

from pygments.styles import STYLE_MAP  # noqa: E402
from sphinx.highlighting import PygmentsBridge  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "vendor" / "pygments-2.21.0" / "styles"

# File name below OUT -> the `pygments_style` value it is generated from.
STYLESHEETS = [
    ("alabaster.css", "alabaster.support.Alabaster"),
    ("sphinx.css", "sphinx"),
    ("none.css", "none"),
]


def generated() -> dict:
    """Every file this tool owns, by name below OUT, as bytes."""
    files = {}
    for name, style in STYLESHEETS:
        files[name] = PygmentsBridge("html", style).get_stylesheet().encode("utf-8")
    files["style_names.txt"] = "".join(n + "\n" for n in sorted(STYLE_MAP)).encode("utf-8")
    return files


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="write nothing; exit 1 on any difference")
    args = parser.parse_args()

    files = generated()
    if args.check:
        bad = []
        for name, want in files.items():
            path = OUT / name
            if not path.is_file():
                bad.append(f"missing: {path.relative_to(ROOT).as_posix()}")
            elif path.read_bytes() != want:
                bad.append(f"differs: {path.relative_to(ROOT).as_posix()}")
        for line in bad:
            print(line, file=sys.stderr)
        return 1 if bad else 0

    OUT.mkdir(parents=True, exist_ok=True)
    for name, data in files.items():
        (OUT / name).write_bytes(data)
    return 0


if __name__ == "__main__":
    sys.exit(main())
