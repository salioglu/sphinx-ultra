#!/usr/bin/env python3
"""Generate tests/fixtures/pygments_corpus_digests.tsv with Pygments 2.21.0.

    PYTHONNOUSERSITE=1 uv run --locked --python 3.12 \
        --project tools/oracle_profiles/core \
        python tools/gen_pygments_corpus_digests.py

`--check` writes nothing and exits 1 when the committed list differs.

The ignored test `the_locked_site_packages_lex_as_in_pygments` of
src/highlight/differential.rs lexes the listed files of the locked profile's
site-packages and compares the digests. One line per file, sorted by path,
with four TAB-separated fields:

- the path relative to site-packages, with `/`;
- the lexer, `python` or `c`;
- the sha256 of the token stream: for every token of
  `lexer.get_tokens(text)` with a value that is not empty, in UTF-8,
  `<type name><TAB><the value as a JSON string><LF>`;
- the sha256 of the file's bytes.

Listed are the `*.py` files the installed packages own (the `RECORD` of their
`.dist-info`) that decode as UTF-8, and `markupsafe/_speedups.c`. A `RECORD`
leaves out what the installer adds to an environment, such as uv's
`_virtualenv.py`.
"""

from __future__ import annotations

import argparse
import csv
import hashlib
import json
import multiprocessing
import os
import sys
from importlib.metadata import version
from pathlib import Path
from typing import NamedTuple

VERSIONS = {"pygments": "2.21.0", "python": "3.12.2"}
assert VERSIONS == {
    "pygments": version("pygments"),
    "python": ".".join(map(str, sys.version_info[:3])),
}, "not the locked core profile"

import pygments  # noqa: E402
from pygments.lexers.c_cpp import CLexer  # noqa: E402
from pygments.lexers.python import PythonLexer  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
LIST_PATH = ROOT / "tests" / "fixtures" / "pygments_corpus_digests.tsv"
SITE_PACKAGES = Path(pygments.__file__).resolve().parents[1]
LEXERS = {"python": PythonLexer, "c": CLexer}
C_FILE = "markupsafe/_speedups.c"


class Entry(NamedTuple):
    line: str
    characters: int
    tokens: int


def installed_files() -> set[str]:
    """The paths every `RECORD` names, relative to site-packages."""
    paths = set()
    for record in SITE_PACKAGES.glob("*.dist-info/RECORD"):
        with record.open(encoding="utf-8", newline="") as rows:
            paths.update(row[0] for row in csv.reader(rows))
    return paths


def corpus() -> list[tuple[str, str]]:
    """The path and the lexer of every candidate, sorted by path."""
    paths = installed_files()
    assert C_FILE in paths, C_FILE
    # A path that begins with `..` is a script outside site-packages.
    python = {path for path in paths if path.endswith(".py") and not path.startswith("..")}
    return sorted([*((path, "python") for path in python), (C_FILE, "c")])


def digest(file: tuple[str, str]) -> Entry | None:
    """The line of one file; `None` when it is not UTF-8."""
    path, lexer = file
    data = (SITE_PACKAGES / path).read_bytes()
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        return None
    stream = hashlib.sha256()
    count = 0
    for token_type, value in LEXERS[lexer]().get_tokens(text):
        if value:
            count += 1
            stream.update(f"{token_type}\t{json.dumps(value, ensure_ascii=False)}\n".encode())
    line = "\t".join([path, lexer, stream.hexdigest(), hashlib.sha256(data).hexdigest()])
    return Entry(line, len(text), count)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="write nothing; exit 1 on any difference")
    arguments = parser.parse_args()

    with multiprocessing.Pool(os.cpu_count()) as pool:
        digests = pool.map(digest, corpus(), chunksize=4)
    entries = [entry for entry in digests if entry is not None]
    text = "".join(f"{entry.line}\n" for entry in entries).encode()
    print(
        f"{len(entries)} files, {sum(entry.characters for entry in entries)} characters, "
        f"{sum(entry.tokens for entry in entries)} tokens; "
        f"{len(digests) - len(entries)} files left out, not UTF-8"
    )
    if arguments.check:
        # A Windows checkout may hold CRLF line ends.
        if not LIST_PATH.is_file() or LIST_PATH.read_bytes().replace(b"\r\n", b"\n") != text:
            print(f"differs: {LIST_PATH}", file=sys.stderr)
            return 1
        return 0
    LIST_PATH.write_bytes(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
