"""Tests of tools/check_generators.py. Run under the core oracle profile:

    PYTHONNOUSERSITE=1 uv run --locked --python 3.12.2 \\
        --project tools/oracle_profiles/core python -m pytest tools/test_check_generators.py -q
"""

import hashlib
import json
import os
import re
import shlex
import sys
from pathlib import Path

import pytest

import check_generators

REPO_ROOT = Path(__file__).resolve().parents[1]
LICENCE = b"licence text\n"


@pytest.fixture(autouse=True)
def plain_python(monkeypatch):
    """`$LP` is this interpreter, so no test needs a locked profile."""
    monkeypatch.setenv("LP", shlex.quote(sys.executable))


def make_root(root, *lines):
    """A tree with the list `lines`, `data.txt`, `out/` and one vendored licence."""
    (root / "tools").mkdir(parents=True)
    (root / "tools" / "generators.list").write_text("".join(f"{line}\n" for line in lines))
    (root / "data.txt").write_bytes(b"a")
    (root / "out").mkdir()
    (root / "vendor" / "LICENSES").mkdir(parents=True)
    (root / "vendor" / "LICENSES" / "one.txt").write_bytes(LICENCE)
    entry = {
        "path": "LICENSES/one.txt",
        "sha256": hashlib.sha256(LICENCE).hexdigest(),
        "size": len(LICENCE),
    }
    (root / "vendor" / "PROVENANCE.json").write_text(json.dumps({"licenses": [entry]}))
    return root


def run(root, *args):
    return check_generators.main(["--root", str(root), *args])


def check_line(name, code, path="data.txt"):
    return f"{name}\t$LP -c {shlex.quote(code)}\t{path}"


def write(path, data):
    return f"open({path!r}, 'w').write({data!r})"


def old_mtime(path):
    """Give `path` a modification time no run can produce by itself."""
    os.utime(path, ns=(1_000_000_000_123_456_789, 1_000_000_000_123_456_789))
    return os.stat(path).st_mtime_ns


def test_a_check_that_exits_zero_passes(tmp_path, capsys):
    root = make_root(tmp_path, "# a comment", "", check_line("ok", "pass"))
    assert run(root) == 0
    out = capsys.readouterr().out
    assert "ok PASS" in out
    assert "2 checks, 0 failed" in out


def test_a_rewrite_with_other_bytes_fails_and_is_put_back(tmp_path, capsys):
    root = make_root(tmp_path, check_line("ok", write("data.txt", "b")))
    before = old_mtime(root / "data.txt")
    assert run(root) == 1
    out = capsys.readouterr().out
    assert "ok FAIL" in out
    assert "differs: data.txt" in out
    assert (root / "data.txt").read_bytes() == b"a"
    assert os.stat(root / "data.txt").st_mtime_ns == before


def test_a_rewrite_with_the_same_bytes_keeps_the_modification_time(tmp_path):
    root = make_root(tmp_path, check_line("ok", write("data.txt", "a")))
    before = old_mtime(root / "data.txt")
    assert run(root) == 0
    assert os.stat(root / "data.txt").st_mtime_ns == before


def test_a_new_file_below_a_listed_directory_fails_and_is_removed(tmp_path, capsys):
    root = make_root(tmp_path, check_line("ok", write("out/new.txt", "n"), "out"))
    assert run(root) == 1
    assert "differs: out/new.txt" in capsys.readouterr().out
    assert not (root / "out" / "new.txt").exists()


def test_a_failing_command_fails(tmp_path, capsys):
    root = make_root(tmp_path, check_line("ok", "print('why'); raise SystemExit(3)"))
    assert run(root) == 1
    out = capsys.readouterr().out
    assert re.search(r"ok FAIL \d+\.\d\d s: exit 3\nwhy\n", out)


def test_a_line_without_three_fields_is_an_error(tmp_path, capsys):
    root = make_root(tmp_path, "# a comment", "broken line")
    assert run(root) == 2
    assert "generators.list:2" in capsys.readouterr().err


def test_only_runs_the_named_checks(tmp_path, capsys):
    root = make_root(
        tmp_path,
        check_line("first", write("marker", "x")),
        check_line("second", "pass"),
    )
    assert run(root, "--only", "second") == 0
    assert not (root / "marker").exists()
    assert "1 checks, 0 failed" in capsys.readouterr().out
    # A mistyped name must not pass by running nothing.
    assert run(root, "--only", "secnod") == 2


def test_licence_hashes(tmp_path, capsys):
    assert run(make_root(tmp_path / "untouched")) == 0

    changed = make_root(tmp_path / "changed")
    (changed / "vendor" / "LICENSES" / "one.txt").write_bytes(b"licence texT\n")
    extra = make_root(tmp_path / "extra")
    (extra / "vendor" / "LICENSES" / "two.txt").write_bytes(LICENCE)
    missing = make_root(tmp_path / "missing")
    (missing / "vendor" / "LICENSES" / "one.txt").unlink()

    for root, text in [
        (changed, "differs from its PROVENANCE.json entry: LICENSES/one.txt"),
        (extra, "not in PROVENANCE.json: LICENSES/two.txt"),
        (missing, "missing: LICENSES/one.txt"),
    ]:
        capsys.readouterr()
        assert run(root) == 1
        assert text in capsys.readouterr().out


def test_a_licence_entry_outside_the_licence_directory_fails(tmp_path, capsys):
    root = make_root(tmp_path)
    (root / "vendor" / "other").mkdir()
    (root / "vendor" / "LICENSES" / "one.txt").rename(root / "vendor" / "other" / "x.txt")
    entry = {
        "path": "other/x.txt",
        "sha256": hashlib.sha256(LICENCE).hexdigest(),
        "size": len(LICENCE),
    }
    (root / "vendor" / "PROVENANCE.json").write_text(json.dumps({"licenses": [entry]}))
    assert run(root) == 1
    assert "not below vendor/LICENSES: other/x.txt" in capsys.readouterr().out


def test_a_listed_path_that_does_not_exist_is_an_error(tmp_path, capsys):
    root = make_root(tmp_path, check_line("ok", write("marker", "x"), "nope.txt"))
    assert run(root) == 2
    err = capsys.readouterr().err
    assert "generators.list:1" in err
    assert "path does not exist: nope.txt" in err
    assert not (root / "marker").exists()


def test_the_committed_list_is_well_formed():
    checks = check_generators.read_list(REPO_ROOT / "tools" / "generators.list")
    names = [check.name for check in checks]
    assert {
        "pygments-styles", "vendor-theme", "html-entities", "pytext-fixture",
        "jinja-compat", "html-context", "html-config", "html-oracle-core",
        "doctree", "sphinx", "sphinx-docutils", "env", "smartquotes-variant",
        "smartquotes-units", "smartquotes-tables", "punctuation", "digit-tables",
        "pygments-aliases", "inventory", "pattern", "pyformat", "read-state",
        "confval-registry", "toctree-adapters", "imagesize-fixture",
    } <= set(names)
    assert len(names) == len(set(names))
    for check in checks:
        assert re.fullmatch(r"[A-Za-z0-9._-]+", check.name)
        for path in check.paths:
            assert (REPO_ROOT / path).exists(), path
    assert names.index("pygments-styles") < names.index("vendor-theme")
    assert names.index("sphinx") < names.index("smartquotes-variant")
