#!/usr/bin/env python3
"""Run every generator check of tools/generators.list and hash the licence texts.

    python3 tools/check_generators.py [--list FILE] [--root DIR] [--only NAME ...]

A check passes when its command exits 0 and no file at or below its listed
paths changes, appears or goes. Either way the listed paths are left with the
bytes and modification times they had, so a run never changes the tree and
cargo rebuilds nothing. The last check, `licence-hashes`, compares
vendor/LICENSES/ with the `licenses` entries of vendor/PROVENANCE.json.

Exit status: 0 every check passed, 1 a check failed, 2 a bad list or usage.
Standard library only; the generators themselves run under `$LP`.
"""

import argparse
import hashlib
import json
import os
import posixpath
import re
import subprocess
import sys
import time
from pathlib import Path
from typing import NamedTuple

LICENCE_CHECK = "licence-hashes"
DEFAULT_LP = (
    "env PYTHONNOUSERSITE=1 uv run --locked --python 3.12.2 "
    "--project tools/oracle_profiles/core python"
)


class Check(NamedTuple):
    name: str
    command: str
    paths: list[str]
    line: int


class ListError(Exception):
    pass


def read_list(path):
    checks = []
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        fields = line.split("\t")
        if (
            len(fields) != 3
            or not re.fullmatch(r"[A-Za-z0-9._-]+", fields[0])
            or not fields[1].strip()
            or not fields[2].split()
        ):
            raise ListError(f"{path}:{number}: not name<TAB>command<TAB>paths")
        checks.append(Check(fields[0], fields[1], fields[2].split(), number))
    return checks


def require_paths(root, list_path, checks):
    """A mistyped path would have an empty snapshot and let a rewrite pass."""
    for check in checks:
        for path in check.paths:
            if not (root / path).exists():
                raise ListError(f"{list_path}:{check.line}: path does not exist: {path}")


def files_below(path):
    if path.is_file():
        return [path]
    return [found for found in path.rglob("*") if found.is_file()]


def snapshot(root, paths):
    """Every file at or below `paths`: its bytes and its two times."""
    taken = {}
    for listed in paths:
        for path in files_below(root / listed):
            times = path.stat()
            taken[path] = (path.read_bytes(), (times.st_atime_ns, times.st_mtime_ns))
    return taken


def restore(root, paths, before):
    """Put the listed paths back as `before` has them; return what differed."""
    differs = []
    for listed in paths:
        for path in files_below(root / listed):
            if path not in before:
                differs.append(path)
                path.unlink()
        # The directories a command created, now empty, deepest first.
        for directory in sorted((root / listed).rglob("*"), reverse=True):
            if (
                directory.is_dir()
                and not any(directory.iterdir())
                and any(new.is_relative_to(directory) for new in differs)
            ):
                directory.rmdir()
    for path, (data, times) in before.items():
        if not path.is_file() or path.read_bytes() != data:
            differs.append(path)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        if path.stat().st_mtime_ns != times[1]:
            os.utime(path, ns=times)
    return sorted({path.relative_to(root).as_posix() for path in differs})


def run_check(root, check, env):
    """Run one check; return (why it failed or None, the command's output)."""
    before = snapshot(root, check.paths)
    try:
        done = subprocess.run(
            ["sh", "-c", check.command],
            cwd=root,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
        )
    finally:
        differs = restore(root, check.paths, before)
    output = done.stdout.decode("utf-8", "replace")
    if done.returncode != 0:
        return f"exit {done.returncode}", output
    if differs:
        return f"differs: {' '.join(differs)}", output
    return None, output


def licence_problems(root):
    vendor = root / "vendor"
    try:
        entries = json.loads((vendor / "PROVENANCE.json").read_bytes())["licenses"]
    except (OSError, ValueError, KeyError) as error:
        return [f"cannot read vendor/PROVENANCE.json: {error!r}"]
    problems = []
    for entry in entries:
        if not posixpath.normpath(entry["path"]).startswith("LICENSES/"):
            problems.append(f"not below vendor/LICENSES: {entry['path']}")
            continue
        path = vendor / entry["path"]
        if not path.is_file():
            problems.append(f"missing: {entry['path']}")
            continue
        data = path.read_bytes()
        if (len(data), hashlib.sha256(data).hexdigest()) != (entry["size"], entry["sha256"]):
            problems.append(f"differs from its PROVENANCE.json entry: {entry['path']}")
    listed = {entry["path"] for entry in entries}
    for path in sorted(files_below(vendor / "LICENSES")):
        name = path.relative_to(vendor).as_posix()
        if name not in listed:
            problems.append(f"not in PROVENANCE.json: {name}")
    return problems


def report(name, started, why, output=""):
    seconds = f"{time.monotonic() - started:.2f} s"
    if why is None:
        print(f"{name} PASS {seconds}", flush=True)
        return 0
    print(f"{name} FAIL {seconds}: {why}" if why else f"{name} FAIL {seconds}")
    if output:
        print(output.rstrip("\n"))
    sys.stdout.flush()
    return 1


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--list", type=Path, help="default: tools/generators.list below --root")
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    parser.add_argument("--only", nargs="+", metavar="NAME", help="run these checks only")
    args = parser.parse_args(argv)
    root = args.root.resolve()

    list_path = args.list or root / "tools" / "generators.list"
    try:
        checks = read_list(list_path)
        require_paths(root, list_path, checks)
    except (ListError, OSError) as error:
        print(error, file=sys.stderr)
        return 2
    licences = True
    if args.only:
        unknown = set(args.only) - {check.name for check in checks} - {LICENCE_CHECK}
        if unknown:
            print(f"no such check: {' '.join(sorted(unknown))}", file=sys.stderr)
            return 2
        checks = [check for check in checks if check.name in args.only]
        licences = LICENCE_CHECK in args.only

    env = dict(os.environ)
    env["LP"] = env.get("LP") or DEFAULT_LP
    failed = 0
    for check in checks:
        started = time.monotonic()
        failed += report(check.name, started, *run_check(root, check, env))
    if licences:
        started = time.monotonic()
        problems = licence_problems(root)
        why = "" if problems else None
        failed += report(LICENCE_CHECK, started, why, "\n".join(problems))
    print(f"{len(checks) + licences} checks, {failed} failed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
