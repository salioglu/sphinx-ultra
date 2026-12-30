//! End-to-end tests that run the actual `sphinx-ultra` binary against fixture
//! projects and assert on exit codes, warnings, and the output tree.
//!
//! These tests lock in *current* behavior. Where current behavior is a known
//! ROADMAP M1 defect, the assertion documents it with a comment so the fix is
//! a deliberate test change, not an accident.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use flate2::read::ZlibDecoder;
use sphinx_ultra::InventoryFile;

fn bin() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sphinx-ultra"));
    // Stderr assertions must not depend on the developer/CI environment;
    // the dedicated RUST_LOG test re-sets it explicitly via .env().
    cmd.env_remove("RUST_LOG");
    // Nor may a build: a `SOURCE_DATE_EPOCH` Sphinx cannot read fails it
    // (decision 13). The tests that date a build set it via .env().
    cmd.env_remove("SOURCE_DATE_EPOCH");
    cmd
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Fresh per-test output directory under the system temp dir.
fn out_dir(test_name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sphinx-ultra-e2e-{test_name}"));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn build(source: &Path, out: &Path, extra: &[&str]) -> Output {
    bin()
        .arg("build")
        .arg("--source")
        .arg(source)
        .arg("--output")
        .arg(out)
        .args(extra)
        .output()
        .expect("binary should run")
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn native_newline() -> &'static str {
    if cfg!(windows) {
        "\r\n"
    } else {
        "\n"
    }
}

fn search_value(out: &Path) -> serde_json::Value {
    let raw = std::fs::read_to_string(out.join("searchindex.js")).unwrap();
    assert!(raw.starts_with("Search.setIndex("));
    assert!(raw.ends_with(')'));
    serde_json::from_str(&raw["Search.setIndex(".len()..raw.len() - 1]).unwrap()
}

fn assert_search_fixture(
    name: &str,
    docnames: &[&str],
    filenames: &[String],
    titles: &[&str],
    alltitles: serde_json::Value,
    titleterms: serde_json::Value,
) -> serde_json::Value {
    let out = out_dir(&format!("search-{name}"));
    let result = build(&fixture(name), &out, &[]);
    assert!(result.status.success(), "{name}: {}", stderr_of(&result));
    let value = search_value(&out);
    assert_eq!(value["docnames"], serde_json::json!(docnames), "{name}");
    assert_eq!(value["filenames"], serde_json::json!(filenames), "{name}");
    assert_eq!(value["titles"], serde_json::json!(titles), "{name}");
    assert_eq!(value["alltitles"], alltitles, "{name}");
    assert_eq!(value["titleterms"], titleterms, "{name}");
    assert_eq!(value["objects"], serde_json::json!({}), "{name}");
    assert_eq!(value["objtypes"], serde_json::json!({}), "{name}");
    assert_eq!(value["objnames"], serde_json::json!({}), "{name}");
    value
}

#[test]
fn build_succeeds_and_writes_html_tree() {
    let out = out_dir("basic-build");
    let result = build(&fixture("basic"), &out, &[]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let index = out.join("index.html");
    let installation = out.join("installation.html");
    assert!(index.is_file(), "missing {}", index.display());
    assert!(installation.is_file(), "missing {}", installation.display());
    let html = std::fs::read_to_string(&index).unwrap();
    assert!(
        html.contains("Welcome"),
        "index.html should carry the title text"
    );
}

#[test]
fn build_emits_sphinx_search_index() {
    let out = out_dir("basic-search-index");
    let result = build(&fixture("basic"), &out, &[]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let raw = std::fs::read_to_string(out.join("searchindex.js")).unwrap();
    assert!(raw.starts_with("Search.setIndex("));
    assert!(raw.ends_with(')'));

    let value: serde_json::Value =
        serde_json::from_str(&raw["Search.setIndex(".len()..raw.len() - ")".len()]).unwrap();
    let object = value.as_object().unwrap();
    let keys: Vec<&str> = object.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        vec![
            "alltitles",
            "docnames",
            "envversion",
            "filenames",
            "indexentries",
            "objects",
            "objnames",
            "objtypes",
            "terms",
            "titles",
            "titleterms",
        ]
    );
    assert_eq!(
        object["docnames"],
        serde_json::json!(["index", "installation"])
    );
    assert_eq!(
        object["filenames"],
        serde_json::json!(["index.rst", "installation.rst"])
    );
    assert_eq!(
        object["titles"],
        serde_json::json!(["Welcome", "Installation"])
    );
    assert_eq!(
        object["alltitles"],
        serde_json::json!({
            "Installation": [[1, null]],
            "Welcome": [[0, null]],
        })
    );
    // `Some` stems to the stopword `some`, so Sphinx indexes it unstemmed.
    assert_eq!(
        object["terms"],
        serde_json::json!({"Some": 1, "instal": 0, "text": 1})
    );
    assert_eq!(
        object["titleterms"],
        serde_json::json!({"instal": 1, "welcom": 0})
    );
    assert_eq!(object["objects"], serde_json::json!({}));
    assert_eq!(object["objnames"], serde_json::json!({}));
    assert_eq!(object["objtypes"], serde_json::json!({}));
    assert_eq!(object["indexentries"], serde_json::json!({}));
}

#[test]
fn build_emits_sphinx_object_inventory() {
    let out = out_dir("basic-object-inventory");
    let result = build(&fixture("basic"), &out, &[]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let raw = std::fs::read(out.join("objects.inv")).unwrap();
    let mut lines = raw.splitn(5, |byte| *byte == b'\n');
    assert_eq!(
        lines.next(),
        Some(b"# Sphinx inventory version 2".as_slice())
    );
    assert_eq!(lines.next(), Some(b"# Project: Fixture".as_slice()));
    assert_eq!(lines.next(), Some(b"# Version: ".as_slice()));
    assert_eq!(
        lines.next(),
        Some(b"# The remainder of this file is compressed using zlib.".as_slice())
    );

    let mut body = String::new();
    ZlibDecoder::new(lines.next().unwrap())
        .read_to_string(&mut body)
        .unwrap();
    assert_eq!(
        body,
        concat!(
            "genindex std:label -1 genindex.html Index\n",
            "index std:doc -1 index.html Welcome\n",
            "installation std:doc -1 installation.html Installation\n",
            "modindex std:label -1 py-modindex.html Module Index\n",
            "py-modindex std:label -1 py-modindex.html Python Module Index\n",
            "search std:label -1 search.html Search Page\n",
        )
    );
}

#[test]
fn build_emits_sphinx_build_info() {
    let out = out_dir("basic-build-info");
    let result = build(&fixture("basic"), &out, &[]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let raw = std::fs::read_to_string(out.join(".buildinfo")).unwrap();
    let mut lines = raw.split(native_newline());
    assert_eq!(lines.next(), Some("# Sphinx build info version 1"));
    assert_eq!(
        lines.next(),
        Some(
            "# This file records the configuration used when building these files. When it is not found, a full rebuild will be done."
        )
    );
    let config = lines.next().unwrap();
    let tags = lines.next().unwrap();
    assert!(config.starts_with("config: "));
    assert!(tags.starts_with("tags: "));
    assert_eq!(
        &config["config: ".len()..],
        "bc9d5af5c9b6d45a25e31a5ff598283a"
    );
    assert_eq!(&tags["tags: ".len()..], "645f666f9bcd5a90fca523b33c5a78b7");
    assert_eq!(lines.next(), Some(""));
    assert_eq!(lines.next(), None);
}

#[test]
fn search_index_matches_sphinx_fixture_shapes() {
    let basic = assert_search_fixture(
        "basic",
        &["index", "installation"],
        &["index.rst".to_string(), "installation.rst".to_string()],
        &["Welcome", "Installation"],
        serde_json::json!({"Installation": [[1, null]], "Welcome": [[0, null]]}),
        serde_json::json!({"instal": 1, "welcom": 0}),
    );
    assert_eq!(
        basic["terms"],
        serde_json::json!({"Some": 1, "instal": 0, "text": 1})
    );

    let missing = assert_search_fixture(
        "basic_missing_ref",
        &["index"],
        &["index.rst".to_string()],
        &["Welcome"],
        serde_json::json!({"Welcome": [[0, null]]}),
        serde_json::json!({"welcom": 0}),
    );
    assert_eq!(missing["terms"], serde_json::json!({}));

    let deps = assert_search_fixture(
        "deps_image",
        &["index", "page"],
        &["index.rst".to_string(), "page.rst".to_string()],
        &["Welcome", "Page"],
        serde_json::json!({"Page": [[1, null]], "Welcome": [[0, null]]}),
        serde_json::json!({"page": 1, "welcom": 0}),
    );
    assert_eq!(deps["terms"]["page"], serde_json::json!(0));

    let intersphinx = assert_search_fixture(
        "intersphinx",
        &["index"],
        &["index.rst".to_string()],
        &["Intersphinx Fixture"],
        serde_json::json!({"Intersphinx Fixture": [[0, null]]}),
        serde_json::json!({"fixtur": 0, "intersphinx": 0}),
    );
    // Snowball spelling is covered on the stacked stemmer branch. These are
    // the non-stemming terms that must remain in the Sphinx 9.1 index.
    for term in ["defin", "exampl", "exist", "label", "project", "target"] {
        assert!(intersphinx["terms"].get(term).is_some(), "missing {term}");
    }

    let forms = assert_search_fixture(
        "toctree_forms",
        &["index", "installation", "sub/page", "sub/sibling"],
        &[
            "index.rst".to_string(),
            "installation.rst".to_string(),
            format!("sub{}page.rst", std::path::MAIN_SEPARATOR),
            format!("sub{}sibling.rst", std::path::MAIN_SEPARATOR),
        ],
        &["Welcome", "Installation", "Page", "Sibling"],
        serde_json::json!({
            "Contents:": [[0, null]],
            "Installation": [[1, null]],
            "Page": [[2, null]],
            "Sibling": [[3, null]],
            "Welcome": [[0, null]],
        }),
        serde_json::json!({
            "content": 0,
            "instal": 1,
            "page": 2,
            "sibl": 3,
            "welcom": 0,
        }),
    );
    assert!(forms["terms"].get("sub").is_none());

    let glob = assert_search_fixture(
        "toctree_glob",
        &["index", "pages/a", "pages/b"],
        &[
            "index.rst".to_string(),
            format!("pages{}a.rst", std::path::MAIN_SEPARATOR),
            format!("pages{}b.rst", std::path::MAIN_SEPARATOR),
        ],
        &["Welcome", "Alpha", "Beta"],
        serde_json::json!({
            "Alpha": [[1, null]],
            "Beta": [[2, null]],
            "Welcome": [[0, null]],
        }),
        serde_json::json!({"alpha": 1, "beta": 2, "welcom": 0}),
    );
    assert_eq!(
        glob["terms"],
        serde_json::json!({
            "alpha": 0,
            "beta": 0,
            "first": 1,
            "page": [1, 2],
            "second": 2,
        })
    );
    assert!(glob["terms"].get("miss").is_none());
}

#[test]
fn buildinfo_hashes_match_sphinx_for_all_html_fixtures() {
    let expected = [
        ("basic", "bc9d5af5c9b6d45a25e31a5ff598283a"),
        ("basic_missing_ref", "bc9d5af5c9b6d45a25e31a5ff598283a"),
        ("deps_image", "2a19b9281246b838bad487cca62ce7dd"),
        ("intersphinx", "9df0ca2b2a4bc173c812878b2b25105c"),
        ("toctree_forms", "bc9d5af5c9b6d45a25e31a5ff598283a"),
        ("toctree_glob", "bc9d5af5c9b6d45a25e31a5ff598283a"),
    ];
    let newline = native_newline();
    for (name, config_hash) in expected {
        let out = out_dir(&format!("buildinfo-{name}"));
        let result = build(&fixture(name), &out, &[]);
        assert!(result.status.success(), "{name}: {}", stderr_of(&result));
        let raw = std::fs::read_to_string(out.join(".buildinfo")).unwrap();
        assert_eq!(
            raw,
            format!(
                "# Sphinx build info version 1{newline}# This file records the configuration used when building these files. When it is not found, a full rebuild will be done.{newline}config: {config_hash}{newline}tags: 645f666f9bcd5a90fca523b33c5a78b7{newline}"
            ),
            "{name}"
        );
    }
}

#[test]
fn custom_tag_build_emits_sphinx_tag_hash() {
    let out = out_dir("buildinfo-custom-tag");
    let result = sphinx_build(&[
        fixture("basic").to_str().unwrap(),
        out.to_str().unwrap(),
        "-t",
        "custom",
    ]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let raw = std::fs::read_to_string(out.join(".buildinfo")).unwrap();
    let newline = native_newline();
    assert!(raw.contains(&format!(
        "config: bc9d5af5c9b6d45a25e31a5ff598283a{newline}"
    )));
    assert!(raw.contains(&format!("tags: c191a6fc30aa78c716b20a6a34088b42{newline}")));
}

#[test]
fn written_inventories_load_for_all_html_fixtures() {
    for name in [
        "basic",
        "basic_missing_ref",
        "deps_image",
        "intersphinx",
        "toctree_forms",
        "toctree_glob",
    ] {
        let out = out_dir(&format!("inventory-load-{name}"));
        let result = build(&fixture(name), &out, &[]);
        assert!(result.status.success(), "{name}: {}", stderr_of(&result));
        let bytes = std::fs::read(out.join("objects.inv")).unwrap();
        let inventory = InventoryFile::loads(&bytes, "").unwrap();
        assert!(inventory.contains("std:doc", "index"), "{name}");
    }
}

/// The M1 stack is gone: no placeholder theme file, no copy of a project's
/// `_templates`, and no copy of `_static` when `html_static_path` is unset.
#[test]
fn a_build_writes_no_m1_static_file_and_no_templates_copy() {
    let src = temp_source(
        "t3-no-m1-static",
        &[
            ("conf.py", "project = 'p'\n"),
            ("index.rst", "Title\n=====\n\nText.\n"),
            ("_templates/layout.html", "{% extends \"!layout.html\" %}\n"),
            ("_static/app.css", "body { margin: 0 }\n"),
        ],
    );
    let out = out_dir("t3-no-m1-static");
    let (result, written) = warning_stream(&src, &out, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, "");
    assert!(out.join("index.html").is_file());
    assert!(
        !out.join("_templates").exists(),
        "Sphinx copies no template directory"
    );
    for name in ["jquery.js", "theme.css", "app.css"] {
        assert!(!out.join("_static").join(name).exists(), "_static/{name}");
    }
}

#[test]
fn first_level_section_titles_keep_their_anchor() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("src");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        source.join("index.rst"),
        "Document\n========\n\nSection\n-------\n\nBody.\n",
    )
    .unwrap();
    let out = root.path().join("out");
    let result = build(&source, &out, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let value = search_value(&out);
    assert_eq!(
        value["alltitles"]["Section"],
        serde_json::json!([[0, "section"]])
    );
}

#[test]
fn build_with_relative_source_path_works() {
    // Regression test for the 2026-08 relative-`--source` crash.
    let out = out_dir("relative-source");
    let result = bin()
        .arg("build")
        .args(["--source", "basic"])
        .arg("--output")
        .arg(&out)
        .current_dir(fixture("basic").parent().unwrap())
        .output()
        .expect("binary should run");

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(out.join("index.html").is_file());
}

#[test]
fn missing_toctree_ref_warns_and_exits_zero() {
    let out = out_dir("missing-ref");
    let result = build(&fixture("basic_missing_ref"), &out, &[]);

    // Without -W, warnings do not fail the build.
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    // Sphinx logs this with `location=toctree` — the *directive* node, whose
    // source info is the `.. toctree::` marker line (4 here), not the entry's
    // own line. Verified against the environment oracle
    // (`toctree_self_ref`: "index.rst:4: ... nonexisting document 'index'"),
    // and the `[toc.not_readable]` suffix is what `show_warning_types`
    // appends.
    assert!(
        stderr_of(&result)
            .contains("index.rst:4: WARNING: toctree contains reference to nonexisting document 'nonexistent_page' [toc.not_readable]"),
        "expected the Sphinx-exact toctree warning, stderr: {}",
        stderr_of(&result)
    );
}

#[test]
fn toctree_forms_build_without_false_positives() {
    // Captions, `Title <doc>` entries, and document-relative targets are all
    // valid Sphinx toctree forms and must not warn.
    let out = out_dir("toctree-forms");
    let result = build(&fixture("toctree_forms"), &out, &[]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let stderr = stderr_of(&result);
    assert!(
        !stderr.contains("WARNING"),
        "no warnings expected for valid toctree forms, stderr: {stderr}"
    );
}

#[test]
fn toctree_glob_matches_and_warns_on_dead_pattern() {
    let out = out_dir("toctree-glob");
    let result = build(&fixture("toctree_glob"), &out, &[]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let stderr = stderr_of(&result);
    assert!(
        !stderr.contains("nonexisting document"),
        "glob patterns must not be treated as literal references, stderr: {stderr}"
    );
    // As above: sphinx locates this at the toctree directive (line 4). It
    // passes `subtype='empty_glob'` but no `type`, so — unlike the
    // missing-document warning — no `[...]` suffix is appended
    // (`util/logging.py:545-549`).
    assert!(
        stderr.contains(
            "index.rst:4: WARNING: toctree glob pattern 'missing*' didn't match any documents"
        ),
        "dead glob pattern must warn at the directive, stderr: {stderr}"
    );
    assert!(
        !stderr.contains("isn't included in any toctree"),
        "glob-matched documents are referenced, not orphans, stderr: {stderr}"
    );
}

#[test]
fn per_file_error_reports_and_exits_one() {
    // The failing file is created here rather than checked in: a fixture with
    // invalid UTF-8 bytes is hostile to git tooling and editors.
    let src = out_dir("broken-file-src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("index.rst"),
        "Welcome\n=======\n\n.. toctree::\n\n   good\n",
    )
    .unwrap();
    std::fs::write(src.join("good.rst"), "Good\n----\n\nFine.\n").unwrap();
    std::fs::write(
        src.join("bad.rst"),
        b"Title\n=====\n\xFF\xFE broken\n" as &[u8],
    )
    .unwrap();

    let out = out_dir("broken-file-out");
    let result = build(&src, &out, &[]);

    assert_eq!(
        result.status.code(),
        Some(1),
        "builds with errors must exit 1 (sphinx-build parity), stderr: {}",
        stderr_of(&result)
    );
    let stderr = stderr_of(&result);
    assert!(
        stderr.contains("bad.rst: ERROR:"),
        "per-file failure must be reported, stderr: {stderr}"
    );
    assert!(
        out.join("index.html").is_file() && out.join("good.html").is_file(),
        "build must continue past the failing file"
    );
}

#[test]
fn fail_on_warning_exits_one() {
    let out = out_dir("fail-on-warning");
    let result = build(&fixture("basic_missing_ref"), &out, &["-W"]);

    assert_eq!(
        result.status.code(),
        Some(1),
        "-W must turn warnings into a failing exit"
    );
}

/// A document reachable from two toctrees is an *information* notice in
/// Sphinx (`logger.info`, `environment/__init__.py:950-959`), not a
/// warning — so `-W` must not turn it into a failing build.
#[test]
fn multiple_toctree_parents_do_not_fail_under_fail_on_warning() {
    let src = out_dir("multi-parent-src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("index.rst"),
        "Index\n=====\n\n.. toctree::\n\n   a\n   b\n",
    )
    .unwrap();
    std::fs::write(src.join("a.rst"), "A\n=\n\n.. toctree::\n\n   c\n").unwrap();
    std::fs::write(src.join("b.rst"), "B\n=\n\n.. toctree::\n\n   c\n").unwrap();
    std::fs::write(src.join("c.rst"), "C\n=\n\nShared leaf.\n").unwrap();

    let out = out_dir("multi-parent-out");
    let result = build(&src, &out, &["-W"]);

    let stderr = stderr_of(&result);
    assert!(
        result.status.success(),
        "the multiple-parents notice must not count as a warning, stderr: {stderr}"
    );
    assert!(
        !stderr.contains("WARNING"),
        "no warnings expected for a shared toctree leaf, stderr: {stderr}"
    );
}

#[test]
fn warning_file_is_written() {
    let out = out_dir("warning-file");
    let warnings_path = out_dir("warning-file-log").join("warnings.txt");
    let result = build(
        &fixture("basic_missing_ref"),
        &out,
        &["-w", warnings_path.to_str().unwrap()],
    );

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let contents = std::fs::read_to_string(&warnings_path).expect("warning file should exist");
    assert!(
        contents.contains("WARNING: toctree contains reference to nonexisting document"),
        "warning file contents: {contents}"
    );
}

#[test]
fn clean_removes_output_dir() {
    let out = out_dir("clean");
    let result = build(&fixture("basic"), &out, &[]);
    assert!(result.status.success());
    assert!(out.exists());

    let clean = bin()
        .arg("clean")
        .arg("--output")
        .arg(&out)
        .output()
        .expect("binary should run");
    assert!(clean.status.success());
    assert!(!out.exists(), "clean must remove the output directory");
}

#[test]
fn config_flag_accepts_conf_py() {
    let out = out_dir("config-conf-py");
    let conf_dir = out_dir("config-conf-py-src");
    std::fs::create_dir_all(&conf_dir).unwrap();
    let conf = conf_dir.join("conf.py");
    std::fs::write(&conf, "project = 'E2E'\n").unwrap();

    let result = bin()
        .arg("--config")
        .arg(&conf)
        .arg("build")
        .arg("--source")
        .arg(fixture("basic"))
        .arg("--output")
        .arg(&out)
        .output()
        .expect("binary should run");

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(out.join("index.html").is_file());
}

#[test]
fn conf_py_multiline_and_dynamic_warning() {
    let conf_dir = out_dir("conf-py-multiline-src");
    std::fs::create_dir_all(&conf_dir).unwrap();
    let conf = conf_dir.join("conf.py");
    std::fs::write(
        &conf,
        "import os\n\
         project = 'Multi'\n\
         extensions = [\n    'sphinx.ext.autodoc',\n    'sphinx.ext.viewcode',\n]\n\
         html_theme_options = {\n    'collapse_navigation': False,\n}\n\
         release = os.environ['RELEASE']\n",
    )
    .unwrap();

    let out = out_dir("conf-py-multiline-out");
    let result = bin()
        .arg("--config")
        .arg(&conf)
        .arg("build")
        .arg("--source")
        .arg(fixture("basic"))
        .arg("--output")
        .arg(&out)
        .output()
        .expect("binary should run");

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let stderr = stderr_of(&result);
    assert!(
        stderr.contains(
            "conf.py:10: sphinx-ultra cannot evaluate release; the build uses Sphinx's default \
             for it; set the value with `sphinx-ultra SOURCEDIR OUTPUTDIR -D release=<value>` \
             (`sphinx-ultra build` takes no -D)"
        ),
        "dynamic values must be named with their line, stderr: {stderr}"
    );
}

#[test]
fn config_flag_accepts_partial_yaml() {
    let out = out_dir("config-partial-yaml");
    let conf_dir = out_dir("config-partial-yaml-src");
    std::fs::create_dir_all(&conf_dir).unwrap();
    let conf = conf_dir.join("custom.yaml");
    std::fs::write(&conf, "project: 'Partial'\n").unwrap();

    let result = bin()
        .arg("--config")
        .arg(&conf)
        .arg("build")
        .arg("--source")
        .arg(fixture("basic"))
        .arg("--output")
        .arg(&out)
        .output()
        .expect("binary should run");

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(out.join("index.html").is_file());
}

#[test]
fn incremental_cache_hit_still_writes_output() {
    let out = out_dir("cache-write-on-hit");
    let run1 = build(&fixture("basic"), &out, &["--incremental"]);
    assert!(run1.status.success(), "stderr: {}", stderr_of(&run1));

    // Simulate lost output while the cache stays warm: a cache hit must
    // still emit the page, never skip writing.
    std::fs::remove_file(out.join("index.html")).unwrap();
    std::fs::remove_file(out.join("installation.html")).unwrap();

    let run2 = build(&fixture("basic"), &out, &["--incremental"]);
    assert!(run2.status.success(), "stderr: {}", stderr_of(&run2));
    let stderr = stderr_of(&run2);
    assert!(
        stderr.contains("Cache hits: 2"),
        "second run should hit the cache for both docs, stderr: {stderr}"
    );
    assert!(
        out.join("index.html").is_file() && out.join("installation.html").is_file(),
        "cache hits must still write output files"
    );
}

/// A document is outdated when a file it pulls in is newer than the build
/// that read it — not only when its own source changes. The `deps_image`
/// fixture's `page.rst` embeds `pic.png`; touching the picture must re-read
/// that page and nothing else.
#[test]
fn touching_an_embedded_image_re_reads_only_the_page_that_embeds_it() {
    let src = out_dir("deps-image-src");
    std::fs::create_dir_all(&src).unwrap();
    for name in ["conf.py", "index.rst", "page.rst", "pic.png"] {
        std::fs::copy(fixture("deps_image").join(name), src.join(name)).unwrap();
    }
    let out = out_dir("deps-image-out");

    let run1 = build(&src, &out, &["--incremental"]);
    assert!(run1.status.success(), "stderr: {}", stderr_of(&run1));

    let run2 = build(&src, &out, &["--incremental"]);
    assert!(
        stderr_of(&run2).contains("Cache hits: 2"),
        "an unchanged project reads nothing, stderr: {}",
        stderr_of(&run2)
    );

    // Touch the picture: its mtime moves past the time `page` was read.
    let picture = src.join("pic.png");
    let bytes = std::fs::read(&picture).unwrap();
    std::fs::write(&picture, &bytes).unwrap();

    let run3 = build(&src, &out, &["--incremental"]);
    assert!(
        stderr_of(&run3).contains("Cache hits: 1"),
        "the page embedding the touched image must be re-read, stderr: {}",
        stderr_of(&run3)
    );
    assert!(
        out.join("page.html").is_file() && out.join("index.html").is_file(),
        "both pages are still written"
    );

    let run4 = build(&src, &out, &["--incremental"]);
    assert!(
        stderr_of(&run4).contains("Cache hits: 2"),
        "the re-read settled the dependency, stderr: {}",
        stderr_of(&run4)
    );
}

/// docutils records the files `csv-table :file:` and `raw :file:` read
/// (`settings.record_dependencies.add(source)`, `tables.py`, `misc.py`),
/// which Sphinx's `DependenciesCollector` notes: touching either re-reads
/// the page that reads it, and only that page. Probed on Sphinx 9.1.0: a
/// warm build after the edit re-reads the page (`1 changed`) and indexes
/// the new cell's word.
#[test]
fn touching_a_csv_or_raw_file_re_reads_the_page_that_reads_it() {
    let src = temp_source(
        "deps-csv-raw",
        &[
            ("index.rst", "Index\n=====\n\n.. toctree::\n\n   page\n"),
            (
                "page.rst",
                "Page\n====\n\n.. csv-table:: T\n   :file: data.csv\n\n\
                 .. raw:: html\n   :file: snippet.html\n",
            ),
            ("data.csv", "a, b\n"),
            ("snippet.html", "<p>raw</p>\n"),
        ],
    );
    let out = out_dir("deps-csv-raw-out");
    let hits = |run: &Output, expected: &str, why: &str| {
        assert!(
            stderr_of(run).contains(expected),
            "{why}, stderr: {}",
            stderr_of(run)
        );
    };
    let run1 = build(&src, &out, &["--incremental"]);
    assert!(run1.status.success(), "stderr: {}", stderr_of(&run1));
    hits(
        &build(&src, &out, &["--incremental"]),
        "Cache hits: 2",
        "an unchanged project reads nothing",
    );

    std::fs::write(src.join("data.csv"), "a, uniquecsvword\n").unwrap();
    hits(
        &build(&src, &out, &["--incremental"]),
        "Cache hits: 1",
        "the csv file's page is re-read",
    );
    let terms = search_value(&out)["terms"].clone();
    assert!(
        terms.get("uniquecsvword").is_some(),
        "the new cell is indexed: {terms}"
    );
    hits(
        &build(&src, &out, &["--incremental"]),
        "Cache hits: 2",
        "the re-read settled it",
    );

    std::fs::write(src.join("snippet.html"), "<p>uniquerawword</p>\n").unwrap();
    hits(
        &build(&src, &out, &["--incremental"]),
        "Cache hits: 1",
        "the raw file's page is re-read",
    );
}

/// The include dependency + orphan wiring, end to end (wave 4.5 T12,
/// [INC PROBE 6] matrix): a cold build records the include targets as
/// dependencies, a warm build reads nothing, touching an included `.rst`
/// re-reads the includer AND the included doc (it is discovered and read
/// standalone too), touching an included `.txt`, which the default
/// `source_suffix` makes no document, re-reads the includer alone, and an
/// included-only doc never earns the orphan warning. Sphinx 9.1.0's
/// `reading sources` lines on the same project read `a`, `index`, `part`
/// cold, nothing warm, `a` and `part` after `part.rst` is touched, `a`
/// alone after `snippet.txt` is, and nothing once settled (probe
/// `scratchpad/t17c/p3_misc.py`, `touch`).
#[test]
fn touching_an_included_file_re_reads_the_documents_that_pull_it_in() {
    let src = out_dir("deps-include-src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("index.rst"),
        "Index\n=====\n\n.. toctree::\n\n   a\n",
    )
    .unwrap();
    std::fs::write(
        src.join("a.rst"),
        "A\n=\n\n.. include:: part.rst\n\n.. include:: snippet.txt\n",
    )
    .unwrap();
    std::fs::write(src.join("part.rst"), "part para\n").unwrap();
    std::fs::write(src.join("snippet.txt"), "plain snippet\n").unwrap();
    let out = out_dir("deps-include-out");

    let run1 = build(&src, &out, &["--incremental"]);
    assert!(run1.status.success(), "stderr: {}", stderr_of(&run1));
    assert!(
        !stderr_of(&run1).contains("isn't included in any toctree"),
        "part.rst is reachable through the include; nothing is orphaned: {}",
        stderr_of(&run1)
    );

    // Warm no-op: the three documents hit the cache, and the orphan check
    // replayed from the persisted env stays quiet.
    let run2 = build(&src, &out, &["--incremental"]);
    let stderr2 = stderr_of(&run2);
    assert!(
        stderr2.contains("Cache hits: 3"),
        "an unchanged project reads nothing, stderr: {stderr2}"
    );
    assert!(
        !stderr2.contains("isn't included in any toctree"),
        "{stderr2}"
    );

    // Touch the included .rst: outdates the includer (via
    // env.dependencies) and itself (its own document) — PROBE 6's
    // changed={a, part}.
    let part = src.join("part.rst");
    let bytes = std::fs::read(&part).unwrap();
    std::fs::write(&part, &bytes).unwrap();
    let run3 = build(&src, &out, &["--incremental"]);
    assert!(
        stderr_of(&run3).contains("Cache hits: 1"),
        "touch part.rst re-reads a + part, stderr: {}",
        stderr_of(&run3)
    );

    // Touch the included .txt: outdates the includer, through
    // env.dependencies, and nothing else — it is no document.
    let snippet = src.join("snippet.txt");
    let bytes = std::fs::read(&snippet).unwrap();
    std::fs::write(&snippet, &bytes).unwrap();
    let run4 = build(&src, &out, &["--incremental"]);
    assert!(
        stderr_of(&run4).contains("Cache hits: 2"),
        "touch snippet.txt re-reads a alone, stderr: {}",
        stderr_of(&run4)
    );

    // The re-reads settled every dependency.
    let run5 = build(&src, &out, &["--incremental"]);
    assert!(
        stderr_of(&run5).contains("Cache hits: 3"),
        "stderr: {}",
        stderr_of(&run5)
    );
}

#[test]
fn clean_incremental_build_produces_full_output() {
    let out = out_dir("clean-incremental");
    let run1 = build(&fixture("basic"), &out, &["--incremental"]);
    assert!(run1.status.success(), "stderr: {}", stderr_of(&run1));

    let run2 = build(&fixture("basic"), &out, &["--clean", "--incremental"]);
    assert!(run2.status.success(), "stderr: {}", stderr_of(&run2));
    assert!(
        out.join("index.html").is_file() && out.join("installation.html").is_file(),
        "--clean --incremental must produce a complete output tree"
    );
}

#[test]
fn config_change_invalidates_cache() {
    let src = out_dir("cache-config-src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("index.rst"),
        "Welcome\n=======\n\n.. toctree::\n\n   other\n",
    )
    .unwrap();
    std::fs::write(src.join("other.rst"), "Other\n-----\n\nText.\n").unwrap();
    std::fs::write(src.join("sphinx-ultra.yaml"), "project: 'A'\n").unwrap();

    let out = out_dir("cache-config-out");
    let run1 = build(&src, &out, &["--incremental"]);
    assert!(run1.status.success(), "stderr: {}", stderr_of(&run1));

    let run2 = build(&src, &out, &["--incremental"]);
    assert!(
        stderr_of(&run2).contains("Cache hits: 2"),
        "unchanged config should reuse the cache, stderr: {}",
        stderr_of(&run2)
    );

    std::fs::write(src.join("sphinx-ultra.yaml"), "project: 'B'\n").unwrap();
    let run3 = build(&src, &out, &["--incremental"]);
    assert!(
        stderr_of(&run3).contains("Cache hits: 0"),
        "config change must invalidate the cache, stderr: {}",
        stderr_of(&run3)
    );
}

/// Sphinx's default `source_suffix` is `.rst` alone, so a `README.md` or
/// a `.txt` in the source tree is no document, and no orphan: it earns no
/// `toc.not_included` warning. An orphaned `.rst` still does.
#[test]
fn a_non_rst_file_is_not_reported_as_an_orphan() {
    let src = out_dir("orphan-suffixes-src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("conf.py"), "project = 'p'\n").unwrap();
    std::fs::write(
        src.join("index.rst"),
        "Index\n=====\n\n.. toctree::\n\n   page\n",
    )
    .unwrap();
    std::fs::write(src.join("page.rst"), "Page\n====\n\nBody.\n").unwrap();
    std::fs::write(src.join("README.md"), "# Readme\n").unwrap();
    std::fs::write(src.join("notes.txt"), "Notes\n=====\n\nBody.\n").unwrap();
    std::fs::write(src.join("stray.rst"), "Stray\n=====\n\nBody.\n").unwrap();

    let out = out_dir("orphan-suffixes-out");
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap()]);

    let stderr = stderr_of(&result);
    assert!(
        !stderr.contains("README.md"),
        "a .md file is not a document Sphinx reads, stderr: {stderr}"
    );
    assert!(
        !stderr.contains("notes.txt"),
        "nor is a .txt file, stderr: {stderr}"
    );
    assert!(
        stderr.contains("stray.rst") && stderr.contains("isn't included in any toctree"),
        "an orphaned .rst still warns, stderr: {stderr}"
    );
}

/// Builds `src` in sphinx-build mode (`-q -w <file>`, then `extra`) into
/// `name`'s output directory: the process's output, the text of the `-w`
/// file, which these tests compare whole, and the output directory.
fn sphinx_build_warnings(name: &str, src: &Path, extra: &[&str]) -> (Output, String, PathBuf) {
    let out = out_dir(name);
    let warnings = out_dir(&format!("{name}-log")).join("warnings.txt");
    let mut args = vec![
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-q",
        "-w",
        warnings.to_str().unwrap(),
    ];
    args.extend_from_slice(extra);
    let result = sphinx_build(&args);
    let written = std::fs::read_to_string(&warnings).unwrap_or_default();
    (result, written, out)
}

/// Discovery keeps a file only when its name ends with a `source_suffix`
/// (`Project.discover`, `SP/sphinx/project.py:49-112`), `.rst` alone by
/// default (`config.py:243`): neither the `.txt` an `include` reads nor a
/// `README.md` is a document, so a toctree entry or a `:doc:` naming one
/// names a document the project does not have. Sphinx 9.1.0 builds the
/// same project with exactly these five records and writes no page for
/// those files (P08, [RC §4.5]; probe `scratchpad/t17c/p3_misc.py`,
/// `gate`). The native subcommand discovers the same way
/// (`touching_an_included_file_re_reads_the_documents_that_pull_it_in`).
#[test]
fn source_suffix_gates_discovery() {
    let src = temp_source(
        "source-suffix-gate",
        &[
            (
                "index.rst",
                "Index\n=====\n\n.. toctree::\n\n   notes\n   readme\n   notes.txt\n\n\
                 :doc:`notes` :doc:`readme`\n\n.. include:: snippet.txt\n",
            ),
            ("notes.txt", "Notes\n=====\n\nPlain *text* file.\n"),
            ("readme.md", "# Readme\n\nSome *markdown*.\n"),
            ("snippet.txt", "Included *snippet*.\n"),
            ("README.md", "# Project\n"),
        ],
    );
    let (result, written, out) = sphinx_build_warnings("source-suffix-gate", &src, &[]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let index = sphinx_ultra::utils::canonicalize_simplified(&src)
        .unwrap()
        .join("index.rst");
    let index = index.display();
    assert_eq!(
        written,
        format!(
            "{index}:4: WARNING: toctree contains reference to nonexisting document 'notes' \
             [toc.not_readable]\n\
             {index}:4: WARNING: toctree contains reference to nonexisting document 'readme' \
             [toc.not_readable]\n\
             {index}:4: WARNING: toctree contains reference to nonexisting document \
             'notes.txt' [toc.not_readable]\n\
             {index}:10: WARNING: unknown document: 'notes' [ref.doc]\n\
             {index}:10: WARNING: unknown document: 'readme' [ref.doc]\n"
        )
    );
    assert!(out.join("index.html").is_file());
    for page in ["notes", "readme", "snippet", "README"] {
        assert!(
            !out.join(format!("{page}.html")).exists(),
            "{page} is no document, so it has no page"
        );
    }
}

/// Discovery leaves out exactly what Sphinx's `env.find_files` does
/// (`SP/sphinx/environment/__init__.py:485-495`): `exclude_patterns`,
/// `templates_path`, `html_extra_path` and `html_static_path`, each entry
/// an exclude pattern as written, matched against the srcdir-relative path
/// (a directory it matches is not walked), then `Project.discover`'s
/// `EXCLUDE_PATHS` (`**/_sources`, `.#*`, `**/.#*`, `*.lproj/**`,
/// `SP/sphinx/project.py:20`). Nothing else: a `_build/`, a hidden
/// directory, `__pycache__` and `.git` are walked like any other. So an
/// autosummary template (Jinja text) under `templates_path`, an `.rst` under
/// an asset path and a markdown file under `html_static_path` are no
/// documents, while a top-level `_sources/` or a nested `en.lproj/`, which
/// no pattern matches, holds documents. `-D` sets the three settings as
/// lists. Sphinx 9.1.0 builds each project with an empty warning stream and
/// these pages (`scratchpad/t17c-fix3/p1b_pins.py`). The native subcommand
/// leaves out the same paths and its own: `_build/`, hidden directories,
/// `__pycache__`.
#[test]
fn discovery_excludes_what_sphinx_excludes() {
    let index = |entries: &[&str]| {
        let mut text = "Index\n=====\n\n.. toctree::\n\n".to_string();
        for entry in entries {
            text.push_str(&format!("   {entry}\n"));
        }
        text
    };
    let page = |title: &str| format!("{title}\n{}\n\nText.\n", "=".repeat(title.len()));
    let only_a = index(&["a"]);
    let a = page("A");
    // `<out>/<docname>.html`, built a component at a time.
    let page_path = |out: &Path, docname: &str| {
        let mut path = out.join(docname.split('/').collect::<PathBuf>());
        let name = format!("{}.html", path.file_name().unwrap().to_string_lossy());
        path.set_file_name(name);
        path
    };
    let documents = |out: &Path, pages: &[&str], not: &[&str]| {
        for page in pages {
            let path = page_path(out, page);
            assert!(path.is_file(), "{} is written", path.display());
        }
        for page in not {
            assert!(!page_path(out, page).exists(), "{page} is no document");
        }
    };

    let assets = [
        (
            "conf.py",
            "project = 'p'\ntemplates_path = ['_templates']\nhtml_static_path = ['_static']\n\
             html_extra_path = ['_extra']\n"
                .to_string(),
        ),
        ("index.rst", only_a.clone()),
        ("a.rst", a.clone()),
        (
            "_templates/autosummary/class.rst",
            "{{ fullname | escape | underline}}\n\n.. currentmodule:: {{ module }}\n\n\
             .. autoclass:: {{ objname }}\n   :members:\n"
                .to_string(),
        ),
        ("_static/s.rst", page("S")),
        ("_extra/e.rst", page("E")),
    ];
    let assets: Vec<(&str, &str)> = assets.iter().map(|(p, t)| (*p, t.as_str())).collect();
    let src = temp_source("t17c-discovery-assets", &assets);
    let out = out_dir("t17c-discovery-assets");
    let (result, written) = warning_stream(&src, &out, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, "");
    assert_eq!(stderr_of(&result), "");
    documents(
        &out,
        &["index", "a"],
        &["_templates/autosummary/class", "_static/s", "_extra/e"],
    );
    // The native subcommand leaves them out too.
    let native = out_dir("t17c-discovery-assets-native");
    let result = build(&src, &native, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    documents(
        &native,
        &["index", "a"],
        &["_templates/autosummary/class", "_static/s", "_extra/e"],
    );

    let overridden = [
        ("index.rst", only_a.clone()),
        ("a.rst", a.clone()),
        ("_t/t.rst", page("T")),
        ("_s/s.rst", page("S")),
        ("_s2/s2.rst", page("S2")),
        ("_e/e.rst", page("E")),
    ];
    let overridden: Vec<(&str, &str)> = overridden.iter().map(|(p, t)| (*p, t.as_str())).collect();
    let src = temp_source("t17c-discovery-assets-d", &overridden);
    let out = out_dir("t17c-discovery-assets-d");
    let (result, written) = warning_stream(
        &src,
        &out,
        &[
            "-D",
            "templates_path=_t",
            "-D",
            "html_static_path=_s,_s2",
            "-D",
            "html_extra_path=_e",
        ],
    );
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, "");
    assert_eq!(stderr_of(&result), "");
    documents(&out, &["index", "a"], &["_t/t", "_s/s", "_s2/s2", "_e/e"]);

    // A markdown file under `html_static_path` is no document, so its file
    // type stops nothing.
    let markdown = [
        (
            "conf.py",
            "project = 'p'\nhtml_static_path = ['_static']\n\
             source_suffix = {'.rst': 'restructuredtext', '.md': 'markdown'}\n"
                .to_string(),
        ),
        ("index.rst", only_a.clone()),
        ("a.rst", a.clone()),
        ("_static/readme.md", "# R\n".to_string()),
    ];
    let markdown: Vec<(&str, &str)> = markdown.iter().map(|(p, t)| (*p, t.as_str())).collect();
    let src = temp_source("t17c-discovery-static-markdown", &markdown);
    let out = out_dir("t17c-discovery-static-markdown");
    let (result, written) = warning_stream(&src, &out, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, "");
    assert_eq!(stderr_of(&result), "");
    documents(&out, &["index", "a"], &[]);

    // Sphinx walks what this crate's native subcommand leaves out, and
    // `EXCLUDE_PATHS` reaches only what its patterns match.
    let walked = [
        "_build/b",
        ".hidden/h",
        "__pycache__/p",
        ".git/g",
        "_sources/s",
        "sub/en.lproj/m",
    ];
    let excluded = ["sub/_sources/t", "en.lproj/l", ".#b", "sub/.#c"];
    let mut entries = vec!["a"];
    entries.extend_from_slice(&walked);
    let built_ins_index = index(&entries);
    let mut built_ins = vec![
        ("conf.py".to_string(), "project = 'p'\n".to_string()),
        ("index.rst".to_string(), built_ins_index),
        ("a.rst".to_string(), a.clone()),
    ];
    for docname in walked.iter().chain(&excluded) {
        built_ins.push((format!("{docname}.rst"), page("Page")));
    }
    let built_ins: Vec<(&str, &str)> = built_ins
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let src = temp_source("t17c-discovery-built-ins", &built_ins);
    let out = out_dir("t17c-discovery-built-ins");
    let (result, written) = warning_stream(&src, &out, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, "");
    assert_eq!(stderr_of(&result), "");
    documents(&out, &walked, &excluded);
    documents(&out, &["index", "a"], &[]);
    // The native subcommand keeps its own exclusions on top of Sphinx's.
    let native = out_dir("t17c-discovery-built-ins-native");
    let result = build(&src, &native, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    documents(
        &native,
        &["index", "a", "_sources/s", "sub/en.lproj/m"],
        &["_build/b", ".hidden/h", "__pycache__/p", ".git/g"],
    );
    documents(&native, &[], &excluded);
}

/// With `templates_path`, `html_static_path` and `html_extra_path` left
/// unset, sphinx-build mode starts from Sphinx's defaults, all `[]`
/// (`SP/sphinx/config.py:259`, `SP/sphinx/builders/html/__init__.py:1478`),
/// not the native subcommand's `['_templates']` and `['_static']`: an
/// `.rst` under `_templates/`, `_static/` or `_extra/` is a document.
/// Sphinx 9.1.0 prints this stream (`S/t19b7/specs/tmpl_default.json` ->
/// `S/t19b7/tmpl_default.out`).
#[test]
fn unset_template_and_asset_paths_leave_out_nothing() {
    let bogus = "T\n=\n\n.. bogus::\n";
    let files = [
        ("conf.py", "project = 'p'\n"),
        ("index.rst", "Index\n=====\n"),
        ("_templates/t.rst", bogus),
        ("_static/s.rst", bogus),
        ("_extra/e.rst", "E\n=\n"),
    ];
    let src = temp_source("t19b7-unset-asset-paths", &files);
    let out = out_dir("t19b7-unset-asset-paths");
    let (result, written) = warning_stream(&src, &out, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let sep = std::path::MAIN_SEPARATOR;
    let unknown = |dir: &str, name: &str| {
        format!(
            "<SRCDIR>/{dir}{sep}{name}:4: ERROR: Unknown directive type \"bogus\".\n\n\
             .. bogus:: [docutils]\n"
        )
    };
    let not_included = |dir: &str, name: &str| {
        format!(
            "<SRCDIR>/{dir}{sep}{name}: WARNING: document isn't included in any toctree \
             [toc.not_included]\n"
        )
    };
    assert_eq!(
        written,
        [
            unknown("_static", "s.rst"),
            unknown("_templates", "t.rst"),
            not_included("_extra", "e.rst"),
            not_included("_static", "s.rst"),
            not_included("_templates", "t.rst"),
        ]
        .concat()
    );
}

/// On Unix a backslash is no separator: Sphinx's `path2doc` replaces only
/// `os.path.sep` (`canon_path`, `SP/sphinx/util/osutil.py:35-43`), so
/// `\x.rst` is the document `\x`, which sorts after `[x` and before `a`, a
/// toctree entry `\x` names it, and its page is `\x.html`. Sphinx 9.1.0
/// prints this stream (`S/t19b7/specs/backslash_e2e.json` ->
/// `S/t19b7/backslash_e2e.base.out`).
#[cfg(unix)]
#[test]
fn a_backslash_in_a_unix_file_name_stays_in_its_docname() {
    let bogus = |title: &str| format!("{title}\n{}\n\n.. bogus::\n", "=".repeat(title.len()));
    let (x, y, a) = (bogus("X"), bogus("Y"), bogus("A"));
    let files = [
        ("conf.py", "project = 'p'\n"),
        ("index.rst", "Index\n=====\n\n.. toctree::\n\n   \\x\n"),
        ("\\x.rst", x.as_str()),
        ("[x.rst", y.as_str()),
        ("a.rst", a.as_str()),
    ];
    let src = temp_source("t19b7-backslash", &files);
    let out = out_dir("t19b7-backslash");
    let (result, written) = warning_stream(&src, &out, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let unknown = |name: &str| {
        format!("<SRCDIR>/{name}:4: ERROR: Unknown directive type \"bogus\".\n\n.. bogus:: [docutils]\n")
    };
    let not_included = |name: &str| {
        format!(
            "<SRCDIR>/{name}: WARNING: document isn't included in any toctree [toc.not_included]\n"
        )
    };
    assert_eq!(
        written,
        [
            unknown("[x.rst"),
            unknown("\\x.rst"),
            unknown("a.rst"),
            not_included("[x.rst"),
            not_included("a.rst"),
        ]
        .concat()
    );
    // A file name, not a rooted path: on Unix `\` is no separator.
    let page = out.join(["\\", "x.html"].concat());
    assert!(page.is_file(), "the page of \\x");
}

/// A file name the file system stores decomposed (`cafe` and U+0301) is
/// the document `café`: a composed toctree entry names it, and a composed
/// `exclude_patterns` entry excludes it. Sphinx 9.1.0 builds both projects
/// with an empty stream (scratch tfinal/fix1/item6/nfd_name.out,
/// nfd_exclude.out). Run on macOS only, where the oracle ran: its file
/// system keeps the decomposed name and opens it by the composed one too,
/// while on Linux and Windows Sphinx opens the composed name and ignores
/// the document as unreadable, which sphinx-ultra, opening the name the file
/// system returned, does not emulate (a documented divergence).
#[cfg(target_os = "macos")]
#[test]
fn a_decomposed_file_name_is_its_composed_docname() {
    let decomposed = "cafe\u{301}.rst";
    let rows: [(&str, &str, &str); 2] = [
        (
            "tfinal-nfd-name",
            "project = 'p'\n",
            "Index\n=====\n\n.. toctree::\n\n   caf\u{e9}\n",
        ),
        (
            "tfinal-nfd-exclude",
            "project = 'p'\nexclude_patterns = ['caf\u{e9}.rst']\n",
            "Index\n=====\n\nText.\n",
        ),
    ];
    for (test, conf, index) in rows {
        let files = [
            ("conf.py", conf),
            ("index.rst", index),
            (decomposed, "Cafe\n====\n\nText.\n"),
        ];
        let src = temp_source(test, &files);
        let (result, written) = warning_stream(&src, &out_dir(test), &[]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(written, "", "{test}");
    }
}

/// A logger warning's location goes through Sphinx's `doc2path`
/// (`SphinxLogRecordTranslator`, `SP/sphinx/util/logging.py:500-525`;
/// `Project.doc2path`, `SP/sphinx/project.py:114-128`): `location=docname`
/// and `(docname, lineno)` name the file the document was discovered in,
/// `.rst` or `.txt`, while a `(source, line)` tuple, which passes a source
/// path where a docname goes, finds no document of that name and takes
/// `source_suffix[0]` after it. Sphinx 9.1.0 prints exactly these records
/// for both orders of the two suffixes (probe `scratchpad/t17c/p3_misc.py`,
/// `loc_rst_first` and `loc_txt_first`).
#[test]
fn logger_locations_use_the_first_source_suffix() {
    for (order, first) in [("'.rst', '.txt'", ".rst"), ("'.txt', '.rst'", ".txt")] {
        let name = format!("first-source-suffix{first}");
        let src = temp_source(
            &name,
            &[
                (
                    "conf.py",
                    &format!(
                        "project = 'p'\nsource_suffix = [{order}]\n\
                         default_role = 'nonexistent'\n"
                    ),
                ),
                (
                    "index.rst",
                    "Index\n=====\n\n.. toctree::\n\n   notes\n\n\
                     .. code-block:: python\n   :emphasize-lines: 5\n\n   x = 1\n\n\
                     .. hlist::\n\n   text\n",
                ),
                (
                    "notes.txt",
                    "Notes\n=====\n\n.. code-block:: python\n   :emphasize-lines: 7\n\n   \
                     y = 2\n\n.. hlist::\n\n   more\n",
                ),
            ],
        );
        let (result, written, out) = sphinx_build_warnings(&name, &src, &[]);

        assert!(result.status.success(), "stderr: {}", stderr_of(&result));
        let source = sphinx_ultra::utils::canonicalize_simplified(&src).unwrap();
        let path = |name: String| source.join(name).display().to_string();
        assert_eq!(
            written,
            format!(
                "{index}: WARNING: default role nonexistent not found\n\
                 {index_tuple}:8: WARNING: line number spec is out of range(1-1): '5'\n\
                 {index}:13: WARNING: .. hlist content is not a list\n\
                 {notes}: WARNING: default role nonexistent not found\n\
                 {notes_tuple}:4: WARNING: line number spec is out of range(1-1): '7'\n\
                 {notes}:9: WARNING: .. hlist content is not a list\n",
                index = path("index.rst".to_string()),
                index_tuple = path(format!("index.rst{first}")),
                notes = path("notes.txt".to_string()),
                notes_tuple = path(format!("notes.txt{first}")),
            ),
            "source_suffix = [{order}]"
        );
        assert!(out.join("notes.html").is_file(), "notes.txt is a document");
    }
}

/// `-D source_suffix=<text>` sets one suffix: the option is typed `Any`
/// (`SP/sphinx/config.py:243`), so `convert_overrides` passes the text as
/// given and `convert_source_suffix` makes it `{text: 'restructuredtext'}`
/// (`:354-358`, `:636-667`). With `.txt` the `.txt` files are the
/// documents, the `.rst` beside them is none, and a toctree entry is
/// stripped of `.txt`. Sphinx 9.1.0 prints exactly this record and writes
/// these pages (probe `scratchpad/t17c/p3_misc.py`, `D_txt_design`).
#[test]
fn a_source_suffix_override_names_the_suffix_documents_end_with() {
    let src = temp_source(
        "source-suffix-override-txt",
        &[
            (
                "index.txt",
                "Index\n=====\n\n.. toctree::\n\n   page.txt\n   other\n",
            ),
            ("page.txt", "Page\n====\n\ntxt page.\n"),
            ("other.rst", "Other\n=====\n\nrst page.\n"),
        ],
    );
    let (result, written, out) = sphinx_build_warnings(
        "source-suffix-override-txt",
        &src,
        &["-D", "source_suffix=.txt"],
    );

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let index = sphinx_ultra::utils::canonicalize_simplified(&src)
        .unwrap()
        .join("index.txt");
    assert_eq!(
        written,
        format!(
            "{}:4: WARNING: toctree contains reference to nonexisting document 'other' \
             [toc.not_readable]\n",
            index.display()
        )
    );
    assert!(out.join("index.html").is_file() && out.join("page.html").is_file());
    assert!(!out.join("other.html").exists(), "other.rst is no document");
}

/// Sphinx's read stops when the documents it read do not include the root
/// document (`SP/sphinx/builders/__init__.py:527-568`): a `SphinxError`,
/// after the read's records, exit 2. Its path is `doc2path(root_doc)`,
/// `<srcdir>/<root_doc><source_suffix[0]>` for a document the project has
/// no file for, and its message names the first reason that holds, each
/// pattern matched against that path, absolute: a built-in exclude pattern,
/// a conf.py exclude pattern (`**index.rst`; `index.rst`, which matches
/// only the relative path, leads to the generic message), custom
/// include patterns none of which matches (`[]`, which matches no file,
/// included), otherwise the generic one, as for `-D source_suffix=.txt` on
/// a project of `.rst` files. A `.#index.rst` root is a file discovery
/// leaves out, by the built-in pattern `.#*`; a root under
/// `html_static_path` is one too, which the message does not name. Sphinx
/// raises the error on purpose, so the report ends with it
/// ([`root_document_error`]). Probed on Sphinx 9.1.0
/// (`scratchpad/t17c-fix1/p4_root.py`: `D_txt_records`, `exclude_starstar`,
/// `exclude_relative`, `include_custom`, `builtin_dot_hash`,
/// `builtin_dot_hash_file`; `scratchpad/t17c-fix3/p3_include_empty.py`:
/// `include_empty`; `scratchpad/t17c-fix3/p1c_root_variants.py`:
/// `root_under_static`). The native subcommand has no such rule; with
/// `include_patterns = []` it finds no document either.
#[test]
fn a_read_that_did_not_find_the_root_document_exits_two() {
    let index = ("index.rst", "Index\n=====\n\n.. toctree::\n\n   a\n");
    let a = ("a.rst", "A\n=\n\nSee :nope:`x` here.\n");
    let a_record = "<SRCDIR>/a.rst:4: ERROR: Unknown interpreted text role \"nope\". [docutils]\n";
    let unable = |message: &str| root_document_error(message);
    let generic = |path: &str| {
        unable(&format!(
            "({path}). The master document must be within the source directory or a \
             subdirectory of it."
        ))
    };

    let stream = crash_stream(
        "t17c-root-d-txt",
        &[
            index,
            a,
            ("other.txt", "Other\n=====\n\nSee :nope:`y` here.\n"),
        ],
        &[],
        &["-D", "source_suffix=.txt"],
    );
    assert_eq!(
        stream,
        format!(
            "<SRCDIR>/other.txt:4: ERROR: Unknown interpreted text role \"nope\". [docutils]\n{}",
            generic("<SRCDIR>/index.txt")
        )
    );

    let stream = crash_stream(
        "t17c-root-excluded",
        &[
            (
                "conf.py",
                "project = 'p'\nexclude_patterns = ['_build', '**index.rst']\n",
            ),
            index,
            a,
        ],
        &[],
        &[],
    );
    assert_eq!(
        stream,
        format!(
            "{a_record}{}",
            unable(
                "(<SRCDIR>/index.rst) because it matches an exclude pattern specified in \
                 conf.py, '**index.rst'. Please remove this pattern from conf.py."
            )
        )
    );

    let stream = crash_stream(
        "t17c-root-excluded-relative",
        &[
            (
                "conf.py",
                "project = 'p'\nexclude_patterns = ['index.rst']\n",
            ),
            index,
            a,
        ],
        &[],
        &[],
    );
    assert_eq!(
        stream,
        format!("{a_record}{}", generic("<SRCDIR>/index.rst"))
    );

    let stream = crash_stream(
        "t17c-root-not-included",
        &[
            ("conf.py", "project = 'p'\ninclude_patterns = ['a.rst']\n"),
            index,
            a,
        ],
        &[],
        &[],
    );
    assert_eq!(
        stream,
        format!(
            "{a_record}{}",
            unable(
                "(<SRCDIR>/index.rst) because it is not included in the custom \
                 include_patterns = ['a.rst']. Ensure that a pattern in include_patterns \
                 matches the master document."
            )
        )
    );

    let built_in = unable(
        "(<SRCDIR>/.#index.rst) because it matches a built-in exclude pattern '**/.#*'. \
         Please move your master document to a different location.",
    );
    let stream = crash_stream(
        "t17c-root-built-in",
        &[
            ("conf.py", "project = 'p'\nroot_doc = '.#index'\n"),
            index,
            a,
        ],
        &[],
        &[],
    );
    assert_eq!(stream, format!("{a_record}{built_in}"));
    let stream = crash_stream(
        "t17c-root-built-in-file",
        &[
            ("conf.py", "project = 'p'\nroot_doc = '.#index'\n"),
            index,
            a,
            (".#index.rst", "X\n=\n"),
        ],
        &[],
        &[],
    );
    assert_eq!(stream, format!("{a_record}{built_in}"));
    // A root discovery leaves out because it lies under an asset path is
    // named by neither variant: the check names only the built-in patterns
    // and conf.py's `exclude_patterns`.
    let stream = crash_stream(
        "t17c-root-under-static",
        &[
            (
                "conf.py",
                "project = 'p'\nroot_doc = '_static/index'\nhtml_static_path = ['_static']\n",
            ),
            index,
            a,
            ("_static/index.rst", index.1),
        ],
        &[],
        &[],
    );
    // `doc2path` spells the path with the platform's separators
    // (`SP/sphinx/project.py:114-128`): `_static\index.rst` on Windows.
    let under_static = format!("<SRCDIR>/_static{}index.rst", std::path::MAIN_SEPARATOR);
    assert_eq!(stream, format!("{a_record}{}", generic(&under_static)));

    let include_empty = [
        ("conf.py", "project = 'p'\ninclude_patterns = []\n"),
        index,
        a,
    ];
    let stream = crash_stream("t17c-root-include-empty", &include_empty, &[], &[]);
    assert_eq!(
        stream,
        unable(
            "(<SRCDIR>/index.rst) because it is not included in the custom include_patterns \
             = []. Ensure that a pattern in include_patterns matches the master document."
        )
    );
    let src = temp_source("t17c-root-include-empty-native", &include_empty);
    let out = out_dir("t17c-root-include-empty-native");
    let result = build(&src, &out, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(!out.join("index.html").exists() && !out.join("a.html").exists());

    // The native subcommand builds the documents it has, root or none.
    let src = temp_source(
        "t17c-root-excluded-native",
        &[
            (
                "conf.py",
                "project = 'p'\nexclude_patterns = ['_build', '**index.rst']\n",
            ),
            index,
            a,
        ],
    );
    let out = out_dir("t17c-root-excluded-native");
    let result = build(&src, &out, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(out.join("a.html").is_file() && !out.join("index.html").exists());
}

/// Sphinx's `check_master_doc` (`SP/sphinx/config.py:861-883`), the
/// `env-get-outdated` handler its read runs once discovery is done: when
/// the root document is `index` (the default, or `index` set in conf.py or
/// with `-D root_doc=index`), `index` is no document and `contents` is, it
/// warns and makes `contents` the root. The root-document check then
/// passes, the orphan check spares `contents`, and every page is written.
/// The record prints after `builder-inited`'s (intersphinx's) and before
/// the read's, on every build: Sphinx pickles the configuration it
/// changed, so its next build finds `master_doc` changed and reads every
/// document again (`[config changed ('master_doc')]`), which is why the
/// warm builds print `contents`'s read record too. Nothing falls back when
/// `index` is a document, when `contents` is none (excluded, or only a
/// `sub/contents`), or when the root is another document. Probed on Sphinx
/// 9.1.0 (`scratchpad/t17c-fix2/p1_contents.py`, `p2_records.py`).
#[test]
fn a_missing_index_falls_back_to_a_contents_root_document() {
    const FALLBACK: &str = "WARNING: Sphinx now uses \"index\" as the master document by \
                            default. To keep pre-2.0 behaviour, set \"master_doc = \
                            'contents'\".\n";
    let contents = (
        "contents.rst",
        "Contents\n========\n\n.. toctree::\n\n   a\n",
    );
    let a = ("a.rst", "A\n=\n\nText.\n");

    let src = temp_source(
        "t17c-contents-records",
        &[
            (
                "conf.py",
                "project = 'p'\nhtml_logo = 'missing.png'\n\
                 extensions = ['sphinx.ext.intersphinx']\n\
                 intersphinx_mapping = {'x': ('https://example.invalid/', 'bad.inv')}\n",
            ),
            (
                "bad.inv",
                "Not a Sphinx inventory header\nsome other content\n",
            ),
            (
                "contents.rst",
                "Contents\n========\n\n.. toctree::\n\n   a\n\nSee :nope:`x` here.\n",
            ),
            ("a.rst", "A\n=\n\nSee :ref:`nowhere`.\n"),
            ("orphan.rst", "Orphan\n======\n\nNot in a toctree.\n"),
        ],
    );
    let out = out_dir("t17c-contents-records");
    let stream = format!(
        "WARNING: logo file 'missing.png' does not exist\n\
         WARNING: failed to reach any of the inventories with the following issues:\n\
         unknown or unsupported inventory version: ValueError('invalid inventory header: Not \
         a Sphinx inventory header')\n\
         {FALLBACK}\
         <SRCDIR>/contents.rst:8: ERROR: Unknown interpreted text role \"nope\". [docutils]\n\
         <SRCDIR>/orphan.rst: WARNING: document isn't included in any toctree \
         [toc.not_included]\n\
         <SRCDIR>/a.rst:4: WARNING: undefined label: 'nowhere' [ref.ref]\n"
    );
    for build in ["cold", "warm", "warm again"] {
        let (result, written) = warning_stream(&src, &out, &[]);
        assert!(
            result.status.success(),
            "{build}: stderr: {}",
            stderr_of(&result)
        );
        assert_eq!(written, stream, "{build}");
    }
    for page in ["a", "contents", "orphan"] {
        assert!(out.join(format!("{page}.html")).is_file(), "{page}.html");
    }
    assert!(!out.join("index.html").exists());

    // The root is `index` however it is set, and `index` is no document
    // discovery found, an excluded `index.rst` included.
    let index = ("index.rst", "Index\n=====\n");
    for (test, conf, files, extra) in [
        (
            "t17c-contents-default",
            "project = 'p'\n",
            &[contents, a][..],
            &[][..],
        ),
        (
            "t17c-contents-root-doc",
            "project = 'p'\nroot_doc = 'index'\n",
            &[contents, a][..],
            &[][..],
        ),
        (
            "t17c-contents-master-doc",
            "project = 'p'\nmaster_doc = 'index'\n",
            &[contents, a][..],
            &[][..],
        ),
        (
            "t17c-contents-d-root-doc",
            "project = 'p'\n",
            &[contents, a][..],
            &["-D", "root_doc=index"][..],
        ),
        (
            "t17c-contents-index-excluded",
            "project = 'p'\nexclude_patterns = ['index.rst']\n",
            &[contents, a, index][..],
            &[][..],
        ),
    ] {
        let mut project = vec![("conf.py", conf)];
        project.extend_from_slice(files);
        let src = temp_source(test, &project);
        let out = out_dir(test);
        let (result, written) = warning_stream(&src, &out, extra);
        assert!(
            result.status.success(),
            "{test}: stderr: {}",
            stderr_of(&result)
        );
        assert_eq!(written, FALLBACK, "{test}");
        assert!(
            out.join("a.html").is_file() && out.join("contents.html").is_file(),
            "{test}"
        );
    }

    // The record counts toward `-W`.
    let src = temp_source("t17c-contents-fail-on-warning", &[contents, a]);
    let (result, written) =
        warning_stream(&src, &out_dir("t17c-contents-fail-on-warning"), &["-W"]);
    assert_eq!(
        result.status.code(),
        Some(1),
        "stderr: {}",
        stderr_of(&result)
    );
    assert_eq!(written, FALLBACK);

    // With `index` a document nothing falls back: `contents` is an orphan.
    let src = temp_source(
        "t17c-contents-and-index",
        &[
            ("index.rst", "Index\n=====\n\n.. toctree::\n\n   a\n"),
            contents,
            a,
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir("t17c-contents-and-index"), &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(
        written,
        "<SRCDIR>/contents.rst: WARNING: document isn't included in any toctree \
         [toc.not_included]\n"
    );

    // With `contents` no document, or another root, the root check stops
    // the build.
    let unable = |path: &str| {
        root_document_error(&format!(
            "({path}). The master document must be within the source directory or a \
             subdirectory of it."
        ))
    };
    for (test, conf, files, path) in [
        (
            "t17c-contents-other-root",
            "project = 'p'\nroot_doc = 'other'\n",
            &[contents, a][..],
            "<SRCDIR>/other.rst",
        ),
        (
            "t17c-contents-excluded",
            "project = 'p'\nexclude_patterns = ['contents.rst']\n",
            &[contents, a][..],
            "<SRCDIR>/index.rst",
        ),
        (
            "t17c-contents-in-sub",
            "project = 'p'\n",
            &[("sub/contents.rst", "Contents\n========\n"), a][..],
            "<SRCDIR>/index.rst",
        ),
    ] {
        let mut project = vec![("conf.py", conf)];
        project.extend_from_slice(files);
        assert_eq!(
            crash_stream(test, &project, &[], &[]),
            unable(path),
            "{test}"
        );
    }

    // A document this crate cannot read stops the build after the record:
    // the configuration error of
    // `a_source_suffix_this_crate_cannot_build_is_a_configuration_error`,
    // where Sphinx reads `a` and `contents` first and stops at `readme`.
    let src = temp_source(
        "t17c-contents-markdown",
        &[
            (
                "conf.py",
                "project = 'p'\n\
                 source_suffix = {'.rst': 'restructuredtext', '.md': 'markdown'}\n",
            ),
            contents,
            a,
            ("readme.md", "# Readme\n"),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir("t17c-contents-markdown"), &[]);
    assert_eq!(
        result.status.code(),
        Some(2),
        "stderr: {}",
        stderr_of(&result)
    );
    assert_eq!(
        written,
        format!(
            "{FALLBACK}\nConfiguration error!\n\n    sphinx.errors.ConfigError: source_suffix \
             maps '.md' to the file type markdown, and the document 'readme' \
             (<SRCDIR>/readme.md) has that suffix: sphinx-ultra reads only reStructuredText \
             documents; set -D source_suffix=<suffix> to build the documents of one suffix \
             without editing conf.py\n"
        )
    );
}

/// `master_doc` and `root_doc` are one setting (`Config.__setattr__` copies
/// either into the other, `SP/sphinx/config.py:434-439`), which
/// `check_confval_types` reads as `master_doc` first (`:239-240`): the root
/// is the first of a `-D master_doc`, conf.py's `master_doc`, a
/// `-D root_doc` and conf.py's `root_doc`, whatever order conf.py assigns
/// them in or the overrides come in, and `index` without any. The project's
/// documents are all orphans but the root, so the orphan records name the
/// root by its absence. On a `contents` project, `-D master_doc=contents`
/// leaves nothing to fall back from, `-D master_doc=index` falls back over
/// conf.py's `root_doc = 'contents'`, and conf.py's `master_doc =
/// 'contents'` keeps `-D root_doc=index` from it. Sphinx 9.1.0 prints
/// exactly these records (`scratchpad/t17c-fix3/p2_root_alias.py`).
#[test]
fn master_doc_and_root_doc_are_one_setting() {
    const MASTER: &str = "master_doc = 'a'\n";
    const ROOT: &str = "root_doc = 'b'\n";
    const D_MASTER: [&str; 2] = ["-D", "master_doc=c"];
    const D_ROOT: [&str; 2] = ["-D", "root_doc=d"];
    let docs = ["index", "a", "b", "c", "d"];
    let pages: Vec<(String, String)> = docs
        .iter()
        .map(|doc| {
            let title = doc.to_uppercase();
            (
                format!("{doc}.rst"),
                format!("{title}\n{}\n\nText.\n", "=".repeat(title.len())),
            )
        })
        .collect();
    let both = [D_MASTER, D_ROOT].concat();
    let both_reversed = [D_ROOT, D_MASTER].concat();
    for (test, conf, extra, root) in [
        ("t17c-alias-none", String::new(), &[][..], "index"),
        ("t17c-alias-master", MASTER.to_string(), &[][..], "a"),
        ("t17c-alias-root", ROOT.to_string(), &[][..], "b"),
        ("t17c-alias-d-master", String::new(), &D_MASTER[..], "c"),
        ("t17c-alias-d-root", String::new(), &D_ROOT[..], "d"),
        (
            "t17c-alias-master-root",
            format!("{MASTER}{ROOT}"),
            &[][..],
            "a",
        ),
        (
            "t17c-alias-root-master",
            format!("{ROOT}{MASTER}"),
            &[][..],
            "a",
        ),
        (
            "t17c-alias-d-master-master",
            MASTER.to_string(),
            &D_MASTER[..],
            "c",
        ),
        (
            "t17c-alias-d-master-root",
            ROOT.to_string(),
            &D_MASTER[..],
            "c",
        ),
        (
            "t17c-alias-d-root-master",
            MASTER.to_string(),
            &D_ROOT[..],
            "a",
        ),
        ("t17c-alias-d-root-root", ROOT.to_string(), &D_ROOT[..], "d"),
        (
            "t17c-alias-d-root-both",
            format!("{MASTER}{ROOT}"),
            &D_ROOT[..],
            "a",
        ),
        (
            "t17c-alias-d-master-both",
            format!("{MASTER}{ROOT}"),
            &D_MASTER[..],
            "c",
        ),
        ("t17c-alias-d-both", String::new(), &both[..], "c"),
        (
            "t17c-alias-d-both-reversed",
            String::new(),
            &both_reversed[..],
            "c",
        ),
        (
            "t17c-alias-d-both-over-both",
            format!("{ROOT}{MASTER}"),
            &both_reversed[..],
            "c",
        ),
    ] {
        let conf = format!("project = 'p'\n{conf}");
        let mut files = vec![("conf.py", conf.as_str())];
        files.extend(
            pages
                .iter()
                .map(|(path, text)| (path.as_str(), text.as_str())),
        );
        let src = temp_source(test, &files);
        let out = out_dir(test);
        let (result, written) = warning_stream(&src, &out, extra);
        assert!(
            result.status.success(),
            "{test}: stderr: {}",
            stderr_of(&result)
        );
        let mut orphans: Vec<&str> = docs.iter().copied().filter(|doc| *doc != root).collect();
        orphans.sort();
        let expected: String = orphans
            .iter()
            .map(|doc| {
                format!(
                    "<SRCDIR>/{doc}.rst: WARNING: document isn't included in any toctree \
                     [toc.not_included]\n"
                )
            })
            .collect();
        assert_eq!(written, expected, "{test}");
        assert_eq!(srcdir_spelled(&result.stderr, &src), written, "{test}");
    }

    const FALLBACK: &str = "WARNING: Sphinx now uses \"index\" as the master document by \
                            default. To keep pre-2.0 behaviour, set \"master_doc = \
                            'contents'\".\n";
    let contents = (
        "contents.rst",
        "Contents\n========\n\n.. toctree::\n\n   a\n",
    );
    let a = ("a.rst", "A\n=\n\nText.\n");
    for (test, conf, extra, expected) in [
        (
            "t17c-alias-contents-d-master",
            "",
            &["-D", "master_doc=contents"][..],
            "",
        ),
        (
            "t17c-alias-contents-d-master-index",
            "",
            &["-D", "master_doc=index"][..],
            FALLBACK,
        ),
        (
            "t17c-alias-contents-root-d-master-index",
            "root_doc = 'contents'\n",
            &["-D", "master_doc=index"][..],
            FALLBACK,
        ),
        (
            "t17c-alias-contents-master-d-root-index",
            "master_doc = 'contents'\n",
            &["-D", "root_doc=index"][..],
            "",
        ),
    ] {
        let conf = format!("project = 'p'\n{conf}");
        let src = temp_source(test, &[("conf.py", conf.as_str()), contents, a]);
        let out = out_dir(test);
        let (result, written) = warning_stream(&src, &out, extra);
        assert!(
            result.status.success(),
            "{test}: stderr: {}",
            stderr_of(&result)
        );
        assert_eq!(written, expected, "{test}");
        assert_eq!(srcdir_spelled(&result.stderr, &src), written, "{test}");
        assert!(out.join("contents.html").is_file(), "{test}");
    }
}

/// An HTTP server on 127.0.0.1 that answers every request with `body` and
/// keeps the path of each `GET`: a remote intersphinx inventory, without
/// the network. It serves until the test process ends.
fn serve_inventory(body: Vec<u8>) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::Write;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let gets = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = gets.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") {
                match stream.read(&mut byte) {
                    Ok(1) => request.push(byte[0]),
                    _ => break,
                }
            }
            let request = String::from_utf8_lossy(&request);
            if let Some(path) = request.strip_prefix("GET ") {
                let path = path.split(' ').next().unwrap_or_default();
                seen.lock().unwrap().push(path.to_string());
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    (port, gets)
}

/// Sphinx keeps the inventories intersphinx fetched in its doctree
/// directory (`__intersphinx_cache__`), which neither a configuration
/// change nor `-E` deletes, and reads a project's file there whenever its
/// memory holds no inventory for the target URI and the file is younger
/// than `intersphinx_cache_limit` (`SP/sphinx/ext/intersphinx/_load.py:
/// 264-280`). So a project fetches its inventory once: cold, then never on
/// a warm build, a configuration change, `-E`, or a new target URI, whose
/// links take the bytes already fetched. That holds for the `contents`
/// fallback, whose every build is a configuration change too. Sphinx 9.1.0
/// fetches exactly this often, and resolves the reference on every build
/// (`scratchpad/t17c-fix3/p5_intersphinx_cache.py`): no record.
#[test]
fn the_inventory_cache_outlives_a_configuration_change() {
    let (port, gets) =
        serve_inventory(std::fs::read(fixture("intersphinx").join("local.inv")).unwrap());
    let conf = |uri: &str, extra: &str| {
        format!(
            "project = 'p'\nextensions = ['sphinx.ext.intersphinx']\n\
             intersphinx_mapping = {{'x': ('{uri}', None)}}\n{extra}"
        )
    };
    let base = format!("http://127.0.0.1:{port}/");
    // The build of `src` into `out`, `-q -w`, with no proxy between it and
    // the server: the paths it fetched, and its warning stream.
    let fetched = |src: &Path, out: &Path, extra: &[&str]| {
        let log = out.with_extension("w");
        let before = gets.lock().unwrap().len();
        let mut command = bin();
        command
            .arg(src)
            .arg(out)
            .args(["-q", "-w"])
            .arg(&log)
            .args(extra);
        for key in [
            "http_proxy",
            "HTTP_PROXY",
            "https_proxy",
            "HTTPS_PROXY",
            "all_proxy",
            "ALL_PROXY",
        ] {
            command.env_remove(key);
        }
        let result = command.output().expect("binary should run");
        assert!(result.status.success(), "stderr: {}", stderr_of(&result));
        let written = srcdir_spelled(&std::fs::read(&log).unwrap(), src);
        (gets.lock().unwrap()[before..].to_vec(), written)
    };
    let root = |name: &str| {
        (
            format!("{name}.rst"),
            "Root\n====\n\n.. toctree::\n\n   a\n\nSee :ref:`x:example`.\n".to_string(),
        )
    };
    let a = ("a.rst", "A\n=\n\nText.\n");

    let (index, index_text) = root("index");
    let control_conf = conf(&base, "");
    let src = temp_source(
        "t17c-inventory-cache",
        &[
            ("conf.py", control_conf.as_str()),
            (index.as_str(), index_text.as_str()),
            a,
        ],
    );
    let out = out_dir("t17c-inventory-cache");
    let inventory = vec!["/objects.inv".to_string()];
    assert_eq!(
        fetched(&src, &out, &[]),
        (inventory.clone(), String::new()),
        "cold"
    );
    assert_eq!(fetched(&src, &out, &[]), (vec![], String::new()), "warm");
    std::fs::write(src.join("conf.py"), conf(&base, "html_title = 'T'\n")).unwrap();
    assert_eq!(fetched(&src, &out, &[]), (vec![], String::new()), "changed");
    assert_eq!(fetched(&src, &out, &["-E"]), (vec![], String::new()), "-E");
    let moved = format!("{base}v2/");
    std::fs::write(src.join("conf.py"), conf(&moved, "html_title = 'T'\n")).unwrap();
    assert_eq!(fetched(&src, &out, &[]), (vec![], String::new()), "moved");

    const FALLBACK: &str = "WARNING: Sphinx now uses \"index\" as the master document by \
                            default. To keep pre-2.0 behaviour, set \"master_doc = \
                            'contents'\".\n";
    let (contents, contents_text) = root("contents");
    let src = temp_source(
        "t17c-inventory-cache-fallback",
        &[
            ("conf.py", control_conf.as_str()),
            (contents.as_str(), contents_text.as_str()),
            a,
        ],
    );
    let out = out_dir("t17c-inventory-cache-fallback");
    let fallback = FALLBACK.to_string();
    assert_eq!(
        fetched(&src, &out, &[]),
        (inventory, fallback.clone()),
        "cold"
    );
    for build in ["warm", "warm again"] {
        assert_eq!(
            fetched(&src, &out, &[]),
            (vec![], fallback.clone()),
            "{build}"
        );
    }
}

/// `-D source_suffix=.rst,.txt` is the one suffix `.rst,.txt`: no comma
/// splits it, as none splits Sphinx's (see the test above). The project's
/// documents are the files whose name ends with it, `index.rst,.txt`
/// alone, whose page is `index.html`; `page.rst` and `page.txt` are none,
/// and the toctree entry `page.rst,.txt` is stripped to `page`. Sphinx
/// 9.1.0 prints exactly these records and writes this page (probe
/// `scratchpad/t17c/p3_misc.py`, `D_rst_txt_design`).
#[test]
fn a_source_suffix_override_is_not_split_on_commas() {
    let src = temp_source(
        "source-suffix-override-comma",
        &[
            (
                "index.rst,.txt",
                "Index\n=====\n\n.. toctree::\n\n   page\n   page.rst,.txt\n",
            ),
            ("page.rst", "Page\n====\n\nrst page.\n"),
            ("page.txt", "Page\n====\n\ntxt page.\n"),
        ],
    );
    let (result, written, out) = sphinx_build_warnings(
        "source-suffix-override-comma",
        &src,
        &["-D", "source_suffix=.rst,.txt"],
    );

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let index = sphinx_ultra::utils::canonicalize_simplified(&src)
        .unwrap()
        .join("index.rst,.txt");
    let record = format!(
        "{}:4: WARNING: toctree contains reference to nonexisting document 'page' \
         [toc.not_readable]\n",
        index.display()
    );
    assert_eq!(written, format!("{record}{record}"));
    assert!(out.join("index.html").is_file());
    assert!(
        !out.join("page.html").exists(),
        "neither page file is a document"
    );
}

/// A `source_suffix` value that is no string, list or dict is Sphinx's own
/// `ConfigError`, raised where `convert_source_suffix` runs (`config-inited`
/// @800, `SP/sphinx/config.py:636-667`), after the records logged before it
/// (`deprecate_source_encoding` @790; probe `scratchpad/t17c/
/// p7_config_error.py`).
///
/// A file type other than `restructuredtext` is no error while no document
/// has it, in this crate as in Sphinx, which builds such a project as if the
/// suffix were not there (probe `scratchpad/t17c-fix1/p1_filetype.py`:
/// `md_type_no_md_file`, `md_type_md_excluded`, Sphinx 9.1.0's whole `-w`).
/// A document of that type that discovery finds, after `exclude_patterns`
/// apply, stops the build before any document is read, with a
/// configuration error naming it: this crate has no parser for it. Sphinx
/// reads such a document through the parser an extension registers for it,
/// and stops at it without one (`Source parser for markdown not
/// registered`, after the records of the documents read before it:
/// `md_type_md_file`), a deliberate divergence. `-D source_suffix`
/// replaces what `conf.py` says, as Sphinx's does: the project then builds
/// with the records Sphinx prints for it (probe `scratchpad/t17c/
/// p1_suffix.py`, `dict_md_D`).
#[test]
fn a_source_suffix_this_crate_cannot_build_is_a_configuration_error() {
    let src = temp_source(
        "source-suffix-int",
        &[
            (
                "conf.py",
                "project = 'p'\nsource_encoding = 'latin-1'\nsource_suffix = 5\n",
            ),
            ("index.rst", "Index\n=====\n"),
        ],
    );
    let (result, written, _) = sphinx_build_warnings("source-suffix-int", &src, &[]);
    assert_eq!(
        result.status.code(),
        Some(2),
        "stderr: {}",
        stderr_of(&result)
    );
    assert_eq!(
        written,
        "WARNING: Support for source encodings other than UTF-8 is deprecated and will be \
         removed in Sphinx 10. Please comment at \
         https://github.com/sphinx-doc/sphinx/issues/13665 if this causes a problem.\n\
         \nConfiguration error!\n\n    sphinx.errors.ConfigError: The config value \
         `source_suffix' expects a dictionary, a string, or a list of strings. Got `5' instead \
         (type <class 'int'>).\n"
    );

    let markdown = "project = 'p'\n\
                    source_suffix = {'.rst': 'restructuredtext', '.md': 'markdown'}\n";
    let index = (
        "index.rst",
        "Index\n=====\n\n.. toctree::\n\n   notes\n   readme\n   notes.txt\n\n\
         :doc:`notes` :doc:`readme`\n",
    );
    let notes = ("notes.txt", "Notes\n=====\n\nPlain *text* file.\n");
    let readme = ("readme.md", "# Readme\n\nSome *markdown*.\n");
    // What Sphinx 9.1.0 prints for the project once `readme.md` is no
    // document, whichever way it is not.
    let records = |src: &Path| {
        let index = sphinx_ultra::utils::canonicalize_simplified(src)
            .unwrap()
            .join("index.rst");
        let index = index.display();
        format!(
            "{index}:4: WARNING: toctree contains reference to nonexisting document 'notes' \
             [toc.not_readable]\n\
             {index}:4: WARNING: toctree contains reference to nonexisting document 'readme' \
             [toc.not_readable]\n\
             {index}:4: WARNING: toctree contains reference to nonexisting document \
             'notes.txt' [toc.not_readable]\n\
             {index}:10: WARNING: unknown document: 'notes' [ref.doc]\n\
             {index}:10: WARNING: unknown document: 'readme' [ref.doc]\n"
        )
    };

    let src = temp_source(
        "source-suffix-markdown-unused",
        &[("conf.py", markdown), index, notes],
    );
    let (result, written, _) = sphinx_build_warnings("source-suffix-markdown-unused", &src, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, records(&src));

    let src = temp_source(
        "source-suffix-markdown-excluded",
        &[
            (
                "conf.py",
                &format!("{markdown}exclude_patterns = ['readme.md']\n"),
            ),
            index,
            notes,
            readme,
        ],
    );
    let (result, written, _) = sphinx_build_warnings("source-suffix-markdown-excluded", &src, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, records(&src));

    // The report of the project at `src` holding `readme.md`.
    let report = |src: &Path| {
        format!(
            "\nConfiguration error!\n\n    sphinx.errors.ConfigError: source_suffix maps '.md' \
             to the file type markdown, and the document 'readme' ({}) has that suffix: \
             sphinx-ultra reads only reStructuredText documents; set -D source_suffix=<suffix> \
             to build the documents of one suffix without editing conf.py\n",
            sphinx_ultra::utils::canonicalize_simplified(src)
                .unwrap()
                .join("readme.md")
                .display()
        )
    };
    let src = temp_source(
        "source-suffix-markdown",
        &[("conf.py", markdown), index, notes, readme],
    );
    let (result, written, _) = sphinx_build_warnings("source-suffix-markdown", &src, &[]);
    assert_eq!(
        result.status.code(),
        Some(2),
        "stderr: {}",
        stderr_of(&result)
    );
    let report_here = report(&src);
    assert_eq!(written, report_here);
    assert!(
        stderr_of(&result).ends_with(&report_here),
        "stderr: {}",
        stderr_of(&result)
    );
    // The native subcommand stops with exit 1, and its advice names the
    // sphinx-build form of the command, since `sphinx-ultra build` takes
    // no `-D`.
    let native = build(&src, &out_dir("source-suffix-markdown-native"), &[]);
    assert_eq!(native.status.code(), Some(1), "{}", stderr_of(&native));
    let native_error = format!(
        "Error: source_suffix maps '.md' to the file type markdown, and the document 'readme' \
         ({}) has that suffix: sphinx-ultra reads only reStructuredText documents; run \
         `sphinx-ultra SOURCEDIR OUTPUTDIR -D source_suffix=<suffix>` (`sphinx-ultra build` \
         takes no -D) to build the documents of one suffix without editing conf.py",
        sphinx_ultra::utils::canonicalize_simplified(&src)
            .unwrap()
            .join("readme.md")
            .display()
    );
    assert!(
        stderr_of(&native).lines().any(|line| line == native_error),
        "{}",
        stderr_of(&native)
    );

    let (result, written, out) = sphinx_build_warnings(
        "source-suffix-markdown-override",
        &src,
        &["-D", "source_suffix=.rst"],
    );
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, records(&src));
    assert!(!out.join("readme.html").exists());

    // The records the build prints before discovery print first.
    let src = temp_source(
        "source-suffix-markdown-records",
        &[
            (
                "conf.py",
                &format!("{markdown}source_encoding = 'latin-1'\n"),
            ),
            index,
            notes,
            readme,
        ],
    );
    let (result, written, _) = sphinx_build_warnings("source-suffix-markdown-records", &src, &[]);
    assert_eq!(
        result.status.code(),
        Some(2),
        "stderr: {}",
        stderr_of(&result)
    );
    assert_eq!(
        written,
        format!(
            "WARNING: Support for source encodings other than UTF-8 is deprecated and will be \
             removed in Sphinx 10. Please comment at \
             https://github.com/sphinx-doc/sphinx/issues/13665 if this causes a problem.\n\
             {}",
            report(&src)
        )
    );
}

/// Decision 13: a `source_suffix` list holding an item that is no string
/// is one Sphinx 9.1.0 keeps (`dict.fromkeys`) and crashes on when its
/// discovery first tests a file name against it (`TypeError`,
/// `Project.path2doc`), which with a fresh environment it does while it
/// sets its application up: after every `config-inited` record (the type
/// check and `check_primary_domain` among them), before `builder-inited`
/// loads the inventories, whose record it never prints. An item Python
/// cannot hash crashes `convert_source_suffix` itself, a `config-inited`
/// handler, before the records of the handlers after it. `-D
/// source_suffix` replaces either. Probes `scratchpad/t17c/p1_suffix.py`
/// (`list_nonstr`), `scratchpad/t17c-fix1/p5c_nonstr_records.py`.
#[test]
fn a_source_suffix_item_sphinx_crashes_on_exits_two() {
    const ENCODING: &str = "WARNING: Support for source encodings other than UTF-8 is \
                            deprecated and will be removed in Sphinx 10. Please comment at \
                            https://github.com/sphinx-doc/sphinx/issues/13665 if this causes a \
                            problem.\n";
    const CHECKS: &str = "WARNING: The config value `maximum_signature_line_length' has type \
                          `str'; expected `NoneType' or `int'.\n\
                          WARNING: primary_domain 'nope' not found, ignored.\n";
    let conf = |source_suffix: &str| {
        format!(
            "project = 'p'\nsource_encoding = 'latin-1'\nmaximum_signature_line_length = 'x'\n\
             primary_domain = 'nope'\nextensions = ['sphinx.ext.intersphinx']\n\
             intersphinx_mapping = {{'x': ('https://example.invalid/', 'missing.inv')}}\n\
             source_suffix = {source_suffix}\n"
        )
    };

    let conf_int = conf("['.rst', 1]");
    let stream = crash_stream(
        "t17c-suffix-int-item",
        &[("conf.py", &conf_int), ("index.rst", "Index\n=====\n")],
        &[],
        &[],
    );
    assert_eq!(
        stream,
        format!(
            "{ENCODING}{CHECKS}{}",
            crash_report(
                None,
                "TypeError: endswith first arg must be str or a tuple of str, not int",
                None
            )
        )
    );

    let conf_list = conf("['.rst', ['.txt']]");
    let stream = crash_stream(
        "t17c-suffix-list-item",
        &[("conf.py", &conf_list), ("index.rst", "Index\n=====\n")],
        &[],
        &[],
    );
    assert_eq!(
        stream,
        format!(
            "{ENCODING}{}",
            crash_report(
                Some("Extension error (sphinx.config)"),
                "sphinx.errors.ExtensionError: Handler <function convert_source_suffix at \
                 0x...> for event 'config-inited' threw an exception (exception: unhashable \
                 type: 'list')",
                None
            )
        )
    );

    let src = temp_source(
        "t17c-suffix-int-item-override",
        &[
            (
                "conf.py",
                "project = 'p'\nsource_encoding = 'latin-1'\nmaximum_signature_line_length = \
                 'x'\nprimary_domain = 'nope'\nsource_suffix = ['.rst', 1]\n",
            ),
            ("index.rst", "Index\n=====\n"),
        ],
    );
    let (result, written, out) = sphinx_build_warnings(
        "t17c-suffix-int-item-override",
        &src,
        &["-D", "source_suffix=.rst"],
    );
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, format!("{ENCODING}{CHECKS}"));
    assert!(out.join("index.html").is_file());
}

/// `TocTree.parse_content` tells an excluded entry from a nonexisting one
/// by matching `exclude_patterns` against `doc2path(entry, False)`, which
/// for a document the project does not have is the entry plus
/// `source_suffix[0]` (`SP/sphinx/directives/other.py:150-166`): under
/// `exclude_patterns = ['missing.txt']`, `missing` is excluded when `.txt`
/// comes first and nonexisting when `.rst` does. Probed on Sphinx 9.1.0
/// (`scratchpad/t17c/p3_misc.py`, `exc_rst_first` and `exc_txt_first`).
#[test]
fn a_toctree_entry_is_matched_against_exclude_patterns_with_the_first_source_suffix() {
    for (order, first, verdict) in [
        (
            "'.rst', '.txt'",
            "rst",
            "nonexisting document 'missing' [toc.not_readable]",
        ),
        (
            "'.txt', '.rst'",
            "txt",
            "excluded document 'missing' [toc.excluded]",
        ),
    ] {
        let name = format!("toctree-excluded-first-suffix-{first}");
        let src = temp_source(
            &name,
            &[
                (
                    "conf.py",
                    &format!(
                        "project = 'p'\nsource_suffix = [{order}]\n\
                         exclude_patterns = ['missing.txt']\n"
                    ),
                ),
                (
                    "index.rst",
                    "Index\n=====\n\n.. toctree::\n\n   missing\n   gone\n",
                ),
            ],
        );
        let (result, written, _) = sphinx_build_warnings(&name, &src, &[]);

        assert!(result.status.success(), "stderr: {}", stderr_of(&result));
        let index = sphinx_ultra::utils::canonicalize_simplified(&src)
            .unwrap()
            .join("index.rst");
        let index = index.display();
        assert_eq!(
            written,
            format!(
                "{index}:4: WARNING: toctree contains reference to {verdict}\n\
                 {index}:4: WARNING: toctree contains reference to nonexisting document 'gone' \
                 [toc.not_readable]\n"
            ),
            "source_suffix = [{order}]"
        );
    }
}

/// Two files mapping to one docname are not two documents: every piece of
/// per-document state downstream of discovery is keyed by docname alone,
/// so one of them has to go (`Project.discover`,
/// `SP/sphinx/project.py:64-79`). Under `source_suffix = ['.rst', '.txt']`
/// `page.rst` and `page.txt` collide (`page.md` beside them is no
/// document), and Sphinx keeps the first its walk yields, which takes a
/// directory's files in sorted order: `page.rst`, in either order of the
/// suffixes. It warns `multiple files found for the document "page"` once
/// on every build, cold or warm, since discovery runs on each, which `-W`
/// turns into a failure. Probed on Sphinx 9.1.0 (`scratchpad/t17c/
/// p3_misc.py`, `collision`, `collision_txt_first`).
#[test]
fn two_files_for_one_docname_warn_and_keep_the_first_in_sorted_order() {
    for order in ["'.rst', '.txt'", "'.txt', '.rst'"] {
        let name = format!("duplicate-docname-{}", &order[2..5]);
        let src = out_dir(&format!("{name}-src"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(
            src.join("conf.py"),
            format!("project = 'p'\nsource_suffix = [{order}]\n"),
        )
        .unwrap();
        std::fs::write(
            src.join("index.rst"),
            "Index\n=====\n\n.. toctree::\n\n   page\n",
        )
        .unwrap();
        std::fs::write(src.join("page.rst"), "Page RST\n========\n\nrst body.\n").unwrap();
        std::fs::write(src.join("page.md"), "Page MD\n=======\n\nmd body.\n").unwrap();
        std::fs::write(src.join("page.txt"), "Page TXT\n========\n\ntxt body.\n").unwrap();

        // The output directory persists across the two builds: the second
        // is warm.
        let out = out_dir(&format!("{name}-out"));
        let page = out.join("page.html");
        let mut cold = None;
        for build in ["cold", "warm"] {
            let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap()]);
            let stderr = stderr_of(&result);
            assert!(
                result.status.success(),
                "{order}, {build}: stderr: {stderr}"
            );
            assert_eq!(
                stderr
                    .matches("multiple files found for the document \"page\"")
                    .count(),
                1,
                "{order}, {build}: one record, stderr: {stderr}"
            );
            let rendered = std::fs::read_to_string(&page).unwrap();
            assert!(
                rendered.contains("rst body"),
                "{order}, {build}: page.rst wins: {rendered}"
            );
            // The defect this pins was an output page that alternated
            // between the two sources.
            assert_eq!(
                cold.get_or_insert_with(|| rendered.clone()),
                &rendered,
                "{order}: the page must not alternate between the sources"
            );
        }
        let strict = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-W"]);
        assert_eq!(
            strict.status.code(),
            Some(1),
            "{order}: -W fails on the record, stderr: {}",
            stderr_of(&strict)
        );
    }
}

/// `:numbered:` takes an optional depth (`int_or_nothing` in Sphinx's
/// `TocTree.option_spec`), so `:numbered: 2` is the documented spelling of
/// the feature, not an error. The retained M1 directive validator had it
/// filed as a flag option and warned on every use, failing `-W` on a
/// project sphinx 9.1.0 builds clean.
#[test]
fn a_numbered_toctree_with_a_depth_builds_clean() {
    let src = out_dir("toctree-numbered-depth-src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("conf.py"), "project = 'p'\n").unwrap();
    std::fs::write(
        src.join("index.rst"),
        "Index\n=====\n\n.. toctree::\n   :numbered: 2\n   :maxdepth: 2\n\n   a\n",
    )
    .unwrap();
    std::fs::write(src.join("a.rst"), "A\n=\n\nBody.\n").unwrap();

    let out = out_dir("toctree-numbered-depth-out");
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-W"]);

    let stderr = stderr_of(&result);
    assert!(
        !stderr.contains("numbered option should not have a value"),
        "`:numbered: 2` is valid input, stderr: {stderr}"
    );
    assert!(
        result.status.success(),
        "sphinx builds this clean, so -W must pass, stderr: {stderr}"
    );
}

/// A `.. _label:` written above a figure/table/code-block labels it exactly
/// as the `:name:` option does — docutils' `PropagateTargets` moves the ids
/// onto the node before Sphinx numbers it. Numbering and `:numref:` must
/// agree on the propagated id, or every reference to such a node fails with
/// "Any number is not assigned" and takes `-W` down with it. sphinx 9.1.0
/// builds this project clean and renders `Fig. 1` / `Fig. 2`.
#[test]
fn a_label_above_a_figure_numbers_it_and_numref_resolves() {
    let src = out_dir("numfig-propagated-label-src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("conf.py"), "project = 'p'\nnumfig = True\n").unwrap();
    std::fs::write(src.join("pic.png"), b"x").unwrap();
    std::fs::write(
        src.join("index.rst"),
        "Index\n=====\n\n\
         .. figure:: pic.png\n   :name: fig1\n\n   A caption.\n\n\
         .. _fig2:\n\n.. figure:: pic.png\n\n   Another caption.\n\n\
         See :numref:`fig1` and :numref:`fig2`.\n",
    )
    .unwrap();

    let out = out_dir("numfig-propagated-label-out");
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-W"]);

    let stderr = stderr_of(&result);
    assert!(
        !stderr.contains("Any number is not assigned"),
        "the labelled figure must be numbered, stderr: {stderr}"
    );
    assert!(
        result.status.success(),
        "sphinx builds this clean, so -W must pass, stderr: {stderr}"
    );
}

/// `-W` and `-n` are operational flags, not configuration: adding either
/// must not invalidate the cache. Sphinx cannot invalidate on them
/// (`nitpicky`'s rebuild class is `''`, `warningiserror` is not a `Config`
/// value at all), and if this crate did, the forced cold read would re-emit
/// every read-phase warning — so the first `-W` run would fail and the next
/// identical one would pass.
#[test]
fn operational_flags_do_not_invalidate_the_cache() {
    let src = out_dir("cache-operational-flags-src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("index.rst"),
        "Index\n=====\n\n.. toctree::\n\n   a\n   b\n",
    )
    .unwrap();
    // b.rst redefines a.rst's label: one read-phase warning, emitted only
    // by a build that actually reads b.
    std::fs::write(src.join("a.rst"), ".. _dup:\n\nA\n=\n\nBody.\n").unwrap();
    std::fs::write(src.join("b.rst"), ".. _dup:\n\nB\n=\n\nBody.\n").unwrap();
    std::fs::write(src.join("conf.py"), "project = 'flags'\n").unwrap();

    // sphinx-build compat mode: incremental by default, and the only mode
    // that accepts both -W and -n.
    let out = out_dir("cache-operational-flags-out");
    let s = src.to_str().unwrap().to_string();
    let o = out.to_str().unwrap().to_string();

    let run1 = sphinx_build(&[&s, &o]);
    assert!(run1.status.success(), "stderr: {}", stderr_of(&run1));
    assert!(
        stderr_of(&run1).contains("duplicate label dup"),
        "the cold build reports the duplicate label, stderr: {}",
        stderr_of(&run1)
    );

    // The build's progress log, `Cache hits` among it, prints with `-v`:
    // without it sphinx-build mode's stderr is the warning stream alone.
    let run2 = sphinx_build(&[&s, &o, "-v"]);
    assert!(
        stderr_of(&run2).contains("Cache hits: 3"),
        "an unchanged project reads nothing, stderr: {}",
        stderr_of(&run2)
    );

    // Adding -W must not wipe the cache, and must not fail the build over
    // warnings a warm build never re-emits.
    let run3 = sphinx_build(&[&s, &o, "-W", "-v"]);
    assert!(
        stderr_of(&run3).contains("Cache hits: 3"),
        "-W must not invalidate the cache, stderr: {}",
        stderr_of(&run3)
    );
    let run4 = sphinx_build(&[&s, &o, "-W"]);
    assert_eq!(
        run3.status.success(),
        run4.status.success(),
        "two identical -W runs must agree on the exit code; \
         run3: {}\nrun4: {}",
        stderr_of(&run3),
        stderr_of(&run4)
    );
    assert!(
        run3.status.success() && run4.status.success(),
        "a warm -W build over an unchanged project has no warnings to fail on, \
         stderr: {}",
        stderr_of(&run3)
    );

    // Same for -n, and dropping the flags again is likewise free.
    let run5 = sphinx_build(&[&s, &o, "-n", "-v"]);
    assert!(
        stderr_of(&run5).contains("Cache hits: 3"),
        "-n must not invalidate the cache, stderr: {}",
        stderr_of(&run5)
    );
    let run6 = sphinx_build(&[&s, &o, "-v"]);
    assert!(
        stderr_of(&run6).contains("Cache hits: 3"),
        "dropping the flags must not invalidate the cache either, stderr: {}",
        stderr_of(&run6)
    );
}

#[test]
fn stats_prints_source_file_count() {
    let result = bin()
        .arg("stats")
        .arg("--source")
        .arg(fixture("basic"))
        .output()
        .expect("binary should run");

    assert!(result.status.success());
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(stdout.contains("Source files: 2"), "stats stdout: {stdout}");
}

// ---------------------------------------------------------------------------
// sphinx-build-compatible argument mode (ROADMAP M1 "CLI foundation").
//
// Parity targets below were measured against real sphinx-build 9.1.0
// (2026-08-07): -W collects all warnings and exits 1 with "(with warnings
// treated as errors)" — keep-going has been the default since Sphinx 8.1 and
// --keep-going is an accepted no-op; an unknown builder exits 2; -M html
// writes into OUTPUTDIR/html and prints "The HTML pages are in <dir>.";
// -M clean prints "Removing everything under '<dir>'..."; -q suppresses
// progress output but keeps WARNING lines; an unknown -D key warns
// "unknown config value 'x' in override, ignoring" and the build goes on.
// ---------------------------------------------------------------------------

/// sphinx-build style: `sphinx-ultra SOURCEDIR OUTPUTDIR [opts]`.
fn sphinx_build(args: &[&str]) -> Output {
    bin().args(args).output().expect("binary should run")
}

#[test]
fn sphinx_build_mode_positional() {
    let out = out_dir("sb-positional");
    let src = fixture("basic");
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-b", "html"]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(out.join("index.html").is_file());
    assert!(out.join("installation.html").is_file());
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        stdout.contains("The HTML pages are in"),
        "sphinx-build prints the final location line, stdout: {stdout}"
    );
}

#[test]
fn sphinx_build_mode_default_builder_is_html() {
    let out = out_dir("sb-default-builder");
    let src = fixture("basic");
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap()]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(out.join("index.html").is_file());
}

#[test]
fn sphinx_build_mode_unsupported_builder_exits_two() {
    let out = out_dir("sb-bad-builder");
    let src = fixture("basic");
    let result = sphinx_build(&["-b", "latex", src.to_str().unwrap(), out.to_str().unwrap()]);

    assert_eq!(
        result.status.code(),
        Some(2),
        "unknown builder exits 2 (sphinx-build parity), stderr: {}",
        stderr_of(&result)
    );
    assert!(
        stderr_of(&result).contains("latex"),
        "error must name the builder, stderr: {}",
        stderr_of(&result)
    );
}

#[test]
fn sphinx_build_make_mode_html_and_clean() {
    let out = out_dir("sb-make-mode");
    let src = fixture("basic");

    let result = sphinx_build(&["-M", "html", src.to_str().unwrap(), out.to_str().unwrap()]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(
        out.join("html/index.html").is_file(),
        "-M html writes into OUTPUTDIR/html (sphinx-build parity)"
    );
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(stdout.contains("The HTML pages are in"), "stdout: {stdout}");

    let clean = sphinx_build(&["-M", "clean", src.to_str().unwrap(), out.to_str().unwrap()]);
    assert!(clean.status.success(), "stderr: {}", stderr_of(&clean));
    assert!(
        !out.join("html").exists(),
        "-M clean removes everything under OUTPUTDIR"
    );
    assert!(out.exists(), "-M clean keeps OUTPUTDIR itself");
    assert!(
        String::from_utf8_lossy(&clean.stdout).contains("Removing everything under"),
        "-M clean prints sphinx-build's removal message"
    );

    // Nothing to clean: sphinx-build returns 0 silently.
    let gone = out_dir("sb-make-mode-gone");
    let noop = sphinx_build(&["-M", "clean", src.to_str().unwrap(), gone.to_str().unwrap()]);
    assert!(noop.status.success());
    assert!(
        !String::from_utf8_lossy(&noop.stdout).contains("Removing"),
        "-M clean on a missing dir is silent"
    );

    let bad = sphinx_build(&[
        "-M",
        "latexpdf",
        src.to_str().unwrap(),
        out.to_str().unwrap(),
    ]);
    assert_eq!(
        bad.status.code(),
        Some(2),
        "unsupported make-mode target exits 2, stderr: {}",
        stderr_of(&bad)
    );
}

#[test]
fn sphinx_build_d_override_excludes_file() {
    let out = out_dir("sb-D-exclude");
    let src = fixture("basic");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-D",
        "exclude_patterns=installation.rst",
    ]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(out.join("index.html").is_file());
    assert!(
        !out.join("installation.html").exists(),
        "-D exclude_patterns must reach file discovery"
    );
}

#[test]
fn sphinx_build_d_unknown_key_warns_and_continues() {
    let out = out_dir("sb-D-unknown");
    let src = fixture("basic");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-D",
        "totally_unknown_key=1",
    ]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(
        stderr_of(&result)
            .contains("unknown config value 'totally_unknown_key' in override, ignoring"),
        "sphinx-build warning text, stderr: {}",
        stderr_of(&result)
    );

    // Config-time warnings count toward -W, like every other warning.
    let out_w = out_dir("sb-D-unknown-W");
    let result_w = sphinx_build(&[
        src.to_str().unwrap(),
        out_w.to_str().unwrap(),
        "-D",
        "totally_unknown_key=1",
        "-W",
    ]);
    assert_eq!(
        result_w.status.code(),
        Some(1),
        "-W must see override warnings, stderr: {}",
        stderr_of(&result_w)
    );
}

/// The object-signature / py-domain config family is reachable from `-D`:
/// the booleans land in the bool branch, the ENUM key keeps whatever
/// string it is given while warning — exactly what sphinx's
/// `check_confval_types` does (probe E, task-2 brief) — and the two
/// `int | None` keys warn TOO: sphinx's `convert_overrides` keeps the raw
/// string for a None-default key and `check_confval_types` rejects its
/// type (probed, panel fix round B [18]; sphinx then crashes on the first
/// py signature, which this crate replaces with "unset").
#[test]
fn sphinx_build_d_reaches_the_object_signature_config_family() {
    let out = out_dir("sb-D-py-config");
    let src = fixture("basic");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-D",
        "add_function_parentheses=0",
        "-D",
        "toc_object_entries_show_parents=hide",
        "-D",
        "modindex_common_prefix=mypkg.",
    ]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(
        !stderr_of(&result).contains("unknown config value")
            && !stderr_of(&result).contains("The config value"),
        "every key in the family must be a known, well-typed setting, stderr: {}",
        stderr_of(&result)
    );

    // The `int | None` keys: sphinx's type warning, byte-exact, and the
    // build carries on.
    let typed = out_dir("sb-D-py-config-int-none");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        typed.to_str().unwrap(),
        "-D",
        "maximum_signature_line_length=88",
        "-D",
        "python_maximum_signature_line_length=0",
    ]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let stderr = stderr_of(&result);
    assert!(
        stderr.contains(
            "The config value `maximum_signature_line_length' has type `str'; expected \
             `NoneType' or `int'."
        ),
        "stderr: {stderr}"
    );
    assert!(
        stderr.contains(
            "The config value `python_maximum_signature_line_length' has type `str'; \
             expected `NoneType' or `int'."
        ),
        "stderr: {stderr}"
    );
    let typed_w = out_dir("sb-D-py-config-int-none-W");
    let result_w = sphinx_build(&[
        src.to_str().unwrap(),
        typed_w.to_str().unwrap(),
        "-D",
        "maximum_signature_line_length=88",
        "-W",
    ]);
    assert_eq!(
        result_w.status.code(),
        Some(1),
        "-W must see the type warning, stderr: {}",
        stderr_of(&result_w)
    );

    // An out-of-ENUM value warns and the build carries on with it.
    let bad = out_dir("sb-D-py-config-enum");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        bad.to_str().unwrap(),
        "-D",
        "toc_object_entries_show_parents=bogus",
    ]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(
        stderr_of(&result).contains(
            "The config value `toc_object_entries_show_parents` has to be a one of \
             frozenset({'domain', 'all', 'hide'}), but `bogus` is given."
        ),
        "sphinx's ENUM rejection text, stderr: {}",
        stderr_of(&result)
    );

    // ...and, being a config-time warning, it counts toward -W.
    let bad_w = out_dir("sb-D-py-config-enum-W");
    let result_w = sphinx_build(&[
        src.to_str().unwrap(),
        bad_w.to_str().unwrap(),
        "-D",
        "toc_object_entries_show_parents=bogus",
        "-W",
    ]);
    assert_eq!(
        result_w.status.code(),
        Some(1),
        "-W must see the ENUM warning, stderr: {}",
        stderr_of(&result_w)
    );
}

#[test]
fn sphinx_build_w_exits_one_with_sphinx_message() {
    let out = out_dir("sb-W");
    let src = fixture("basic_missing_ref");
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-W"]);

    assert_eq!(
        result.status.code(),
        Some(1),
        "stderr: {}",
        stderr_of(&result)
    );
    // Sphinx logs the summary on its status stream, stdout.
    assert!(
        String::from_utf8_lossy(&result.stdout).contains("with warnings treated as errors"),
        "sphinx 9.1 -W message, stdout: {}",
        String::from_utf8_lossy(&result.stdout)
    );

    // keep-going is the default since Sphinx 8.1; the flag is an accepted no-op.
    let out2 = out_dir("sb-W-keep-going");
    let result2 = sphinx_build(&[
        src.to_str().unwrap(),
        out2.to_str().unwrap(),
        "-W",
        "--keep-going",
    ]);
    assert_eq!(result2.status.code(), Some(1));
}

#[test]
fn sphinx_build_confdir_flag() {
    let sandbox = out_dir("sb-confdir");
    let confdir = sandbox.join("conf");
    std::fs::create_dir_all(&confdir).unwrap();
    std::fs::write(
        confdir.join("conf.py"),
        "project = 'Confdir Probe'\nexclude_patterns = ['installation.rst']\n",
    )
    .unwrap();
    let out = sandbox.join("out");
    let src = fixture("basic");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-c",
        confdir.to_str().unwrap(),
    ]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(
        !out.join("installation.html").exists(),
        "-c confdir conf.py must be honored"
    );
}

#[test]
fn sphinx_build_doctreedir_flag() {
    let sandbox = out_dir("sb-doctreedir");
    let doctrees = sandbox.join("trees");
    let out = sandbox.join("out");
    let src = fixture("basic");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-d",
        doctrees.to_str().unwrap(),
    ]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(
        doctrees.join(".config-fingerprint").is_file(),
        "-d must relocate the cache dir"
    );
    assert!(
        !out.join(".sphinx-ultra-cache").exists(),
        "default cache location must not be used when -d is given"
    );
}

/// With `-d DIR` the directory is the user's, where Sphinx only ever adds
/// files: a foreign file and a foreign directory survive the first build,
/// `-E` and a configuration change, while the cache's own stale entries
/// (a doctree, a document entry) are still emptied by the last two
/// (Sphinx 9.1.0 keeps the foreign entries through the same sequence:
/// scratch tfinal/fix1/item7/d_foreign.out).
#[test]
fn a_doctree_dir_keeps_the_entries_the_cache_did_not_write() {
    let test = "tfinal-d-foreign";
    let src = temp_source(test, &[("index.rst", "Index\n=====\n\nText.\n")]);
    let sandbox = out_dir(test);
    let shared = sandbox.join("shared");
    let out = sandbox.join("out");
    std::fs::create_dir_all(shared.join("keepme")).unwrap();
    std::fs::write(shared.join("notes.txt"), "precious\n").unwrap();
    std::fs::write(shared.join("keepme").join("data.bin"), "x\n").unwrap();
    let stale_doctree = shared.join("doctrees").join("stale.doctree");
    let stale_entry = shared.join(format!("{}.json", "0".repeat(64)));
    let plant = || {
        std::fs::create_dir_all(stale_doctree.parent().unwrap()).unwrap();
        std::fs::write(&stale_doctree, "stale").unwrap();
        std::fs::write(&stale_entry, "{}").unwrap();
    };
    let build = |extra: &[&str]| {
        let mut args = vec![
            src.to_str().unwrap(),
            out.to_str().unwrap(),
            "-q",
            "-d",
            shared.to_str().unwrap(),
        ];
        args.extend_from_slice(extra);
        let result = sphinx_build(&args);
        assert!(result.status.success(), "{extra:?}: {}", stderr_of(&result));
    };
    let foreign_survives = |step: &str| {
        assert_eq!(
            std::fs::read_to_string(shared.join("notes.txt")).unwrap(),
            "precious\n",
            "{step}"
        );
        assert!(shared.join("keepme").join("data.bin").is_file(), "{step}");
    };
    build(&[]);
    foreign_survives("first build");
    assert!(shared.join(".config-fingerprint").is_file());
    plant();
    build(&["-E"]);
    foreign_survives("-E");
    assert!(!stale_doctree.exists() && !stale_entry.exists(), "-E");
    plant();
    std::fs::write(src.join("conf.py"), "project = 'q'\n").unwrap();
    build(&[]);
    foreign_survives("configuration change");
    assert!(
        !stale_doctree.exists() && !stale_entry.exists(),
        "configuration change"
    );
}

/// A document nested to the parser's cap (`MAX_NEST_DEPTH`, 200 levels)
/// builds, then builds warm twice from the cache with the same exit
/// status: a warm build decodes its doctree on a read worker, whose stack
/// is set for it (the debug binary needs about 3.2 MiB, the default is
/// 2 MiB; scratch tfinal/fix1/item8/stack_measure.out). Sphinx 9.1.0
/// itself stops with `RecursionError` from about 150 levels (exit 2), a
/// cold-build difference this test does not touch. Not on Windows: its
/// main thread has a 1 MiB stack, which this change does not raise
/// (carried).
#[cfg(not(windows))]
#[test]
fn a_document_nested_to_the_cap_builds_warm_as_it_builds_cold() {
    let test = "tfinal-nest-warm";
    let index = format!("{}x\n", "- ".repeat(200));
    let src = temp_source(test, &[("index.rst", index.as_str())]);
    let out = out_dir(test);
    let statuses: Vec<Option<i32>> = (0..3)
        .map(|_| {
            sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-q"])
                .status
                .code()
        })
        .collect();
    assert!(statuses[0].is_some(), "{statuses:?}");
    assert_eq!(statuses, [statuses[0]; 3]);
}

/// `-j` larger than the documents runs one worker per document: Sphinx
/// 9.1.0 builds one document with `-j 100000`, exit 0, empty stream
/// (scratch tfinal/fix1/item8/j100000.out).
#[test]
fn a_job_count_past_the_documents_builds() {
    let test = "tfinal-j-100000";
    let src = temp_source(test, &[("index.rst", "T\n=\n\ntext\n")]);
    let (result, written) = warning_stream(&src, &out_dir(test), &["-j", "100000"]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(written, "");
}

/// A `nitpick_ignore_regex` pattern the `regex` crate rejects (a
/// look-ahead, a back-reference) ignores nothing, and the build says so
/// once per entry, as a conf.py notice outside the warning stream. The
/// stream keeps the four warnings (Sphinx 9.1.0, whose `re` reads both
/// patterns, prints two: a documented divergence; scratch
/// tfinal/fix1/item12/p11-nitpick-regex-lookahead.out). A build whose
/// patterns all compile prints no notice.
#[test]
fn an_unsupported_nitpick_ignore_regex_entry_is_noticed() {
    let test = "tfinal-nitpick-regex";
    let index = "Index\n=====\n\n:py:class:`typing.Foo` :py:class:`mypkg.Missing` :py:func:`xx` \
                 :py:func:`xy`\n";
    let src = temp_source(
        test,
        &[
            (
                "conf.py",
                "nitpicky = True\nnitpick_ignore_regex = [('py:class', r'(?!mypkg\\.).*'), \
                 ('py:func', r'(?P<a>x)(?P=a)')]\n",
            ),
            ("index.rst", index),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    let missing = |role: &str, target: &str| {
        format!(
            "<SRCDIR>/index.rst:4: WARNING: py:{role} reference target not found: {target} \
             [ref.{role}]\n"
        )
    };
    assert_eq!(
        written,
        [
            missing("class", "typing.Foo"),
            missing("class", "mypkg.Missing"),
            missing("func", "xx"),
            missing("func", "xy"),
        ]
        .concat()
    );
    let notice = |entry: &str| {
        format!(
            "] nitpick_ignore_regex entry {entry} uses regular-expression syntax sphinx-ultra \
             does not support; the entry ignores nothing"
        )
    };
    let stderr = stderr_of(&result);
    let notices: Vec<&str> = stderr
        .lines()
        .filter(|line| line.contains("nitpick_ignore_regex"))
        .collect();
    assert_eq!(notices.len(), 2, "{stderr}");
    assert!(
        notices[0].ends_with(&notice("('py:class', '(?!mypkg\\\\.).*')")),
        "{stderr}"
    );
    assert!(
        notices[1].ends_with(&notice("('py:func', '(?P<a>x)(?P=a)')")),
        "{stderr}"
    );

    // Patterns that compile: no notice.
    let test = "tfinal-nitpick-regex-ok";
    let src = temp_source(
        test,
        &[
            (
                "conf.py",
                "nitpicky = True\nnitpick_ignore_regex = [('py:class', r'typing\\..*')]\n",
            ),
            ("index.rst", index),
        ],
    );
    let (result, _) = warning_stream(&src, &out_dir(test), &[]);
    assert!(!stderr_of(&result).contains("nitpick_ignore_regex"));
}

#[test]
fn sphinx_build_incremental_by_default_and_fresh_env() {
    let sandbox = out_dir("sb-incremental");
    let out = sandbox.join("out");
    let src = fixture("basic");
    let s = src.to_str().unwrap();

    let run1 = sphinx_build(&[s, out.to_str().unwrap()]);
    assert!(run1.status.success(), "stderr: {}", stderr_of(&run1));

    // The build's progress log, `Cache hits` among it, prints with `-v`:
    // without it sphinx-build mode's stderr is the warning stream alone.
    let run2 = sphinx_build(&[s, out.to_str().unwrap(), "-v"]);
    assert!(
        stderr_of(&run2).contains("Cache hits: 2"),
        "compat mode is incremental by default (sphinx-build parity), stderr: {}",
        stderr_of(&run2)
    );

    let run3 = sphinx_build(&[s, out.to_str().unwrap(), "-E", "-v"]);
    assert!(
        stderr_of(&run3).contains("Cache hits: 0"),
        "-E discards the saved environment, stderr: {}",
        stderr_of(&run3)
    );

    let run4 = sphinx_build(&[s, out.to_str().unwrap(), "-a", "-v"]);
    assert!(
        stderr_of(&run4).contains("Cache hits: 0"),
        "-a rewrites all files, stderr: {}",
        stderr_of(&run4)
    );
}

/// `-q` keeps the warnings on stderr and drops the status lines the
/// default prints on stdout, as Sphinx 9.1.0 does: its default run ends
/// stdout with `build succeeded, 1 warning.`, its `-q` run prints nothing
/// there (probed: `S/t19b10/item7-sphinx-quiet.out`).
#[test]
fn sphinx_build_quiet_keeps_warnings() {
    let src = fixture("basic_missing_ref");
    let default_out = out_dir("sb-quiet-default");
    let default = sphinx_build(&[src.to_str().unwrap(), default_out.to_str().unwrap()]);
    assert!(default.status.success(), "stderr: {}", stderr_of(&default));
    let default_stdout = String::from_utf8_lossy(&default.stdout);
    assert!(
        default_stdout.contains("build succeeded, 1 warning."),
        "the default prints the status lines, stdout: {default_stdout}"
    );

    let out = out_dir("sb-quiet");
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-q"]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let stderr = stderr_of(&result);
    assert!(
        stderr.contains("WARNING: toctree contains reference"),
        "-q keeps warnings, stderr: {stderr}"
    );
    assert_eq!(
        String::from_utf8_lossy(&result.stdout),
        "",
        "-q drops the status lines"
    );
}

#[test]
fn sphinx_build_j_auto_and_a_flag_accepted() {
    let out = out_dir("sb-j-auto");
    let src = fixture("basic");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-j",
        "auto",
        "-A",
        "release_banner=1",
        "-t",
        "mytag",
        "-T",
    ]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(out.join("index.html").is_file());
}

#[test]
fn sphinx_build_filenames_accepted_with_warning() {
    let out = out_dir("sb-filenames");
    let src = fixture("basic");
    let file = src.join("index.rst");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        file.to_str().unwrap(),
    ]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(
        stderr_of(&result).contains("not supported yet"),
        "specific-file builds are honestly reported as unsupported, stderr: {}",
        stderr_of(&result)
    );
}

#[test]
fn source_dir_named_build_works_via_dot_slash() {
    let sandbox = out_dir("sb-dir-named-build");
    let src = sandbox.join("build");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("index.rst"), "Title\n=====\n\nBody.\n").unwrap();
    std::fs::write(src.join("conf.py"), "project = 'Named Build'\n").unwrap();
    let out = sandbox.join("out");

    let result = bin()
        .current_dir(&sandbox)
        .arg("./build")
        .arg(out.to_str().unwrap())
        .output()
        .expect("binary should run");

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(out.join("index.html").is_file());
}

#[test]
fn preset_rust_log_is_respected() {
    let out = out_dir("rust-log-respected");
    let result = bin()
        .env("RUST_LOG", "error")
        .arg("build")
        .arg("--source")
        .arg(fixture("basic_missing_ref"))
        .arg("--output")
        .arg(&out)
        .output()
        .expect("binary should run");

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let stderr = stderr_of(&result);
    assert!(
        !stderr.contains("WARNING") && !stderr.contains("INFO"),
        "RUST_LOG=error must silence warn/info logging (pre-set RUST_LOG wins), stderr: {stderr}"
    );
}

// ---------------------------------------------------------------------------
// Validation systems wired into the build (ROADMAP M1: directive/role
// validation on by default with false-positive heuristics fixed or demoted;
// cross-reference validation behind -n/nitpicky).
// ---------------------------------------------------------------------------

/// Write an inline source tree and return its dir. A minimal conf.py is
/// added unless the caller provides one (sphinx-build mode requires it).
fn temp_source(test_name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = out_dir(&format!("{test_name}-src"));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, content) in files {
        let path = dir.join(name.split('/').collect::<PathBuf>());
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }
    if !files.iter().any(|(name, _)| *name == "conf.py") {
        std::fs::write(dir.join("conf.py"), "project = 'Temp'\n").unwrap();
    }
    dir
}

#[test]
fn directive_validation_reports_real_problems() {
    let src = temp_source(
        "dv-problems",
        &[(
            "index.rst",
            "Title\n=====\n\n.. note::\n\n.. toctree::\n   :bogus:\n\n   self\n",
        )],
    );
    let out = out_dir("dv-problems");
    let result = build(&src, &out, &[]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let stderr = stderr_of(&result);
    assert!(
        stderr.contains("index.rst:4: WARNING: Note directive requires content"),
        "empty note must be flagged with file:line, stderr: {stderr}"
    );
    assert!(
        stderr.contains("Unknown option 'bogus' for toctree directive"),
        "bogus toctree option must be flagged, stderr: {stderr}"
    );

    // -W promotes validation warnings to a failing exit
    let out_w = out_dir("dv-problems-W");
    let result_w = build(&src, &out_w, &["-W"]);
    assert_eq!(
        result_w.status.code(),
        Some(1),
        "-W must see validation warnings, stderr: {}",
        stderr_of(&result_w)
    );
}

#[test]
fn directive_validation_silent_on_valid_sphinx() {
    let src = temp_source(
        "dv-valid",
        &[(
            "index.rst",
            "Title\n=====\n\n.. note:: One-line inline note.\n\n.. code-block::\n\n   no language, still fine\n\nSee :ref:`A Label With Spaces` in prose.\n\n.. _a label with spaces:\n\nSection\n-------\n\nBody.\n",
        )],
    );
    let out = out_dir("dv-valid");
    let result = build(&src, &out, &[]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let stderr = stderr_of(&result);
    for needle in [
        "Note directive",
        "No language",
        "cannot contain spaces",
        "lowercase",
    ] {
        assert!(
            !stderr.contains(needle),
            "valid Sphinx must not trigger '{needle}', stderr: {stderr}"
        );
    }
}

/// Sphinx has no counterpart to M1's directive and role validators, so
/// sphinx-build mode never runs them: an empty `note` gets no validator
/// record, on stderr or in the `-w` file, without any `-D`.
#[test]
fn sphinx_build_mode_runs_no_validation() {
    let src = temp_source(
        "sb-no-validation",
        &[("index.rst", "Title\n=====\n\n.. note::\n")],
    );
    let out = out_dir("sb-no-validation");
    let warnings = out_dir("sb-no-validation-log").join("warnings.txt");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-w",
        warnings.to_str().unwrap(),
    ]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let written = std::fs::read_to_string(&warnings).unwrap();
    for (sink, text) in [("stderr", stderr_of(&result)), ("-w file", written)] {
        assert!(
            !text.contains("Note directive requires content"),
            "{sink} holds a validator record: {text}"
        );
    }
}

/// `|today|` formats the build date, which Sphinx's `format_date` takes
/// from `SOURCE_DATE_EPOCH` when it is set, in UTC
/// (`SP/sphinx/util/i18n.py:268-282`): the binary reads it from its own
/// environment, once per build, and formats it with conf.py's
/// `today_fmt`, which `-D` overrides; `-D today=` replaces the date with
/// its text. The pages are 5b's, so the substituted text is read from the
/// search index, which is fed from the read doctree: one term per run.
#[test]
fn today_follows_source_date_epoch() {
    let src = temp_source(
        "sb-today",
        &[
            ("conf.py", "project = 'Temp'\ntoday_fmt = 'on%Y%m%d'\n"),
            ("index.rst", "Title\n=====\n\nBuilt |today|.\n"),
        ],
    );
    // 1700000000 is 2023-11-14T22:13:20Z, day 318 of the year. The search
    // index drops all-digit words, so each format leads with letters.
    for (name, extra, term) in [
        ("conf", &[][..], "on20231114"),
        ("fmt", &["-D", "today_fmt=day%j%y"][..], "day31823"),
        ("text", &["-D", "today=x19990101"][..], "x19990101"),
    ] {
        let out = out_dir(&format!("sb-today-{name}"));
        let mut args = vec![src.to_str().unwrap(), out.to_str().unwrap(), "-q"];
        args.extend_from_slice(extra);
        let result = bin()
            .args(&args)
            .env("SOURCE_DATE_EPOCH", "1700000000")
            .output()
            .expect("binary should run");
        assert!(result.status.success(), "{name}: {}", stderr_of(&result));
        let terms = search_value(&out)["terms"].clone();
        assert!(
            terms.get(term).is_some(),
            "{name}: no term {term:?} in {terms}"
        );
    }
}

/// The native subcommand keeps the validators, and `validate_directives`
/// in its configuration file still switches them off.
#[test]
fn native_validation_off_switch() {
    let src = temp_source(
        "native-dv-off",
        &[("index.rst", "Title\n=====\n\n.. note::\n")],
    );
    let conf = out_dir("native-dv-off-conf").join("off.yaml");
    std::fs::create_dir_all(conf.parent().unwrap()).unwrap();
    std::fs::write(&conf, "validate_directives: false\n").unwrap();

    let out = out_dir("native-dv-off");
    let off = bin()
        .arg("--config")
        .arg(&conf)
        .arg("build")
        .arg("--source")
        .arg(&src)
        .arg("--output")
        .arg(&out)
        .output()
        .expect("binary should run");
    assert!(off.status.success(), "stderr: {}", stderr_of(&off));
    assert!(
        !stderr_of(&off).contains("Note directive requires content"),
        "validate_directives: false must disable the pass, stderr: {}",
        stderr_of(&off)
    );

    let out_on = out_dir("native-dv-on");
    let on = build(&src, &out_on, &[]);
    assert!(on.status.success(), "stderr: {}", stderr_of(&on));
    assert!(
        stderr_of(&on).contains("index.rst:4: WARNING: Note directive requires content"),
        "the same project without the switch is validated, stderr: {}",
        stderr_of(&on)
    );
}

/// sphinx-build mode prints each record bare, the same bytes the `-w`
/// file gets (Sphinx's `TeeStripANSI`); under `-q` nothing else reaches
/// stderr — the closing summary is on the status stream, stdout.
#[test]
fn sphinx_build_mode_stderr_equals_warning_file() {
    let src = temp_source(
        "sb-stderr-is-w",
        &[("index.rst", "Title\n=====\n\n.. toctree::\n\n   missing\n")],
    );
    let out = out_dir("sb-stderr-is-w");
    let warnings = out_dir("sb-stderr-is-w-log").join("warnings.txt");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-q",
        "-w",
        warnings.to_str().unwrap(),
    ]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    // Strict UTF-8 on both sides, so the string comparison is byte-exact.
    let written = String::from_utf8(std::fs::read(&warnings).unwrap()).unwrap();
    let source = sphinx_ultra::utils::canonicalize_simplified(&src).unwrap();
    assert_eq!(
        written,
        format!(
            "{}:4: WARNING: toctree contains reference to nonexisting document 'missing' \
             [toc.not_readable]\n",
            source.join("index.rst").display()
        )
    );
    assert_eq!(String::from_utf8(result.stderr).unwrap(), written);
}

/// Decision 8 holds without `-q` too: Sphinx writes its status to stdout,
/// so its stderr is the warning stream alone, byte for byte the `-w` file,
/// and empty for a project with no warnings. `-q` empties stdout even with
/// extensions configured (Sphinx sets them up silently). The build's own
/// progress log needs `-v`.
#[test]
fn sphinx_build_mode_stderr_is_the_warning_stream_without_q() {
    let src = temp_source(
        "sb-stderr-noq",
        &[("index.rst", "Title\n=====\n\n.. toctree::\n\n   missing\n")],
    );
    let out = out_dir("sb-stderr-noq");
    let warnings = out_dir("sb-stderr-noq-log").join("warnings.txt");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-w",
        warnings.to_str().unwrap(),
    ]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let written = String::from_utf8(std::fs::read(&warnings).unwrap()).unwrap();
    assert!(written.contains("[toc.not_readable]"), "{written}");
    assert_eq!(String::from_utf8(result.stderr).unwrap(), written);

    let clean = temp_source(
        "sb-stderr-clean",
        &[
            (
                "conf.py",
                "extensions = ['sphinx.ext.autodoc', 'sphinx.ext.intersphinx']\n",
            ),
            ("index.rst", "Title\n=====\n\nBody.\n"),
        ],
    );
    let out = out_dir("sb-stderr-clean");
    let result = sphinx_build(&[clean.to_str().unwrap(), out.to_str().unwrap()]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(stderr_of(&result), "");
    let out = out_dir("sb-stderr-clean-q");
    let result = sphinx_build(&[clean.to_str().unwrap(), out.to_str().unwrap(), "-q"]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(String::from_utf8_lossy(&result.stdout), "");
    assert_eq!(stderr_of(&result), "");
}

/// A logger warning raised inside an included file prints the path Sphinx's
/// log translator makes of its location: a node location is the included
/// file made absolute, a tuple location goes through `doc2path`, which
/// appends `.rst` again. Bytes probed on Sphinx 9.1.0 (`-q -w`, cwd = the
/// source directory) for this very project.
#[test]
fn included_file_logger_warnings_spell_sphinx_paths() {
    let src = temp_source(
        "sb-included-logger",
        &[
            ("conf.py", "project = 'p'\n"),
            ("index.rst", "Index\n=====\n\n.. include:: part.inc\n"),
            (
                "part.inc",
                "Part para.\n\n.. literalinclude:: example.py\n   :lines: 1,99\n\n\
                 .. option:: =bad\n",
            ),
            ("example.py", "a = 1\nb = 2\n"),
        ],
    );
    let out = out_dir("sb-included-logger");
    let warnings = out_dir("sb-included-logger-log").join("warnings.txt");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-q",
        "-w",
        warnings.to_str().unwrap(),
    ]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let written = String::from_utf8(std::fs::read(&warnings).unwrap()).unwrap();
    let source = sphinx_ultra::utils::canonicalize_simplified(&src).unwrap();
    assert_eq!(
        written,
        format!(
            "{}:3: WARNING: line number spec is out of range(1-2): '1,99'\n\
             {}:6: WARNING: Malformed option description '=bad', should look like \"opt\", \
             \"-opt args\", \"--opt args\", \"/opt args\" or \"+opt args\"\n",
            source.join("part.inc.rst").display(),
            source.join("part.inc").display()
        )
    );
}

/// `suppress_warnings` drops a record before it is printed or counted,
/// and `show_warning_types = False` drops the ` [type.subtype]` suffix
/// (`sphinx/util/logging.py:415-450`, `:531-551`).
#[test]
fn suppressed_warnings_neither_print_nor_count() {
    let project = |name: &str, conf: &str| {
        temp_source(
            name,
            &[
                ("conf.py", conf),
                ("index.rst", "Index\n=====\n\nBody.\n"),
                ("orphan.rst", "Orphan\n======\n\nBody.\n"),
            ],
        )
    };
    let run = |src: &Path, name: &str| {
        let out = out_dir(name);
        let warnings = out_dir(&format!("{name}-log")).join("warnings.txt");
        let result = sphinx_build(&[
            src.to_str().unwrap(),
            out.to_str().unwrap(),
            "-q",
            "-W",
            "-w",
            warnings.to_str().unwrap(),
        ]);
        let written = std::fs::read_to_string(&warnings).unwrap();
        (result, written)
    };

    // The control: the orphan is the project's one record, and fails -W.
    let plain = project("suppress-control", "project = 'p'\n");
    let (result, written) = run(&plain, "suppress-control");
    let source = sphinx_ultra::utils::canonicalize_simplified(&plain).unwrap();
    let orphan = source.join("orphan.rst");
    assert_eq!(
        written,
        format!(
            "{}: WARNING: document isn't included in any toctree [toc.not_included]\n",
            orphan.display()
        )
    );
    assert_eq!(
        result.status.code(),
        Some(1),
        "stderr: {}",
        stderr_of(&result)
    );

    let suppressed = project(
        "suppress-on",
        "project = 'p'\nsuppress_warnings = ['toc.not_included']\n",
    );
    let (result, written) = run(&suppressed, "suppress-on");
    assert_eq!(
        result.status.code(),
        Some(0),
        "a suppressed record does not count toward -W, stderr: {}",
        stderr_of(&result)
    );
    assert_eq!(written, "", "a suppressed record is not written");
    assert_eq!(stderr_of(&result), "", "a suppressed record is not printed");

    let untyped = project(
        "suppress-untyped",
        "project = 'p'\nshow_warning_types = False\n",
    );
    let (result, written) = run(&untyped, "suppress-untyped");
    let source = sphinx_ultra::utils::canonicalize_simplified(&untyped).unwrap();
    let line = format!(
        "{}: WARNING: document isn't included in any toctree\n",
        source.join("orphan.rst").display()
    );
    assert_eq!(written, line);
    assert_eq!(stderr_of(&result), line);
    assert_eq!(result.status.code(), Some(1), "still a record under -W");
}

// ---------------------------------------------------------------------------
// docutils reporter records (wave 5a T8): every message the reporter creates
// at level WARNING or above prints as a `[docutils]` record, with the text it
// had when docutils created it, ordered by its creation among the document's
// parse records. Every pinned stream below is Sphinx 9.1.0's own `-q -w`
// output for the same project (cwd = the source directory), with the source
// directory spelled `<SRCDIR>`.
// ---------------------------------------------------------------------------

/// A `-q -w` sphinx-build run of `src` into `out`, with `extra` flags: the
/// run, and its `-w` file with the source directory spelled `<SRCDIR>` (and
/// the separator after it `/`, so one literal holds on every platform).
fn warning_stream(src: &Path, out: &Path, extra: &[&str]) -> (Output, String) {
    let log = out.with_extension("w");
    let _ = std::fs::remove_file(&log);
    let mut args = vec![
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-q",
        "-w",
        log.to_str().unwrap(),
    ];
    args.extend_from_slice(extra);
    let result = sphinx_build(&args);
    (result, srcdir_spelled(&std::fs::read(&log).unwrap(), src))
}

/// `bytes` as strict UTF-8 with the canonical `src` (and the separator
/// after it) spelled `<SRCDIR>/`, both as a path prints and as it prints
/// in a Python repr, which doubles each backslash of a Windows path.
fn srcdir_spelled(bytes: &[u8], src: &Path) -> String {
    let root = sphinx_ultra::utils::canonicalize_simplified(src).unwrap();
    let printed = format!("{}{}", root.display(), std::path::MAIN_SEPARATOR);
    String::from_utf8(bytes.to_vec())
        .unwrap()
        .replace(&printed, "<SRCDIR>/")
        .replace(&printed.replace('\\', "\\\\"), "<SRCDIR>/")
}

/// Rewrites `path` with its own bytes, so its mtime moves past the build
/// that read it.
fn touch(path: &Path) {
    let bytes = std::fs::read(path).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// The read records of `b.rst` in [`touched_document_reemits_its_records`].
const TOUCHED_B_RECORDS: &str = "\
<SRCDIR>/b.rst:6: ERROR: Unexpected indentation. [docutils]
<SRCDIR>/b.rst:8: WARNING: Inline emphasis start-string without end-string. [docutils]
";

/// The resolve records of `a.rst` and `d.rst`, in that docname order, in
/// [`touched_document_reemits_its_records`].
const UNDEFINED_LABEL_RECORDS: &str = "\
<SRCDIR>/a.rst:4: WARNING: undefined label: 'elsewhere' [ref.ref]
<SRCDIR>/d.rst:4: WARNING: undefined label: 'nowhere' [ref.ref]
";

/// Review Focus 1: a warm build re-reads the touched document and prints
/// its read records — all of them, in the cold build's order — and none of
/// the untouched documents' read records. Resolve records are recomputed
/// for every document on every build, so `a`'s and `d`'s `undefined
/// label`s follow, in sorted docname order: decision 6's documented
/// divergence from `-b html`, which writes, and so resolves, only the
/// outdated `b` (probed: Sphinx 9.1.0's warm `-b html` prints `b`'s two
/// records alone, its `-b dummy` prints them and then `a`'s and `d`'s, as
/// here).
#[test]
fn touched_document_reemits_its_records() {
    let src = temp_source(
        "t8-touch",
        &[
            (
                "index.rst",
                "Index\n=====\n\n.. toctree::\n\n   a\n   b\n   d\n\nSee *this.\n",
            ),
            ("a.rst", "A title\n=====\n\nSee :ref:`elsewhere`.\n"),
            ("b.rst", "B\n=\n\nPara\nmore\n   indented.\n\nAnd *more.\n"),
            ("d.rst", "D\n=\n\nSee :ref:`nowhere`.\n"),
        ],
    );
    let out = out_dir("t8-touch");

    let (cold, written) = warning_stream(&src, &out, &[]);
    assert!(cold.status.success(), "stderr: {}", stderr_of(&cold));
    assert_eq!(
        written,
        format!(
            "<SRCDIR>/a.rst:2: WARNING: Title underline too short.\n\nA title\n===== \
             [docutils]\n{TOUCHED_B_RECORDS}<SRCDIR>/index.rst:10: WARNING: Inline emphasis \
             start-string without end-string. [docutils]\n{UNDEFINED_LABEL_RECORDS}"
        )
    );

    touch(&src.join("b.rst"));
    let (warm, written) = warning_stream(&src, &out, &[]);
    assert!(warm.status.success(), "stderr: {}", stderr_of(&warm));
    assert_eq!(
        written,
        format!("{TOUCHED_B_RECORDS}{UNDEFINED_LABEL_RECORDS}")
    );
}

/// Review Focus 2: `-j 4` reads the documents in parallel — `e` is long,
/// so its read finishes after the others' — and still prints the stream of
/// `-j 1`: each document's records, in sorted docname order, each
/// document's parse records first, then its transforms' and collectors'
/// in transform order: `a`'s parse ERROR, `b`'s AnonymousHyperlinks (440)
/// mismatch, which has no line, `c`'s unreferenced footnote (622) and `d`'s
/// unreadable image (880), each after its document's later parse record. (Sphinx's own `-j 4` prints its
/// read chunks in completion order; the pinned stream is its `-j 1` one,
/// probed on Sphinx 9.1.0.)
#[test]
fn parallel_read_keeps_warning_order() {
    let long = (0..4000)
        .map(|n| format!("Paragraph {n} of filler text.\n\n"))
        .collect::<String>();
    let index = format!(
        "Index\n=====\n\n.. toctree::\n\n{}\nSee *this.\n",
        ('a'..='h').map(|d| format!("   {d}\n")).collect::<String>()
    );
    let e = format!("E\n=\n\n{long}Tail *e.\n");
    let src = temp_source(
        "t8-parallel",
        &[
            ("index.rst", &index),
            ("a.rst", "A\n=\n\nText\nmore\n   indented.\n\nPara *a.\n"),
            (
                "b.rst",
                "B\n=\n\nPara *b.\n\nSee `one`__ and `two`__.\n\n__ https://example.com\n",
            ),
            (
                "c.rst",
                "C\n=\n\n.. [1] An unreferenced footnote.\n\nPara *c.\n",
            ),
            ("d.rst", "D\n=\n\n.. image:: missing.png\n\nPara *d.\n"),
            ("e.rst", &e),
            ("f.rst", "F\n=\n\nClean.\n"),
            ("g.rst", "G\n=\n\nPara *g.\n"),
            ("h.rst", "H\n=\n\nText\nmore\n   indented.\n"),
        ],
    );
    let expected = "\
<SRCDIR>/a.rst:6: ERROR: Unexpected indentation. [docutils]
<SRCDIR>/a.rst:8: WARNING: Inline emphasis start-string without end-string. [docutils]
<SRCDIR>/b.rst:4: WARNING: Inline emphasis start-string without end-string. [docutils]
<SRCDIR>/b.rst:: ERROR: Anonymous hyperlink mismatch: 2 references but 1 targets.
See \"backrefs\" attribute for IDs. [docutils]
<SRCDIR>/c.rst:6: WARNING: Inline emphasis start-string without end-string. [docutils]
<SRCDIR>/c.rst:4: WARNING: Footnote [1] is not referenced. [ref.footnote]
<SRCDIR>/d.rst:6: WARNING: Inline emphasis start-string without end-string. [docutils]
<SRCDIR>/d.rst:4: WARNING: image file not readable: missing.png [image.not_readable]
<SRCDIR>/e.rst:8004: WARNING: Inline emphasis start-string without end-string. [docutils]
<SRCDIR>/g.rst:4: WARNING: Inline emphasis start-string without end-string. [docutils]
<SRCDIR>/h.rst:6: ERROR: Unexpected indentation. [docutils]
<SRCDIR>/index.rst:15: WARNING: Inline emphasis start-string without end-string. [docutils]
";

    for jobs in ["4", "1"] {
        let (result, written) = warning_stream(
            &src,
            &out_dir(&format!("t8-parallel-j{jobs}")),
            &["-j", jobs],
        );
        assert!(result.status.success(), "stderr: {}", stderr_of(&result));
        assert_eq!(written, expected, "-j {jobs}");
    }
}

/// Review Focus 4: a CRLF project prints the reporter records of its LF
/// twin byte for byte — line numbers, and a record's literal block, which
/// holds no carriage return.
#[test]
fn crlf_reporter_lines_match_lf() {
    let index = "Title\n====\n\n.. toctree::\n\n   part\n\nPara\nmore\n   indented.\n\n\
                 | line one\n| line *two\n\n.. note:: x\n   :name: t\n\n.. _t:\n\nEnd *star.\n";
    let part = "Part title\n=====\n\nText *x.\n";
    let expected = "\
<SRCDIR>/index.rst:2: WARNING: Title underline too short.

Title
==== [docutils]
<SRCDIR>/index.rst:10: ERROR: Unexpected indentation. [docutils]
<SRCDIR>/index.rst:13: WARNING: Inline emphasis start-string without end-string. [docutils]
<SRCDIR>/index.rst:18: WARNING: Duplicate explicit target name: \"t\". [docutils]
<SRCDIR>/index.rst:20: WARNING: Inline emphasis start-string without end-string. [docutils]
<SRCDIR>/part.rst:2: WARNING: Title underline too short.

Part title
===== [docutils]
<SRCDIR>/part.rst:4: WARNING: Inline emphasis start-string without end-string. [docutils]
";
    let crlf = |text: &str| text.replace('\n', "\r\n");
    let (crlf_index, crlf_part) = (crlf(index), crlf(part));
    for (name, index, part) in [
        ("t8-lf", index, part),
        ("t8-crlf", crlf_index.as_str(), crlf_part.as_str()),
    ] {
        let src = temp_source(name, &[("index.rst", index), ("part.rst", part)]);
        let (result, written) = warning_stream(&src, &out_dir(name), &[]);
        assert!(result.status.success(), "stderr: {}", stderr_of(&result));
        assert_eq!(written, expected, "{name}");
    }
}

/// Review Focus 3: Sphinx counts docutils' records in its warning total, so
/// `-W` fails a build whose only records are a reporter's, after printing
/// them; `suppress_warnings = ['docutils']` drops the records before they
/// are printed or counted, and the build passes.
#[test]
fn fail_on_warning_counts_reporter_records() {
    let records = "<SRCDIR>/b.rst:2: WARNING: Title underline too short.\n\nB title\n===== \
                   [docutils]\n<SRCDIR>/index.rst:2: WARNING: Title underline too short.\n\n\
                   Title\n==== [docutils]\n";
    let index = "Title\n====\n\n.. toctree::\n\n   b\n";
    let b = "B title\n=====\n\nBody.\n";
    let src = temp_source("t8-fail-on-warning", &[("index.rst", index), ("b.rst", b)]);
    let (result, written) = warning_stream(&src, &out_dir("t8-fail-on-warning"), &["-W"]);
    assert_eq!(written, records);
    assert_eq!(srcdir_spelled(&result.stderr, &src), records);
    assert_eq!(
        result.status.code(),
        Some(1),
        "stderr: {}",
        stderr_of(&result)
    );

    let suppressed = temp_source(
        "t8-fail-on-warning-suppressed",
        &[
            (
                "conf.py",
                "project = 'p'\nsuppress_warnings = ['docutils']\n",
            ),
            ("index.rst", index),
            ("b.rst", b),
        ],
    );
    let (result, written) = warning_stream(
        &suppressed,
        &out_dir("t8-fail-on-warning-suppressed"),
        &["-W"],
    );
    assert_eq!(written, "");
    assert_eq!(stderr_of(&result), "");
    assert_eq!(
        result.status.code(),
        Some(0),
        "stderr: {}",
        stderr_of(&result)
    );
}

/// The citation domain checks its citations once every document has been
/// read (`CitationDomain.check_consistency`,
/// `SP/sphinx/domains/citation.py:88-97`): a citation no document refers
/// to warns after every read-phase record, and after the toctree's own
/// consistency check, in the order the citations were noted. The location
/// is `(docname, lineno)`: the document's path and the citation's line,
/// which for a citation an included file holds is its line in that file.
/// Probed on Sphinx 9.1.0 (this project's warning stream).
#[test]
fn unreferenced_citation_warns_in_consistency() {
    let src = temp_source(
        "t13b-unreferenced",
        &[
            (
                "index.rst",
                "Index\n=====\n\n.. toctree::\n\n   a\n   b\n   d\n",
            ),
            (
                "a.rst",
                "A\n=\n\n.. [Z] Unreferenced.\n\n.. [Y] Referenced from b.\n",
            ),
            ("b.rst", "B\n=\n\nSee [Y]_ and *this.\n"),
            ("c.rst", "C\n=\n\nOrphan.\n"),
            ("d.rst", "D\n=\n\nIntro.\n\n.. include:: part.inc\n"),
            ("part.inc", "Part.\n\n.. [INC] Included, unreferenced.\n"),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir("t13b-unreferenced"), &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(
        written,
        "\
<SRCDIR>/b.rst:4: WARNING: Inline emphasis start-string without end-string. [docutils]
<SRCDIR>/c.rst: WARNING: document isn't included in any toctree [toc.not_included]
<SRCDIR>/a.rst:4: WARNING: Citation [Z] is not referenced. [ref.citation]
<SRCDIR>/d.rst:3: WARNING: Citation [INC] is not referenced. [ref.citation]
"
    );
}

/// A citation reference becomes a `pending_xref` into the citation domain
/// (619-017), which the write phase resolves against every document's
/// citations (`CitationDomain.resolve_xref`); one that names no citation
/// warns `citation not found` (`dangling_warnings`,
/// `SP/sphinx/domains/citation.py:37-39`), `[ref.ref]`, after the
/// consistency records. It is located where `copy_source_info` put it, the
/// source and the line of the reference's nearest ancestors that have one:
/// the paragraph's first line for both of `b`'s, the rubric's for the one
/// a rubric holds, the end of the rubric's directive block, and, for a
/// rubric in a list item, which has line 0, the item's line. Probed on
/// Sphinx 9.1.0 (this project's warning stream).
#[test]
fn citation_not_found_warns_at_resolve() {
    let src = temp_source(
        "t13b-not-found",
        &[
            ("index.rst", "Index\n=====\n\n.. toctree::\n\n   a\n   b\n"),
            ("a.rst", "A\n=\n\n.. [Z] Unreferenced.\n"),
            (
                "b.rst",
                "B\n=\n\nSee [W]_ here,\nand [Q]_ there.\n\n.. rubric:: Rubric [R]_\n\nText *b.\n\n\
                 - item\n\n  .. rubric:: Listed [L]_\n",
            ),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir("t13b-not-found"), &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(
        written,
        "\
<SRCDIR>/b.rst:9: WARNING: Inline emphasis start-string without end-string. [docutils]
<SRCDIR>/a.rst:4: WARNING: Citation [Z] is not referenced. [ref.citation]
<SRCDIR>/b.rst:4: WARNING: citation not found: W [ref.ref]
<SRCDIR>/b.rst:4: WARNING: citation not found: Q [ref.ref]
<SRCDIR>/b.rst:8: WARNING: citation not found: R [ref.ref]
<SRCDIR>/b.rst:11: WARNING: citation not found: L [ref.ref]
"
    );
}

/// A `:doc:` whose target is a URL names no document, and Sphinx says so
/// like for any other missing document (`dangling_warnings`,
/// `SP/sphinx/domains/std/__init__.py:790-796`): `unknown document`, with
/// the target as written (decision 17 ends the M1 carve-out that kept such
/// targets silent). Probed on Sphinx 9.1.0 (this project's warning
/// stream).
#[test]
fn doc_role_url_target_warns_unknown_document() {
    let src = temp_source(
        "t13b-doc-url",
        &[(
            "index.rst",
            "Title\n=====\n\nCall x.\nSee :doc:`https://example.com/page` and :doc:`missing`.\n",
        )],
    );
    let (result, written) = warning_stream(&src, &out_dir("t13b-doc-url"), &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(
        written,
        "\
<SRCDIR>/index.rst:4: WARNING: unknown document: 'https://example.com/page' [ref.doc]
<SRCDIR>/index.rst:4: WARNING: unknown document: 'missing' [ref.doc]
"
    );
}

/// Review Focus 3, for a transform's record: Sphinx counts docutils'
/// records in its warning total whichever stage made them, so `-W` fails a
/// build whose one record is AnonymousHyperlinks' (440) mismatch, after
/// printing it, to stderr and to `-w` alike. Probed on Sphinx 9.1.0 (the
/// record).
#[test]
fn fail_on_warning_counts_transform_records() {
    let record = "<SRCDIR>/index.rst:: ERROR: Anonymous hyperlink mismatch: 2 references but 1 \
                  targets.\nSee \"backrefs\" attribute for IDs. [docutils]\n";
    let src = temp_source(
        "t13b-fail-on-transform-record",
        &[(
            "index.rst",
            "Title\n=====\n\nSee `one`__ and `two`__.\n\n__ https://example.com\n",
        )],
    );
    let (result, written) =
        warning_stream(&src, &out_dir("t13b-fail-on-transform-record"), &["-W"]);
    assert_eq!(written, record);
    assert_eq!(srcdir_spelled(&result.stderr, &src), record);
    assert_eq!(
        result.status.code(),
        Some(1),
        "stderr: {}",
        stderr_of(&result)
    );
}

/// A reporter message raised inside an included file prints the included
/// file's source as `render_records` spells it, srcdir-relative, which is
/// docutils' own cwd-relative spelling when the cwd is the source directory
/// ([TW §5.2]: `circ_b.rst:3`), as here. The same file read as a document
/// of its own prints its absolute path.
#[test]
fn included_file_reporter_source_is_cwd_relative() {
    let src = temp_source(
        "t8-include",
        &[
            (
                "index.rst",
                "Index\n=====\n\nIntro *star.\n\n.. include:: part.rst\n\nAfter *star.\n",
            ),
            (
                "part.rst",
                "Part para.\n\nPart *star here.\n\nMore\ntext\n   indented.\n",
            ),
        ],
    );
    let out = out_dir("t8-include");
    let log = out.with_extension("w");
    let result = bin()
        .current_dir(&src)
        .args([
            ".",
            out.to_str().unwrap(),
            "-q",
            "-w",
            log.to_str().unwrap(),
        ])
        .output()
        .expect("binary should run");
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let emphasis = "WARNING: Inline emphasis start-string without end-string. [docutils]";
    let indentation = "ERROR: Unexpected indentation. [docutils]";
    assert_eq!(
        srcdir_spelled(&std::fs::read(&log).unwrap(), &src),
        format!(
            "<SRCDIR>/index.rst:4: {emphasis}\npart.rst:3: {emphasis}\npart.rst:7: {indentation}\n\
             <SRCDIR>/index.rst:8: {emphasis}\n<SRCDIR>/part.rst:3: {emphasis}\n\
             <SRCDIR>/part.rst:7: {indentation}\n"
        )
    );
}

/// A document's parse records print in the order the parse created them,
/// whichever channel logged them: a logger warning (the malformed option),
/// toctree warnings and reporter records interleave by their creation
/// sequence, not grouped by channel.
#[test]
fn parse_records_print_in_creation_order() {
    let src = temp_source(
        "t8-interleave",
        &[(
            "index.rst",
            "Index\n=====\n\n.. option:: =bad\n\n.. toctree::\n\n   missing\n\nSee *this.\n\n\
             .. toctree::\n\n   gone\n\n:unknownrole:`x`\n",
        )],
    );
    let (result, written) = warning_stream(&src, &out_dir("t8-interleave"), &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(
        written,
        "<SRCDIR>/index.rst:4: WARNING: Malformed option description '=bad', should look like \
         \"opt\", \"-opt args\", \"--opt args\", \"/opt args\" or \"+opt args\"\n\
         <SRCDIR>/index.rst:6: WARNING: toctree contains reference to nonexisting document \
         'missing' [toc.not_readable]\n\
         <SRCDIR>/index.rst:10: WARNING: Inline emphasis start-string without end-string. \
         [docutils]\n\
         <SRCDIR>/index.rst:12: WARNING: toctree contains reference to nonexisting document \
         'gone' [toc.not_readable]\n\
         <SRCDIR>/index.rst:16: ERROR: Unknown interpreted text role \"unknownrole\". \
         [docutils]\n"
    );
}

/// sphinx-build logs its closing summary on the status stream, stdout,
/// which `-q` silences (`sphinx/application.py:452-481`), never on the
/// warning stream: the summary is not a record. Bytes probed on Sphinx
/// 9.1.0: `build succeeded.` or `build succeeded, N warning(s).`, then a
/// blank line and the final location; under `-W` with a record,
/// `build finished with problems, …` and no final location. The final
/// location names the output directory as it was given, where Sphinx
/// names it relative to the working directory (`relpath(self.outdir)`,
/// `:483-490`): the absolute path the test passes prints as given here and
/// as `../…` there, a stdout-only divergence.
#[test]
fn closing_summary_goes_to_the_status_stream() {
    let run = |name: &str, body: &str, extra: &[&str]| {
        let src = temp_source(name, &[("index.rst", body)]);
        let out = out_dir(name);
        let mut args = vec![src.to_str().unwrap(), out.to_str().unwrap()];
        args.extend_from_slice(extra);
        (sphinx_build(&args), out)
    };
    let stdout = |result: &Output| String::from_utf8(result.stdout.clone()).unwrap();

    let (result, out) = run("t8-summary-clean", "Title\n=====\n\nBody.\n", &[]);
    assert_eq!(
        stdout(&result),
        format!(
            "build succeeded.\n\nThe HTML pages are in {}.\n",
            out.display()
        )
    );

    let (result, out) = run("t8-summary-one", "Title\n====\n\nBody.\n", &[]);
    assert_eq!(
        stdout(&result),
        format!(
            "build succeeded, 1 warning.\n\nThe HTML pages are in {}.\n",
            out.display()
        )
    );
    assert!(
        !stderr_of(&result).contains("build succeeded"),
        "stderr: {}",
        stderr_of(&result)
    );

    let (result, _) = run("t8-summary-quiet", "Title\n====\n\nBody.\n", &["-q"]);
    assert_eq!(stdout(&result), "");

    let (result, _) = run("t8-summary-w", "Title\n====\n\nBody.\n", &["-W"]);
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(
        stdout(&result),
        "build finished with problems, 1 warning (with warnings treated as errors).\n"
    );
}

/// Sphinx reads `<confdir>/docutils.conf`; this crate does not, and says so
/// once on stderr, outside the warning stream: the record-free build stays
/// record-free, the `-w` file empty and `-W` passing.
#[test]
fn docutils_conf_prints_a_notice_outside_the_stream() {
    let files = [("index.rst", "Title\n=====\n\nSection\n-------\n\nBody.\n")];
    let plain = temp_source("docutils-conf-control", &files);
    let configured = temp_source("docutils-conf", &files);
    std::fs::write(
        configured.join("docutils.conf"),
        "[general]\ninitial_header_level: 3\n",
    )
    .unwrap();

    let run = |src: &Path, name: &str| {
        let out = out_dir(name);
        let warnings = out_dir(&format!("{name}-log")).join("warnings.txt");
        let result = sphinx_build(&[
            src.to_str().unwrap(),
            out.to_str().unwrap(),
            "-q",
            "-W",
            "-w",
            warnings.to_str().unwrap(),
        ]);
        let written = std::fs::read_to_string(&warnings).unwrap();
        let page = std::fs::read(out.join("index.html")).unwrap();
        (result, written, page)
    };
    let (control, _, control_page) = run(&plain, "docutils-conf-control");
    assert!(control.status.success(), "stderr: {}", stderr_of(&control));

    let (result, written, page) = run(&configured, "docutils-conf");
    assert!(
        result.status.success(),
        "the notice is not counted by -W, stderr: {}",
        stderr_of(&result)
    );
    assert_eq!(written, "", "the notice is not a record of the -w file");
    assert_eq!(
        stderr_of(&result),
        format!(
            "NOTICE: docutils.conf is not read by sphinx-ultra: {}\n",
            configured.join("docutils.conf").display()
        ),
        "the notice prints once"
    );
    assert_eq!(page, control_page, "the build is otherwise unchanged");
}

/// The notice is written as the warning stream writes stderr: a stderr
/// whose reader is gone (a broken pipe) loses it, and the build goes on.
#[test]
fn docutils_conf_notice_survives_a_closed_stderr() {
    let src = temp_source(
        "docutils-conf-closed-stderr",
        &[("index.rst", "Title\n=====\n\nBody.\n")],
    );
    std::fs::write(src.join("docutils.conf"), "[general]\n").unwrap();
    let out = out_dir("docutils-conf-closed-stderr");
    let mut child = bin()
        .args([src.to_str().unwrap(), out.to_str().unwrap(), "-q"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("binary should run");
    // Close the pipe's read end before the build writes the notice.
    drop(child.stderr.take());
    let status = child.wait().expect("the build ends");
    assert_eq!(
        status.code(),
        Some(0),
        "a closed stderr does not abort the build"
    );
    assert!(out.join("index.html").is_file());
}

/// sphinx-build mode's own messages outside the warning stream are written
/// as the warning stream writes stderr: a stderr whose reader is gone
/// loses the refusal of a builder this crate does not have, and the exit
/// status still says it, as it says it with stderr open.
#[test]
fn an_unsupported_builder_exits_two_with_a_closed_stderr() {
    let src = temp_source(
        "unsupported-builder-closed-stderr",
        &[("index.rst", "Title\n=====\n\nBody.\n")],
    );
    let out = out_dir("unsupported-builder-closed-stderr");
    let mut child = bin()
        .args([src.to_str().unwrap(), out.to_str().unwrap(), "-b", "latex"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("binary should run");
    // Close the pipe's read end before the refusal is written.
    drop(child.stderr.take());
    let status = child.wait().expect("the build ends");
    assert_eq!(status.code(), Some(2), "a closed stderr does not panic");
}

#[test]
fn nitpicky_flags_broken_refs() {
    let src = temp_source(
        "nitpicky-broken",
        &[(
            "index.rst",
            "Title\n=====\n\nSee :doc:`missing_doc` and :ref:`missing-label`.\n",
        )],
    );

    // Without -n: `:doc:` and `:ref:` are `warn_dangling` roles, so Sphinx
    // reports them broken in a plain build too — `nitpicky` only widens the
    // warning to the roles that are *not* warn_dangling (and to the other
    // domains). Until the std domain landed, this crate reported neither
    // without -n; the environment-differential oracle (`doc_refs`,
    // `glossary_terms`, built with nitpicky off) is what settles it.
    let out_quiet = out_dir("nitpicky-broken-off");
    let result = build(&src, &out_quiet, &[]);
    assert!(result.status.success());
    let quiet_stderr = stderr_of(&result);
    assert!(
        quiet_stderr.contains("index.rst:4: WARNING: unknown document: 'missing_doc'")
            && quiet_stderr.contains("index.rst:4: WARNING: undefined label: 'missing-label'"),
        "warn_dangling roles report broken references without -n, stderr: {quiet_stderr}"
    );

    // With -n (compat mode): both broken refs warn, with line numbers
    let out = out_dir("nitpicky-broken-on");
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-n"]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let stderr = stderr_of(&result);
    assert!(
        stderr.contains("index.rst:4: WARNING: unknown document: 'missing_doc'"),
        "stderr: {stderr}"
    );
    assert!(
        stderr.contains("index.rst:4: WARNING: undefined label: 'missing-label'"),
        "stderr: {stderr}"
    );
}

#[test]
fn nitpicky_resolves_python_refs_and_counts_cross_domain_ones() {
    let src = temp_source(
        "nitpicky-py-domain",
        &[(
            "index.rst",
            "Title\n=====\n\n.. py:function:: real.fn()\n\nCall :py:func:`real.fn` and :py:func:`missing.fn` and :func:`also.missing` and :c:func:`cfn`.\nSee `docs <https://example.com>`_ and :doc:`https://example.com/page`.\n",
        )],
    );
    let out = out_dir("nitpicky-py-domain");
    // `-v` for the cross-domain notice, which is this crate's progress log,
    // not a record.
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-n", "-v"]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let stderr = stderr_of(&result);
    // (a) A defined py ref RESOLVES: under -n an unresolved one would have
    // to warn, so its absence from the warning stream is the proof.
    assert!(
        !stderr.contains("real.fn"),
        "the defined py ref must resolve silently, stderr: {stderr}"
    );
    // (b) A missing py ref warns in sphinx's exact non-std shape — through
    // the domain-prefixed `:py:func:` role and the bare `:func:` role alike
    // (primary_domain defaults to `py`).
    assert!(
        stderr.contains(
            "index.rst:6: WARNING: py:func reference target not found: missing.fn [ref.func]"
        ),
        "stderr: {stderr}"
    );
    assert!(
        stderr.contains(
            "index.rst:6: WARNING: py:func reference target not found: also.missing [ref.func]"
        ),
        "stderr: {stderr}"
    );
    // (c) A `:c:func:` ref trips the cross-domain counter exactly once, and
    // the URL-shaped `:doc:` names no document, which Sphinx 9.1.0 says
    // as it says for any missing document (decision 17 ended the M1
    // carve-out that kept it silent; probed, the same line).
    assert!(
        stderr.contains(
            "index.rst:6: WARNING: unknown document: 'https://example.com/page' [ref.doc]"
        ),
        "stderr: {stderr}"
    );
    assert_eq!(
        stderr
            .matches("1 cross-domain reference(s) not validated (domain not implemented until M5)")
            .count(),
        1,
        "the cross-domain notice appears exactly once, stderr: {stderr}"
    );
}

/// A project one level down in the test's own directory, for the tests that
/// give the binary an output directory at or above the sources: a build that
/// fails to refuse one deletes nothing outside the first path returned.
struct Enclosed {
    root: PathBuf,
    /// `root/project`, the output directory above the sources.
    project: PathBuf,
    /// `root/project/docs`, the source directory.
    docs: PathBuf,
    files: Vec<(PathBuf, &'static str)>,
}

impl Enclosed {
    fn new(test: &str) -> Self {
        let root = out_dir(test);
        let project = root.join("project");
        let docs = project.join("docs");
        let files = vec![
            (project.join("README.txt"), "beside the sources\n"),
            (docs.join("conf.py"), "project = 'Temp'\n"),
            (
                docs.join("index.rst"),
                "Title\n=====\n\n.. toctree::\n\n   guide/a\n",
            ),
            (docs.join("guide").join("a.rst"), "A\n=\n"),
        ];
        for (path, text) in &files {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Self {
            root,
            project,
            docs,
            files,
        }
    }

    /// Every file is there with its bytes, and the build added nothing.
    fn assert_untouched(&self, case: &str) {
        for (path, text) in &self.files {
            assert_eq!(
                std::fs::read_to_string(path).ok().as_deref(),
                Some(*text),
                "{case}: {}",
                path.display()
            );
        }
        let count = |dir: &Path| std::fs::read_dir(dir).unwrap().count();
        assert_eq!(
            (count(&self.project), count(&self.docs)),
            (2, 3),
            "{case}: something was written"
        );
    }
}

/// `sphinx-ultra build --output DIR` with DIR the source directory: refused
/// before anything is removed or written, with `--clean` and without.
#[test]
fn native_build_refuses_the_source_directory_as_output() {
    let project = Enclosed::new("native-overlap-same");
    for extra in [&["--clean"][..], &[]] {
        let result = build(&project.docs, &project.docs, extra);
        project.assert_untouched(&format!("{extra:?}"));
        assert_eq!(result.status.code(), Some(2), "{}", stderr_of(&result));
        assert!(
            stderr_of(&result).contains("is same as source directory!"),
            "{}",
            stderr_of(&result)
        );
    }
}

/// The same directory in another spelling: through a part that does not
/// exist yet, which the build would create.
#[test]
fn native_build_refuses_other_spellings_of_the_source_directory() {
    let project = Enclosed::new("native-overlap-spelled");
    let spelled = project.docs.join("new").join("..");
    let result = build(&project.docs, &spelled, &["--clean"]);
    project.assert_untouched("docs/new/..");
    assert_eq!(result.status.code(), Some(2), "{}", stderr_of(&result));
}

/// An output directory above the sources, `--source` naming an existing
/// directory or not.
#[test]
fn native_build_refuses_an_output_directory_above_the_sources() {
    let project = Enclosed::new("native-overlap-above");
    let missing = project.project.join("no-such-docs");
    for source in [&project.docs, &missing] {
        for extra in [&["--clean"][..], &[]] {
            let case = format!("{} {extra:?}", source.display());
            let result = build(source, &project.project, extra);
            project.assert_untouched(&case);
            assert_eq!(
                result.status.code(),
                Some(1),
                "{case}: {}",
                stderr_of(&result)
            );
            assert!(
                stderr_of(&result).contains("directory contains source directory!"),
                "{case}: {}",
                stderr_of(&result)
            );
        }
    }
}

/// The usual layout, an output directory inside the source directory, is
/// built and cleaned; the sources stay.
#[test]
fn native_build_cleans_an_output_directory_inside_the_sources() {
    let project = Enclosed::new("native-overlap-inside");
    let out = project.docs.join("_build");
    let first = build(&project.docs, &out, &[]);
    assert_eq!(first.status.code(), Some(0), "{}", stderr_of(&first));
    std::fs::write(out.join("stale.html"), "old").unwrap();
    let result = build(&project.docs, &out, &["--clean"]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert!(out.join("index.html").is_file());
    assert!(!out.join("stale.html").exists());
    std::fs::remove_dir_all(&out).unwrap();
    project.assert_untouched("docs/_build");
}

/// The comparison is of resolved paths, whichever side is a link.
/// Symbolic links need a privilege on Windows.
#[cfg(unix)]
#[test]
fn native_build_refuses_a_link_to_the_source_directory() {
    let project = Enclosed::new("native-overlap-link");
    let link = project.root.join("link");
    std::os::unix::fs::symlink(&project.docs, &link).unwrap();
    for (source, output, status) in [
        (&project.docs, &link, 2),
        (&link, &project.docs, 2),
        (&link, &project.project, 1),
    ] {
        let case = format!("{} to {}", source.display(), output.display());
        let result = build(source, output, &["--clean"]);
        project.assert_untouched(&case);
        assert!(link.symlink_metadata().is_ok(), "{case}");
        assert_eq!(
            result.status.code(),
            Some(status),
            "{case}: {}",
            stderr_of(&result)
        );
    }
}

/// The second guard: a directory that holds a `conf.py` is never removed,
/// though it is no overlap with this build's own sources.
#[test]
fn clean_refuses_a_directory_that_holds_a_conf_py() {
    let project = Enclosed::new("clean-conf-py");
    let other = project.root.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("index.rst"), "Other\n=====\n").unwrap();
    let built = build(&other, &project.docs, &["--clean"]);
    let cleaned = bin()
        .arg("clean")
        .arg("--output")
        .arg(&project.docs)
        .output()
        .expect("binary should run");
    for (case, result) in [("build --clean", built), ("clean", cleaned)] {
        for (path, text) in &project.files {
            assert_eq!(
                std::fs::read_to_string(path).ok().as_deref(),
                Some(*text),
                "{case}: {}",
                path.display()
            );
        }
        assert_eq!(
            result.status.code(),
            Some(1),
            "{case}: {}",
            stderr_of(&result)
        );
        let expected = format!(
            "sphinx-ultra does not remove '{}': the directory holds a conf.py",
            project.docs.display()
        );
        assert!(
            stderr_of(&result).contains(&expected),
            "{case}: {}",
            stderr_of(&result)
        );
    }
}

/// `sphinx-ultra clean --output DIR`.
fn clean(out: &Path) -> Output {
    bin()
        .arg("clean")
        .arg("--output")
        .arg(out)
        .output()
        .expect("binary should run")
}

/// The error that ends a clean of `dir`, which no build wrote.
fn assert_no_build_output(case: &str, result: &Output, dir: &Path) {
    let stderr = stderr_of(result);
    assert_eq!(result.status.code(), Some(1), "{case}: {stderr}");
    let expected = format!(
        "sphinx-ultra does not remove '{}': it does not look like a build output",
        dir.display()
    );
    assert!(stderr.contains(&expected), "{case}: {stderr}");
    assert!(stderr.contains("Nothing was removed"), "{case}: {stderr}");
}

/// `--clean` over a directory of documents inside the source directory: no
/// build wrote it, so it stays, and the build does not run. The second run
/// is refused as the first: a refused run leaves nothing behind that reads
/// as a build's.
#[test]
fn build_clean_refuses_a_directory_of_documents_inside_the_sources() {
    let project = Enclosed::new("clean-documents");
    let guide = project.docs.join("guide");
    for run in ["first", "second"] {
        let result = build(&project.docs, &guide, &["--clean"]);
        project.assert_untouched(run);
        assert_eq!(std::fs::read_dir(&guide).unwrap().count(), 1, "{run}");
        assert_no_build_output(run, &result, &guide);
        assert!(
            stderr_of(&result).contains("The build did not run"),
            "{run}: {}",
            stderr_of(&result)
        );
    }
}

/// `clean --output` over a repository whose `conf.py` is further down.
#[test]
fn clean_refuses_a_repository() {
    let project = Enclosed::new("clean-repository");
    let result = clean(&project.project);
    project.assert_untouched("clean");
    assert_no_build_output("clean", &result, &project.project);
    assert!(!stderr_of(&result).contains("The build did not run"));
}

/// What `clean` and `--clean` remove: a directory a build wrote, whatever
/// else it holds, and an empty one.
#[test]
fn clean_removes_an_empty_directory_and_one_with_a_mark_of_a_build() {
    let project = Enclosed::new("clean-marked");
    let out = project.root.join("out");
    let files: [&[&str]; 6] = [
        &[],
        &[".buildinfo"],
        &["objects.inv"],
        &["searchindex.js"],
        &[".doctrees/environment.pickle"],
        &["_sources/index.rst.txt"],
    ];
    for marks in files {
        let fill = || {
            std::fs::create_dir_all(&out).unwrap();
            for name in marks {
                std::fs::create_dir_all(out.join(name).parent().unwrap()).unwrap();
                std::fs::write(out.join(name), "").unwrap();
                std::fs::write(out.join("stray.txt"), "").unwrap();
            }
        };
        fill();
        let result = clean(&out);
        assert_eq!(
            result.status.code(),
            Some(0),
            "{marks:?}: {}",
            stderr_of(&result)
        );
        assert!(!out.exists(), "{marks:?}");

        fill();
        let result = build(&project.docs, &out, &["--clean"]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "{marks:?}: {}",
            stderr_of(&result)
        );
        assert!(!out.join("stray.txt").exists(), "{marks:?}");
        assert!(out.join("index.html").is_file(), "{marks:?}");
        // The next round starts from what this build wrote.
        let result = clean(&out);
        assert_eq!(
            result.status.code(),
            Some(0),
            "{marks:?}: {}",
            stderr_of(&result)
        );
        assert!(!out.exists(), "{marks:?}");
    }
    project.assert_untouched("the sources");
}

/// What a failed first build leaves is a build's too: with the cache in the
/// output directory, and with `-d` elsewhere, when only pages are there
/// (`final2/fix-cli/p5/leaves.out`).
#[test]
fn clean_removes_what_a_failed_build_left() {
    let root = out_dir("clean-failed");
    let write = |name: &str, text: &str| {
        let path = root.join("docs").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("a.rst", "A\n=\n");
    write("b.rst", "B\n=\n");
    write("index.rst", "Title\n=====\n\n.. toctree::\n\n   a\n   b\n");
    let docs = root.join("docs");
    let docs = docs.to_str().unwrap();
    let out = root.join("out");
    let cache = root.join("cache");
    let elsewhere = ["-d", cache.to_str().unwrap()];
    let second_page = "html_sidebars = {'b': ['nosuch.html']}\n";
    let file_type = "source_suffix = {'.rst': 'markdown'}\n";
    for (conf, extra, left) in [
        (second_page, &[][..], Some("a.html")),
        (second_page, &elsewhere, Some("a.html")),
        (file_type, &[], Some(".sphinx-ultra-cache")),
        (file_type, &elsewhere, None),
    ] {
        let case = format!("{conf:?} {extra:?}");
        write("conf.py", conf);
        let mut args = vec![docs, out.to_str().unwrap()];
        args.extend(extra);
        let failed = sphinx_build(&args);
        assert_eq!(failed.status.code(), Some(2), "{case}");
        if let Some(left) = left {
            assert!(out.join(left).exists(), "{case}");
        }
        let result = clean(&out);
        assert_eq!(
            result.status.code(),
            Some(0),
            "{case}: {}",
            stderr_of(&result)
        );
        assert!(!out.exists(), "{case}");
    }
}

/// sphinx-build mode. Statuses and the report of the build into the source
/// directory probed on Sphinx 9.1.0 (`final2/fix-cli/p1/probe_x7.out`); it
/// prints the make-mode errors to stdout, this crate to stderr, and builds
/// where the output directory contains the source, which this crate refuses.
#[test]
fn sphinx_build_refuses_output_overlapping_source() {
    let project = Enclosed::new("sb-overlap");
    let docs = project.docs.to_str().unwrap();
    let above = project.project.to_str().unwrap();
    for (args, status, text) in [
        (
            &["-M", "clean", docs, docs][..],
            1,
            "is same as source directory!",
        ),
        (
            &["-M", "html", docs, docs],
            1,
            "is same as source directory!",
        ),
        (
            &["-M", "clean", docs, above],
            1,
            "directory contains source directory!",
        ),
        (&[docs, above], 1, "directory contains source directory!"),
    ] {
        let result = sphinx_build(args);
        project.assert_untouched(&format!("{args:?}"));
        assert_eq!(
            result.status.code(),
            Some(status),
            "{args:?}: {}",
            stderr_of(&result)
        );
        assert!(
            stderr_of(&result).contains(text),
            "{args:?}: {}",
            stderr_of(&result)
        );
    }

    let log = project.root.join("w.log");
    let same = sphinx_build(&[docs, docs, "-w", log.to_str().unwrap()]);
    project.assert_untouched("a build into the source directory");
    let report = "\nApplication error!\n\n    sphinx.errors.ApplicationError: \
                  Source directory and destination directory cannot be identical\n";
    assert_eq!(same.status.code(), Some(2));
    assert_eq!(stderr_of(&same), report);
    assert_eq!(std::fs::read_to_string(&log).unwrap(), report);
}

#[test]
fn sphinx_build_requires_a_config() {
    let sandbox = out_dir("sb-no-conf");
    let src = sandbox.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("index.rst"), "Title\n=====\n\nBody.\n").unwrap();
    let out = sandbox.join("out");

    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap()]);
    assert_eq!(
        result.status.code(),
        Some(2),
        "sphinx-build errors when the source has no conf.py, stderr: {}",
        stderr_of(&result)
    );
    assert!(
        stderr_of(&result).contains("doesn't contain a conf.py file"),
        "stderr: {}",
        stderr_of(&result)
    );

    // The native subcommand keeps its lenient auto-detect behavior.
    let native = build(&src, &out, &[]);
    assert!(
        native.status.success(),
        "native build still auto-detects/defaults, stderr: {}",
        stderr_of(&native)
    );
}

#[test]
fn nitpicky_resolves_real_refs() {
    let src = temp_source(
        "nitpicky-good",
        &[
            (
                "index.rst",
                "Title\n=====\n\n.. toctree::\n\n   installation\n\nSee :doc:`installation` and :ref:`setup-label` and :doc:`/installation`.\n",
            ),
            (
                "installation.rst",
                "Install\n=======\n\n.. _setup-label:\n\nSetup\n-----\n\nSteps.\n",
            ),
        ],
    );
    let out = out_dir("nitpicky-good");
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-n"]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let stderr = stderr_of(&result);
    assert!(
        !stderr.contains("unknown document") && !stderr.contains("undefined label"),
        "resolvable refs must not warn under -n, stderr: {stderr}"
    );
}

// ---------------------------------------------------------------------------
// intersphinx (tests/fixtures/intersphinx): a project whose conf.py maps one
// other project to a *local* inventory file, so the whole feature is
// exercised end to end without ever touching the network. Its conf.py does
// not load `sphinx.ext.intersphinx` (the HTML oracle's `intersphinx` case
// records what Sphinx does then); `-D extensions=sphinx.ext.intersphinx`
// loads it, as it does in Sphinx (`config.py:316-321`).
// ---------------------------------------------------------------------------

/// The `-D` override that loads intersphinx into the fixture project.
const LOAD_INTERSPHINX: [&str; 2] = ["-D", "extensions=sphinx.ext.intersphinx"];

#[test]
fn intersphinx_resolves_a_cross_project_ref_and_reports_a_missing_external() {
    let out = out_dir("intersphinx");
    let src = fixture("intersphinx");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        LOAD_INTERSPHINX[0],
        LOAD_INTERSPHINX[1],
    ]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let stderr = stderr_of(&result);

    // `:ref:`example`` names a label that exists only in the other
    // project's inventory: resolving it through intersphinx is what stops
    // the dangling-reference warning.
    assert!(
        !stderr.contains("undefined label"),
        "the cross-project label must resolve, stderr: {stderr}"
    );
    // `:external:std:ref:`whatever`` matches nothing anywhere, and reports
    // it in Sphinx's exact words — `type='ref', subtype=reftype` is what
    // makes the category `ref.ref`.
    assert!(
        stderr.contains(
            "index.rst:6: WARNING: external std:ref reference target not found: whatever [ref.ref]"
        ),
        "stderr: {stderr}"
    );
    // The closing summary is on the status stream, stdout.
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        stdout.contains("build succeeded, 1 warning."),
        "the external miss is the only warning, stdout: {stdout}"
    );
}

/// `IntersphinxRole` reads its inventory name as written and calls the
/// domain's role with the text unescaped (`_resolve.py:378-473`): an
/// `intersphinx_mapping` key with a capital is found under that spelling
/// only, and an escaped `\<` opens an explicit target there. Sphinx 9.1.0,
/// probed on this project: exit 0 and the lowercase spelling's warning
/// alone, the two other references linking into the inventory. The stream
/// pins both halves: a lowercased inventory name warns on lines 4 and 6
/// too, and a target read through the escape warns `external std:ref
/// reference target not found: x <example>` on line 6.
#[test]
fn an_external_role_keeps_its_inventory_case_and_unescapes_its_text() {
    let src = temp_source(
        "external-role-case",
        &[
            (
                "conf.py",
                "extensions = ['sphinx.ext.intersphinx']\n\
                 intersphinx_mapping = {'Other': ('https://example.org/', 'local.inv')}\n",
            ),
            (
                "index.rst",
                "Title\n=====\n\nUpper :external+Other:ref:`example`.\n\n\
                 Escaped :external+Other:ref:`x \\<example>` here.\n\n\
                 Lower :external+other:ref:`example`.\n",
            ),
        ],
    );
    std::fs::copy(
        fixture("intersphinx").join("local.inv"),
        src.join("local.inv"),
    )
    .unwrap();
    let out = out_dir("external-role-case");
    let (result, written) = warning_stream(&src, &out, &[]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(
        written,
        "<SRCDIR>/index.rst:8: WARNING: inventory for external cross-reference not found: \
         'other' [intersphinx.external]\n"
    );
}

#[test]
fn disabling_the_labels_objtype_takes_the_cross_project_ref_away_again() {
    // The control for the test above: with `std:label` disabled, the very
    // same bare `:ref:` stops resolving and the dangling warning comes back
    // — which is what proves intersphinx (and not something else) resolved
    // it.
    let out = out_dir("intersphinx-disabled");
    let src = fixture("intersphinx");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        LOAD_INTERSPHINX[0],
        LOAD_INTERSPHINX[1],
        "-D",
        "intersphinx_disabled_reftypes=std:label",
    ]);

    let stderr = stderr_of(&result);
    assert!(
        stderr.contains("index.rst:4: WARNING: undefined label: 'example' [ref.ref]"),
        "stderr: {stderr}"
    );
}

/// Without `sphinx.ext.intersphinx` in `extensions`, Sphinx loads no
/// inventory and has no `:external:` role: the fixture's
/// `:external:std:ref:` is an unknown domain role, logged with no
/// location, then docutils' `[docutils]` ERROR for the role, and the label
/// only the inventory holds stays undefined (the HTML oracle's
/// `html_projects/intersphinx`, [TW F12]).
#[test]
fn without_the_extension_intersphinx_is_inert() {
    let out = out_dir("intersphinx-not-loaded");
    let src = fixture("intersphinx");
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap()]);

    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let stderr = stderr_of(&result);
    assert!(
        stderr.contains(&format!(
            "WARNING: unknown role name: external:std:ref\n{}:6: ERROR: Unknown interpreted \
             text role \"external:std:ref\". [docutils]\n",
            sphinx_ultra::utils::canonicalize_simplified(&src)
                .unwrap()
                .join("index.rst")
                .display()
        )),
        "stderr: {stderr}"
    );
    assert!(
        stderr.contains("index.rst:4: WARNING: undefined label: 'example' [ref.ref]"),
        "stderr: {stderr}"
    );
    assert!(
        !stderr.contains("reference target not found"),
        "stderr: {stderr}"
    );
}

#[test]
fn an_invalid_intersphinx_mapping_exits_two_with_sphinxs_config_error() {
    // Sphinx raises ConfigError from `validate_intersphinx_mapping`, which
    // aborts the build; sphinx-build reports an exception with exit code 2.
    let src = temp_source(
        "intersphinx-bad-mapping",
        &[
            ("index.rst", "Title\n=====\n\nText.\n"),
            (
                "conf.py",
                "project = 'Bad'\nextensions = ['sphinx.ext.intersphinx']\n\
                 intersphinx_mapping = {'p': 'https://x/'}\n",
            ),
        ],
    );
    let out = out_dir("intersphinx-bad-mapping");
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap()]);

    assert_eq!(
        result.status.code(),
        Some(2),
        "stderr: {}",
        stderr_of(&result)
    );
    let stderr = stderr_of(&result);
    assert!(
        stderr.contains("Invalid `intersphinx_mapping` configuration (1 error)."),
        "stderr: {stderr}"
    );
    assert!(
        stderr.contains(
            "Invalid value `'https://x/'` in intersphinx_mapping['p']. \
             Expected a two-element tuple or list."
        ),
        "the per-entry error is logged before the abort, stderr: {stderr}"
    );
}

#[test]
fn an_empty_inventory_location_tuple_exits_two_with_sphinxs_invariant_error() {
    // `('https://x/', ())` passes `intersphinx_mapping` validation and then
    // fails `_IntersphinxProject`'s invariants when the inventories load,
    // which is a ConfigError in Sphinx — the same abort, one phase later.
    let src = temp_source(
        "intersphinx-empty-locations",
        &[
            ("index.rst", "Title\n=====\n\nText.\n"),
            (
                "conf.py",
                "project = 'Empty'\nextensions = ['sphinx.ext.intersphinx']\n\
                 intersphinx_mapping = {'p': ('https://x/', ())}\n",
            ),
        ],
    );
    let out = out_dir("intersphinx-empty-locations");
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap()]);

    assert_eq!(
        result.status.code(),
        Some(2),
        "stderr: {}",
        stderr_of(&result)
    );
    let stderr = stderr_of(&result);
    assert!(
        stderr.contains("An invalid intersphinx_mapping entry was added after normalisation."),
        "stderr: {stderr}"
    );
}

/// `intersphinx_mapping` is validated, and its inventories loaded, only
/// with `sphinx.ext.intersphinx` loaded: without it the key is an ordinary
/// `conf.py` variable, so neither a malformed entry nor one that would
/// break an inventory invariant stops the build (Sphinx 9.1.0, probed:
/// exit 0, an empty `-w` file).
#[test]
fn without_the_extension_intersphinx_mapping_is_not_validated() {
    for (name, mapping) in [
        ("intersphinx-bad-no-extension", "{'p': 'https://x/'}"),
        (
            "intersphinx-empty-no-extension",
            "{'p': ('https://x/', ())}",
        ),
    ] {
        let conf = format!("project = 'P'\nintersphinx_mapping = {mapping}\n");
        let src = temp_source(
            name,
            &[
                ("index.rst", "Title\n=====\n\nText.\n"),
                ("conf.py", conf.as_str()),
            ],
        );
        let out = out_dir(name);
        let warnings = out_dir(&format!("{name}-log")).join("warnings.txt");
        let result = sphinx_build(&[
            src.to_str().unwrap(),
            out.to_str().unwrap(),
            "-q",
            "-w",
            warnings.to_str().unwrap(),
        ]);
        assert!(result.status.success(), "{name}: {}", stderr_of(&result));
        assert_eq!(std::fs::read_to_string(&warnings).unwrap(), "", "{name}");
    }
}

/// `validate_intersphinx_mapping` logs one bare `ERROR` record per rejected
/// entry before it raises (`SP/sphinx/ext/intersphinx/_load.py:64-125`):
/// the records reach the warning stream, stderr and the `-w` file alike,
/// ahead of the `Configuration error!` report (Sphinx 9.1.0, probed; the
/// report as the HTML oracle reduces it).
#[test]
fn intersphinx_mapping_errors_reach_both_halves_before_the_report() {
    let src = temp_source(
        "intersphinx-mapping-errors",
        &[
            ("index.rst", "Title\n=====\n\nText.\n"),
            (
                "conf.py",
                "project = 'Bad'\nextensions = ['sphinx.ext.intersphinx']\n\
                 intersphinx_mapping = {'p': 'https://x/'}\n",
            ),
        ],
    );
    let out = out_dir("intersphinx-mapping-errors");
    let warnings = out_dir("intersphinx-mapping-errors-log").join("warnings.txt");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-q",
        "-w",
        warnings.to_str().unwrap(),
    ]);

    assert_eq!(
        result.status.code(),
        Some(2),
        "stderr: {}",
        stderr_of(&result)
    );
    let written = String::from_utf8(std::fs::read(&warnings).unwrap()).unwrap();
    assert_eq!(
        written,
        "ERROR: Invalid value `'https://x/'` in intersphinx_mapping['p']. \
         Expected a two-element tuple or list.\n\
         \nConfiguration error!\n\n    sphinx.errors.ConfigError: Invalid \
         `intersphinx_mapping` configuration (1 error).\n"
    );
    assert_eq!(String::from_utf8(result.stderr).unwrap(), written);
}

/// The `ConfigError` raised while the inventories load gets the report a
/// configuration that fails to load gets: Sphinx's `handle_exception` writes
/// it to `args.error`, the tee of stderr and the `-w` file
/// (`sphinx/cmd/build.py:333-361`, `:395-452`), so both halves carry the
/// same bytes. Sphinx 9.1.0, probed with this project, exits 2 and writes
/// the identical report to both; the expected bytes are that report as the
/// HTML oracle's `reduce_sphinx_error_report` reduces it.
#[test]
fn a_load_time_config_error_writes_sphinxs_report_to_both_halves() {
    let src = temp_source(
        "intersphinx-load-config-error",
        &[
            ("index.rst", "Title\n=====\n\nText.\n"),
            (
                "conf.py",
                "extensions = ['sphinx.ext.intersphinx']\n\
                 intersphinx_mapping = {'x': ('https://x.invalid/', ())}\n",
            ),
        ],
    );
    let out = out_dir("intersphinx-load-config-error");
    let warnings = out_dir("intersphinx-load-config-error-log").join("warnings.txt");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-q",
        "-w",
        warnings.to_str().unwrap(),
    ]);

    assert_eq!(
        result.status.code(),
        Some(2),
        "stderr: {}",
        stderr_of(&result)
    );
    // Strict UTF-8 on both sides, so the string comparison is byte-exact.
    let written = String::from_utf8(std::fs::read(&warnings).unwrap()).unwrap();
    assert_eq!(
        written,
        "\nConfiguration error!\n\n    sphinx.errors.ConfigError: An invalid \
         intersphinx_mapping entry was added after normalisation.\n"
    );
    assert_eq!(String::from_utf8(result.stderr).unwrap(), written);
}

/// A build educates quotes, dashes and apostrophes, as Sphinx's default
/// `smartquotes = True` (`config.py:289`) has it, so a title reaches the
/// search index curled; `-D smartquotes=0` turns that off; and any other
/// spelling, `False` included, is the `ConfigError` Sphinx raises for a
/// bool option (`convert_overrides`, `config.py:366-374`): exit 2 and
/// Sphinx's report.
//
// oracle (Sphinx 9.1.0, smart-quotes report S2 `probe_conftypes.out`):
//   `-D smartquotes=0` leaves `"Hi" -- it's`; `-D smartquotes=False`
//   raises `ConfigError: 'smartquotes' must be '0' or '1', got 'False'`.
#[test]
fn smartquotes_follow_the_default_and_the_d_override() {
    let src = temp_source(
        "smartquotes",
        &[("index.rst", "\"Hi\" -- it's\n============\n\nText.\n")],
    );
    let titles = |name: &str, overrides: &[&str]| {
        let out = out_dir(name);
        let mut args = vec![src.to_str().unwrap(), out.to_str().unwrap(), "-q"];
        args.extend_from_slice(overrides);
        let result = sphinx_build(&args);
        assert!(result.status.success(), "{name}: {}", stderr_of(&result));
        search_value(&out)["titles"].clone()
    };
    assert_eq!(
        titles("smartquotes-default", &[]),
        serde_json::json!(["\u{201c}Hi\u{201d} \u{2013} it\u{2019}s"])
    );
    assert_eq!(
        titles("smartquotes-off", &["-D", "smartquotes=0"]),
        serde_json::json!(["\"Hi\" -- it's"])
    );

    let out = out_dir("smartquotes-false");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-q",
        "-D",
        "smartquotes=False",
    ]);
    assert_eq!(
        result.status.code(),
        Some(2),
        "stderr: {}",
        stderr_of(&result)
    );
    assert_eq!(
        stderr_of(&result),
        "\nConfiguration error!\n\n    sphinx.errors.ConfigError: 'smartquotes' must be \
         '0' or '1', got 'False'\n"
    );
}

/// A `-D smartquotes_excludes.<key>` override is the string as given,
/// which Sphinx's `in` searches: `dirhtml` excludes the `html` builder,
/// `en_GB` the `en` language, and `man,text` is no list and excludes no
/// `html`. With no `conf.py` dict the override starts an empty one, so a
/// `ja` build, which the default dict excludes, educates with `ja`'s
/// quotes.
//
// oracle (Sphinx 9.1.0 `-b html` builds, wave 5a T16b fix round 1,
//   scratch `t16bf/probe_excludes.out`): the doctree's text, `"Hi" --
//   it's` or educated as asserted.
#[test]
fn smartquotes_excludes_overrides_are_searched_strings() {
    let titles = |name: &str, conf: &str, overrides: &[&str], notice: &str| {
        let src = temp_source(
            name,
            &[
                ("conf.py", conf),
                ("index.rst", "\"Hi\" -- it's\n============\n\nText.\n"),
            ],
        );
        let out = out_dir(name);
        let mut args = vec![src.to_str().unwrap(), out.to_str().unwrap(), "-q"];
        args.extend_from_slice(overrides);
        let result = sphinx_build(&args);
        assert!(result.status.success(), "{name}: {}", stderr_of(&result));
        assert_eq!(stderr_of(&result), notice, "{name}");
        search_value(&out)["titles"].clone()
    };
    let straight = serde_json::json!(["\"Hi\" -- it's"]);
    let curled = serde_json::json!(["\u{201c}Hi\u{201d} \u{2013} it\u{2019}s"]);
    let project = "project = 'Temp'\n";
    for (name, value, expected) in [
        (
            "sq-excl-dirhtml",
            "smartquotes_excludes.builders=dirhtml",
            &straight,
        ),
        (
            "sq-excl-man-text",
            "smartquotes_excludes.builders=man,text",
            &curled,
        ),
        (
            "sq-excl-en-gb",
            "smartquotes_excludes.languages=en_GB",
            &straight,
        ),
    ] {
        assert_eq!(
            &titles(name, project, &["-D", value], ""),
            expected,
            "{value}"
        );
    }
    let japanese = "project = 'Temp'\nlanguage = 'ja'\n";
    // Sphinx-ultra's own word on the language, outside the stream.
    let notice = "NOTICE: language 'ja' is not translated by sphinx-ultra: interface strings, \
                  the search language and dates stay English\n";
    assert_eq!(titles("sq-excl-ja", japanese, &[], notice), straight);
    assert_eq!(
        titles(
            "sq-excl-ja-man",
            japanese,
            &["-D", "smartquotes_excludes.builders=man"],
            notice
        ),
        serde_json::json!(["\u{300c}Hi\u{300d} \u{2013} it\u{2019}s"])
    );
}

/// A `smartquotes` in `conf.py` that is no bool keeps smart quotes on, as
/// Sphinx tests it with `is False`, and earns `check_confval_types`'
/// warning, with no location and no type, which `-W` counts; an `int`,
/// `bool`'s base, earns none.
//
// oracle (Sphinx 9.1.0 `-b html` builds, wave 5a T16b fix round 1,
//   scratch `t16bf/probe_conftypes.out`): stderr and the `-w` file hold
//   the one line asserted; `-W` exits 1.
#[test]
fn a_mistyped_smartquotes_warns_and_keeps_smart_quotes_on() {
    let src = temp_source(
        "smartquotes-none",
        &[
            ("conf.py", "project = 'Temp'\nsmartquotes = None\n"),
            ("index.rst", "\"Hi\" -- it's\n============\n\nText.\n"),
        ],
    );
    let out = out_dir("smartquotes-none");
    let warnings = out_dir("smartquotes-none-w").join("warnings.txt");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-q",
        "-w",
        warnings.to_str().unwrap(),
    ]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    let line = "WARNING: The config value `smartquotes' has type `NoneType'; expected `bool'.\n";
    assert_eq!(stderr_of(&result), line);
    assert_eq!(std::fs::read_to_string(&warnings).unwrap(), line);
    assert_eq!(
        search_value(&out)["titles"],
        serde_json::json!(["\u{201c}Hi\u{201d} \u{2013} it\u{2019}s"])
    );

    let out = out_dir("smartquotes-none-W");
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-q", "-W"]);
    assert_eq!(
        result.status.code(),
        Some(1),
        "stderr: {}",
        stderr_of(&result)
    );

    let src = temp_source(
        "smartquotes-zero",
        &[
            ("conf.py", "project = 'Temp'\nsmartquotes = 0\n"),
            ("index.rst", "\"Hi\" -- it's\n============\n\nText.\n"),
        ],
    );
    let out = out_dir("smartquotes-zero");
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-q"]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(stderr_of(&result), "");
}

/// `source_encoding` is a real key (panel fix round B, [19]): `-D` reaches
/// it, a non-UTF-8 value prints sphinx's deprecation warning byte-exactly
/// (probed), and the warning counts toward `-W`.
#[test]
fn sphinx_build_d_source_encoding_warns_about_deprecation_like_sphinx() {
    let src = fixture("basic");
    let out = out_dir("sb-D-source-encoding");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-D",
        "source_encoding=latin-1",
    ]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert!(
        stderr_of(&result).contains(
            "Support for source encodings other than UTF-8 is deprecated and will be removed \
             in Sphinx 10. Please comment at https://github.com/sphinx-doc/sphinx/issues/13665 \
             if this causes a problem."
        ),
        "stderr: {}",
        stderr_of(&result)
    );
    assert!(
        !stderr_of(&result).contains("unknown config value"),
        "stderr: {}",
        stderr_of(&result)
    );

    let out_w = out_dir("sb-D-source-encoding-W");
    let result_w = sphinx_build(&[
        src.to_str().unwrap(),
        out_w.to_str().unwrap(),
        "-D",
        "source_encoding=latin-1",
        "-W",
    ]);
    assert_eq!(result_w.status.code(), Some(1));

    let quiet = out_dir("sb-D-source-encoding-utf8");
    let result = sphinx_build(&[
        src.to_str().unwrap(),
        quiet.to_str().unwrap(),
        "-D",
        "source_encoding=utf-8",
    ]);
    assert!(result.status.success());
    assert!(!stderr_of(&result).contains("deprecated"));
}

/// F8b: every logger warning located at a node (`location=node`) prints
/// the node's source made absolute (`get_node_location`'s `abspath`), so a
/// node from an included file prints `<SRCDIR>/part.inc:N`, while the
/// reporter's records keep the include's relative spelling. Probed on
/// Sphinx 9.1.0 for each phase that warns about a node: the parse-time
/// duplicates (std and py), the index and std domains in stage M, the
/// numbering (`location=toctreenode`), and the resolve pass's
/// `ReferencesResolver` and `OnlyNodeTransform`; the math and citation
/// domains already located theirs so. `abspath` does not depend on the
/// cwd: the bytes are the same from the source directory and from its
/// parent.
#[test]
fn included_file_node_locations_are_absolute() {
    let src = temp_source(
        "t14-node-locations",
        &[
            (
                "index.rst",
                "Index\n=====\n\n.. toctree::\n   :numbered:\n\n   a\n\n.. include:: num.inc\n\n\
                 .. toctree::\n\n   other\n   zdoc\n",
            ),
            ("a.rst", "A\n=\n\nSec\n---\n"),
            ("b.rst", "B\n=\n\nBsec\n----\n"),
            (
                "num.inc",
                "Part\n\n.. toctree::\n   :numbered:\n\n   a\n   b\n",
            ),
            (
                "other.rst",
                "Other\n=====\n\n.. _lbl:\n\nSec\n---\n\n.. envvar:: XVAR\n\n\
                 .. py:function:: f()\n\n.. [cit] other citation\n\n.. math::\n   :label: eq1\n\n   \
                 x\n\nSee [cit]_ and :eq:`eq1`.\n",
            ),
            ("zdoc.rst", "Zdoc\n====\n\n.. include:: part.inc\n"),
            (
                "part.inc",
                "Part para.\n\n.. _lbl:\n\nPsec\n----\n\n.. envvar:: XVAR\n\n\
                 .. py:function:: f()\n\n.. index:: pair: lonely\n\n.. [cit] part citation\n\n\
                 .. math::\n   :label: eq1\n\n   y\n\nSee :ref:`missing-target` and [cit]_ and \
                 :eq:`nosuch` and [nocit]_.\n\n.. only:: html and\n\n   Kept.\n",
            ),
        ],
    );
    let expected = "\
<SRCDIR>/part.inc:8: WARNING: duplicate envvar description of XVAR, other instance in other
<SRCDIR>/part.inc:10: WARNING: duplicate object description of f, other instance in other, use :no-index: for one of them
<SRCDIR>/part.inc:16: WARNING: duplicate label of equation eq1, other instance in other [ref.equation]
<SRCDIR>/part.inc:14: WARNING: duplicate citation cit, other instance in <SRCDIR>/other.rst [ref.citation]
<SRCDIR>/part.inc:12: WARNING: invalid pair index entry 'lonely' [index]
<SRCDIR>/part.inc:6: WARNING: duplicate label lbl, other instance in <SRCDIR>/other.rst
<SRCDIR>/num.inc:3: WARNING: a is already assigned section numbers (nested numbered toctree?) [toc.secnum]
<SRCDIR>/part.inc:21: WARNING: undefined label: 'missing-target' [ref.ref]
<SRCDIR>/part.inc:21: WARNING: equation not found: nosuch [ref.eq]
<SRCDIR>/part.inc:21: WARNING: citation not found: nocit [ref.ref]
<SRCDIR>/part.inc:23: WARNING: exception while evaluating only directive expression: unexpected token 'end of template'
  line 1
";
    let parent = src.parent().expect("the source directory has a parent");
    for (name, cwd, source) in [("srcdir", src.as_path(), "."), ("parent", parent, "")] {
        let out = out_dir(&format!("t14-node-locations-{name}"));
        let log = out.with_extension("w");
        let source = if source.is_empty() {
            src.to_str().unwrap()
        } else {
            source
        };
        let result = bin()
            .current_dir(cwd)
            .args([
                source,
                out.to_str().unwrap(),
                "-q",
                "-w",
                log.to_str().unwrap(),
            ])
            .output()
            .expect("binary should run");
        assert!(result.status.success(), "{name}: {}", stderr_of(&result));
        assert_eq!(
            srcdir_spelled(&std::fs::read(&log).unwrap(), &src),
            expected,
            "{name}"
        );
    }
}

/// `-t` adds a tag to the build's, which `.. only::` reads in the resolve
/// pass (`OnlyNodeTransform`): with `-t mytag` the content of `.. only::
/// mytag` stays and that of `.. only:: not mytag` goes, and without it the
/// other way round. Seen in what the search index holds, which Sphinx
/// feeds from the resolved doctree; probed on Sphinx 9.1.0 (`-b html`):
/// `keptalpha` and `word` with the tag, `droppedbeta` and `word` without.
#[test]
fn only_directive_follows_cli_tags() {
    let src = temp_source(
        "t14-only-tags",
        &[(
            "index.rst",
            "Tags\n====\n\n.. only:: mytag\n\n   Keptalpha words.\n\n.. only:: not mytag\n\n   \
             Droppedbeta words.\n",
        )],
    );
    for (name, extra, terms) in [
        ("tagged", &["-t", "mytag"][..], ["keptalpha", "word"]),
        ("untagged", &[][..], ["droppedbeta", "word"]),
    ] {
        let out = out_dir(&format!("t14-only-tags-{name}"));
        let mut args = vec![src.to_str().unwrap(), out.to_str().unwrap(), "-q"];
        args.extend_from_slice(extra);
        let result = sphinx_build(&args);
        assert!(result.status.success(), "{name}: {}", stderr_of(&result));
        let indexed: Vec<String> = search_value(&out)["terms"]
            .as_object()
            .expect("terms is an object")
            .keys()
            .cloned()
            .collect();
        assert_eq!(indexed, terms, "{name}");
    }
}

/// `trim_doctest_flags` reaches the resolve pass: the search index, which
/// Sphinx feeds from the resolved doctree, holds no `# doctest:` comment of
/// a doctest block by default and holds it under `-D
/// trim_doctest_flags=0`. Probed on Sphinx 9.1.0 (`-b html`): `comput` and
/// `result`, then `comput`, `doctest`, `result` and `skip`.
#[test]
fn trim_doctest_flags_reaches_the_search_index() {
    let src = temp_source(
        "t14-trim-flags",
        &[(
            "index.rst",
            "Trim\n====\n\n>>> compute()  # doctest: +SKIP\nresult\n",
        )],
    );
    for (name, extra, terms) in [
        ("default", &[][..], &["comput", "result"][..]),
        (
            "off",
            &["-D", "trim_doctest_flags=0"][..],
            &["comput", "doctest", "result", "skip"][..],
        ),
    ] {
        let out = out_dir(&format!("t14-trim-flags-{name}"));
        let mut args = vec![src.to_str().unwrap(), out.to_str().unwrap(), "-q"];
        args.extend_from_slice(extra);
        let result = sphinx_build(&args);
        assert!(result.status.success(), "{name}: {}", stderr_of(&result));
        let indexed: Vec<String> = search_value(&out)["terms"]
            .as_object()
            .expect("terms is an object")
            .keys()
            .cloned()
            .collect();
        assert_eq!(indexed, terms, "{name}");
    }
}

/// Decision 14: custom roles and the default role follow Sphinx's
/// build-scoped registry, documents read in sorted docname order, under
/// `-j 4` as under `-j 1`. `d01` uses `:red:` before `d02` defines it;
/// `d03` defines `blue` over `red`, so its parse needs `d02`'s registry;
/// `d04` uses both; `d05`'s `.. default-role::` (no `default_role` set)
/// leaks into `d06` and `d07`, which `d07` then resets for `d08`. Each
/// document's parse in parallel starts from the baseline registry, and
/// every one after `d02`, the first to leave another, is read again in
/// order. The pinned streams are Sphinx 9.1.0's `-j 1` ones (its own `-j 4`
/// reads chunks in separate processes, where the registry does not
/// carry). A warm build in which `d04` alone is outdated reads it from
/// the baseline registry: the cached `d02` and `d03` contribute nothing,
/// as in Sphinx's incremental build.
#[test]
fn custom_roles_under_parallel_reads() {
    let index = format!(
        "Index\n=====\n\n.. toctree::\n\n{}",
        (1..=8).map(|n| format!("   d0{n}\n")).collect::<String>()
    );
    let files = [
        ("index.rst", index.as_str()),
        ("d01.rst", "D01\n===\n\n:red:`a` comes before its role.\n"),
        ("d02.rst", "D02\n===\n\n.. role:: red\n\n:red:`b` is red.\n"),
        (
            "d03.rst",
            "D03\n===\n\n.. role:: blue(red)\n\n:blue:`c` is blue.\n",
        ),
        ("d04.rst", "D04\n===\n\n:red:`d` and :blue:`e`.\n"),
        ("d05.rst", "D05\n===\n\n.. default-role:: pep-reference\n"),
        ("d06.rst", "D06\n===\n\n`abc` is no PEP.\n"),
        ("d07.rst", "D07\n===\n\n`8` is one.\n\n.. default-role::\n"),
        ("d08.rst", "D08\n===\n\n`abc` is a title.\n"),
    ];
    let src = temp_source("t17a-parallel-roles", &files);
    let cold = "\
<SRCDIR>/d01.rst:4: ERROR: Unknown interpreted text role \"red\". [docutils]
<SRCDIR>/d06.rst:4: ERROR: PEP number must be a number from 0 to 9999; \"abc\" is invalid. [docutils]
";
    for jobs in ["4", "1"] {
        let (result, written) = warning_stream(
            &src,
            &out_dir(&format!("t17a-parallel-roles-j{jobs}")),
            &["-j", jobs],
        );
        assert!(result.status.success(), "stderr: {}", stderr_of(&result));
        assert_eq!(written, cold, "-j {jobs}");
    }

    let out = out_dir("t17a-parallel-roles-warm");
    let (result, written) = warning_stream(&src, &out, &["-j", "4"]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, cold);
    touch(&src.join("d04.rst"));
    let (result, written) = warning_stream(&src, &out, &["-j", "4"]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(
        written,
        "\
<SRCDIR>/d04.rst:4: ERROR: Unknown interpreted text role \"red\". [docutils]
<SRCDIR>/d04.rst:4: ERROR: Unknown interpreted text role \"blue\". [docutils]
"
    );
}

/// A build of `files` that Sphinx 9.1.0 crashes on (decision 13), with no
/// record before the crash: exit status 2, and a stream — on stderr and in
/// the `-w` file ([`crash_stream`]) — that is the report alone
/// ([`crash_report`]), under `category`'s heading when Sphinx raises one of
/// its own errors, naming the exception Sphinx raises and where the input
/// is.
fn assert_crash_exits_two(
    test: &str,
    files: &[(&str, &str)],
    category: Option<&str>,
    exception: &str,
    location: &str,
) {
    assert_eq!(
        crash_stream(test, files, &[], &[]),
        crash_report(category, exception, Some(location)),
        "{test}"
    );
}

/// Decision 13: a trailing `&` leaves `GUILabel` an empty span, whose first
/// character Sphinx 9.1.0 takes: `IndexError`.
#[test]
fn guilabel_trailing_ampersand_exits_two() {
    assert_crash_exits_two(
        "t17a-crash-guilabel",
        &[("index.rst", "Title\n=====\n\nPress :guilabel:`a&`.\n")],
        None,
        "IndexError: string index out of range",
        "<SRCDIR>/index.rst:4",
    );
}

/// Decision 13: the token role's `process_link` crashes Sphinx 9.1.0 on
/// an implicit `~` title with two colons (`ValueError`) and on an empty
/// implicit title (`IndexError`), after the parse's records before it, in
/// both CLI modes.
//
// oracle: Sphinx 9.1.0, `sphinx-build -b html` over each index.rst: exit
//   2, the emphasis warning, then the exception
//   (S/t19b5a/spec_e2e_token_*.json, p_before_e2e_token_*.out).
#[test]
fn token_role_crashes_exit_two() {
    let warning =
        "<SRCDIR>/index.rst:4: WARNING: Inline emphasis start-string without end-string. \
         [docutils]\n";
    for (test, token, exception) in [
        (
            "t19b5a-crash-token-colons",
            ":token:`~a:b:c`",
            "ValueError: too many values to unpack (expected 2)",
        ),
        (
            "t19b5a-crash-token-empty",
            ":token:`\\ `",
            "IndexError: string index out of range",
        ),
    ] {
        let index = format!("Title\n=====\n\n*oops\n\nPress {token}.\n");
        let files = [("index.rst", index.as_str())];
        let expected = format!(
            "{warning}{}",
            crash_report(None, exception, Some("<SRCDIR>/index.rst:6"))
        );
        assert_eq!(crash_stream(test, &files, &[], &[]), expected, "{test}");
        assert_eq!(
            native_crash_stream(&format!("{test}-native"), &files, &[]),
            expected,
            "{test}-native"
        );
    }
}

/// Decision 13: a `meta` field whose name is Python whitespace alone
/// leaves `MetaBody.parsemeta` no token, and `tokens[0]` raises
/// `IndexError` out of the directive
/// (`SP/docutils/parsers/rst/directives/misc.py:595`).
//
// oracle: Sphinx 9.1.0, `sphinx-build -b html` over this index.rst: exit 2,
//   `IndexError: list index out of range` (scratchpad/t18a/probes/crash).
#[test]
fn meta_field_named_by_whitespace_exits_two() {
    assert_crash_exits_two(
        "t18a-crash-meta",
        &[("index.rst", "Title\n=====\n\n.. meta::\n   :\u{1f}: x\n")],
        None,
        "IndexError: list index out of range",
        "<SRCDIR>/index.rst:5",
    );
}

/// Decision 13: a `:local:` contents directive in content the parse
/// discards (a `replace` directive's, which may hold a single paragraph
/// only) still leaves its pending node to Contents (720), whose walk up
/// from the topic to a section or the document runs out of parents:
/// `AttributeError` at `docutils/transforms/parts.py:100`, after the two
/// records the parse logged. The report locates it at the directive.
//
// oracle: Sphinx 9.1.0, `sphinx-build -b html -q -w` over this index.rst:
//   exit 2, the two records, then the exception
//   (scratchpad/rereview-t18a-r3/e2e/projC).
#[test]
fn contents_local_in_replace_content_exits_two() {
    assert_eq!(
        crash_stream(
            "t18b-crash-contents",
            &[(
                "index.rst",
                "Title\n=====\n\n.. |x| replace::\n\n   .. contents::\n      :local:\n\nSec\n---\n\n\
                 Body.\n",
            )],
            &[],
            &[],
        ),
        format!(
            "\
<SRCDIR>/index.rst:4: ERROR: Error in \"replace\" directive: may contain a single paragraph only. \
             [docutils]
<SRCDIR>/index.rst:4: WARNING: Substitution definition \"x\" empty or invalid.

.. |x| replace::

   .. contents::
      :local: [docutils]
{}",
            crash_report(
                None,
                "AttributeError: 'NoneType' object has no attribute 'parent'",
                Some("<SRCDIR>/index.rst:6")
            )
        )
    );
}

/// Decision 13: a `productionlist` whose argument holds no production — a
/// group name alone, or a group name and then a line without a colon —
/// leaves `max()` an empty sequence: `ValueError` out of the directive
/// (`SP/sphinx/domains/std/__init__.py:615`), after the record the parse
/// logged before it and before the ones after it.
//
// oracle: Sphinx 9.1.0, `sphinx-build -b html -q -w` over these index.rst
//   files: exit 2, the line-4 record, then the exception
//   (scratchpad/t18c/probes/cli.py over crash2.json).
#[test]
fn productionlist_without_productions_exits_two() {
    for (test, directive) in [
        (
            "t18c-crash-productionlist-group",
            ".. productionlist:: grp\n",
        ),
        (
            "t18c-crash-productionlist-no-colon",
            ".. productionlist:: grp\n   nocolon\n",
        ),
    ] {
        let index = format!("Title\n=====\n\nBefore *x.\n\n{directive}\nAfter *y.\n");
        assert_eq!(
            crash_stream(test, &[("index.rst", index.as_str())], &[], &[]),
            format!(
                "<SRCDIR>/index.rst:4: WARNING: Inline emphasis start-string without end-string. \
                 [docutils]\n{}",
                crash_report(
                    None,
                    "ValueError: max() iterable argument is empty",
                    Some("<SRCDIR>/index.rst:6")
                )
            ),
            "{test}"
        );
    }
}

/// Decision 13: Sphinx's `make_id` formats an id with Python's `%`,
/// `(prefix + '-%s') % term` (`SP/sphinx/util/nodes.py:619`, `:625`), and
/// the std domain puts a production group and a program name into the
/// prefix (`SP/sphinx/domains/std/__init__.py:686-687`, `:296-303`). A `%`
/// that is not doubled raises at the list's first named production, or at
/// an option of the program, with what Python raises, after the records
/// logged before it (a malformed spelling the option's signature held
/// first) and before the option's content and the rest of the document.
//
// oracle: Sphinx 9.1.0, `sphinx-build -b html -q -w` over these index.rst
//   files: exit 2, the records, then the exception
//   (scratchpad/t18c/fix1/cli.py over pct_cli.json).
#[test]
fn a_percent_in_an_id_prefix_exits_two() {
    let malformed = "<SRCDIR>/index.rst:8: WARNING: Malformed option description '', should look \
                     like \"opt\", \"-opt args\", \"--opt args\", \"/opt args\" or \"+opt args\"\n";
    for (test, directive, before, line, exception) in [
        (
            "t18c-crash-percent-group",
            ".. productionlist:: 100%\n   a: b\n",
            "",
            6,
            "ValueError: unsupported format character '%' (0x25) at index 19",
        ),
        (
            "t18c-crash-percent-after-unnamed",
            ".. productionlist:: 100%\n   : x\n   a: b\n",
            "",
            6,
            "ValueError: unsupported format character '%' (0x25) at index 19",
        ),
        (
            "t18c-crash-percent-conversion",
            ".. productionlist:: a%b\n   a: b\n",
            "",
            6,
            "ValueError: unsupported format character 'b' (0x62) at index 16",
        ),
        (
            "t18c-crash-percent-arguments",
            ".. productionlist:: x%sy\n   a: b\n",
            "",
            6,
            "TypeError: not enough arguments for format string",
        ),
        (
            "t18c-crash-percent-program",
            ".. program:: 50%\n\n.. option:: -a\n\n   Content *z.\n",
            "",
            8,
            "ValueError: unsupported format character '%' (0x25) at index 14",
        ),
        (
            "t18c-crash-percent-program-malformed",
            ".. program:: 50%\n\n.. option:: , -a\n",
            malformed,
            8,
            "ValueError: unsupported format character '%' (0x25) at index 14",
        ),
    ] {
        let index = format!("Title\n=====\n\nBefore *x.\n\n{directive}\nAfter *y.\n");
        let location = format!("<SRCDIR>/index.rst:{line}");
        assert_eq!(
            crash_stream(test, &[("index.rst", index.as_str())], &[], &[]),
            format!(
                "<SRCDIR>/index.rst:4: WARNING: Inline emphasis start-string without end-string. \
                 [docutils]\n{before}{}",
                crash_report(None, exception, Some(&location))
            ),
            "{test}"
        );
    }
}

/// An option whose first spelling is empty fails its signature
/// (`if not firstname: raise ValueError`,
/// `SP/sphinx/domains/std/__init__.py:288-289`) before
/// `add_target_and_index` makes an id, so a program name with an
/// undoubled `%` formats nothing and raises nothing: Sphinx 9.1.0 exits 0
/// with no record, in sphinx-build mode and in the native subcommand.
//
// oracle: Sphinx 9.1.0, `sphinx-build -q -w` over these index.rst files
//   (scratch/t19b4a/spec_opt_empty_first_pct.json, _pct_d.json and
//   opt_empty_first.json through S/tools/p.sh: p_before.out).
#[test]
fn an_option_with_an_empty_first_spelling_exits_zero() {
    for (test, program) in [
        ("t19b4a-option-empty-first", ""),
        ("t19b4a-option-empty-first-percent", ".. program:: 50%\n\n"),
        (
            "t19b4a-option-empty-first-conversion",
            ".. program:: %d\n\n",
        ),
    ] {
        let index = format!("T\n=\n\n{program}.. option:: [=x]\n\n   Body.\n");
        let src = temp_source(test, &[("index.rst", index.as_str())]);
        let (result, written) = warning_stream(&src, &out_dir(test), &[]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(written, "", "{test}");
        let native = format!("{test}-native");
        let (result, written) = native_warning_stream(&src, &out_dir(&native));
        assert!(result.status.success(), "{native}: {}", stderr_of(&result));
        assert_eq!(written, "", "{native}");
    }
}

/// The std domain's `ProductionList` notes each token with
/// `location=self.get_location()` (`SP/sphinx/domains/std/__init__.py:616`,
/// `:692`), a `source:line` string Sphinx prints as it is, where a node
/// location would be made absolute: the source of the directive's input
/// line, which for an included file is the include's own spelling, the
/// one the reporter's records print, for the prologue `<rst_prologue>`,
/// and for the document its path. Every document read after the first
/// holds `rst_prolog`'s `productionlist` again, so the second one warns.
//
// oracle: Sphinx 9.1.0, `sphinx-build -b html -q -w` from the source
//   directory over these files (scratchpad/t18c/probes/cli.py over
//   inc1.json and prolog1.json).
#[test]
fn a_duplicate_token_is_located_as_its_source_spells_it() {
    let include = [
        (
            "index.rst",
            "Title\n=====\n\n.. productionlist::\n   tok: a\n\n.. include:: part.inc\n\nBad *x.\n",
        ),
        (
            "part.inc",
            "Part.\n\n.. productionlist::\n   tok: b\n\nBad *y.\n",
        ),
    ];
    let prolog = [
        (
            "conf.py",
            "project = 'Temp'\nrst_prolog = '''\n.. productionlist::\n   tok: p\n'''\n",
        ),
        ("index.rst", "Title\n=====\n\n.. toctree::\n\n   a\n"),
        ("a.rst", "A\n=\n\nText.\n"),
    ];
    for (test, files, expected) in [
        (
            "t18c-token-include",
            &include[..],
            "\
part.inc:3: WARNING: duplicate token description of tok, other instance in index
part.inc:6: WARNING: Inline emphasis start-string without end-string. [docutils]
<SRCDIR>/index.rst:9: WARNING: Inline emphasis start-string without end-string. [docutils]
",
        ),
        (
            "t18c-token-prolog",
            &prolog[..],
            "<rst_prologue>:2: WARNING: duplicate token description of tok, other instance in a\n",
        ),
    ] {
        let src = temp_source(test, files);
        let out = out_dir(test);
        let (result, written) = warning_stream(&src, &out, &[]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(written, expected, "{test}");
    }
}

/// Decision 13: `VersionChange` takes its type from the directive's name
/// as written, through `name_aliases` (`version-added` is `versionadded`),
/// and a name in another case has no label: `KeyError` out of the
/// directive (`SP/sphinx/domains/changeset.py:65-71`), before its content
/// is parsed, for the hyphenated spellings and the plain ones alike.
//
// oracle: Sphinx 9.1.0, `sphinx-build -b html -q -w` over these index.rst
//   files: exit 2, the line-4 record, then the exception
//   (scratchpad/t18c/probes/cli.py over crash2.json).
#[test]
fn version_change_in_another_case_exits_two() {
    for (test, name) in [
        ("t18c-crash-version-added", "Version-Added"),
        ("t18c-crash-version-removed", "version-Removed"),
        ("t18c-crash-versionadded", "VersionAdded"),
        ("t18c-crash-deprecated", "DEPRECATED"),
    ] {
        let index =
            format!("Title\n=====\n\nBefore *x.\n\n.. {name}:: 1.0\n\n   Body *z.\n\nAfter *y.\n");
        assert_eq!(
            crash_stream(test, &[("index.rst", index.as_str())], &[], &[]),
            format!(
                "<SRCDIR>/index.rst:4: WARNING: Inline emphasis start-string without end-string. \
                 [docutils]\n{}",
                crash_report(
                    None,
                    &format!("KeyError: '{name}'"),
                    Some("<SRCDIR>/index.rst:6")
                )
            ),
            "{test}"
        );
    }
}

/// Decision 13: `MenuSelection` is `GUILabel` after its `-->`s: the same
/// `IndexError`.
#[test]
fn menuselection_trailing_ampersand_exits_two() {
    assert_crash_exits_two(
        "t17a-crash-menuselection",
        &[(
            "index.rst",
            "Title\n=====\n\nOpen :menuselection:`File --> Save &`.\n",
        )],
        None,
        "IndexError: string index out of range",
        "<SRCDIR>/index.rst:4",
    );
}

/// Decision 13: an entry type `process_index_entry` no longer supports, in
/// an `:index:` role's explicit target, raises `ValueError` out of the
/// role.
#[test]
fn index_role_removed_entry_type_exits_two() {
    assert_crash_exits_two(
        "t17a-crash-index",
        &[(
            "index.rst",
            "Title\n=====\n\nSee :index:`os <module: os>`.\n",
        )],
        None,
        "ValueError: 'module' is no longer supported for index entries (from entry 'module: \
         os'). Use 'pair: module; os' instead.",
        "<SRCDIR>/index.rst:4",
    );
}

/// Decision 13: `Manpage` builds its link with
/// `manpages_url.format_map(info)` over the page's `path`, `page` and
/// `section`, so a field naming none of them raises `KeyError` out of the
/// role, and a positional field `ValueError` (Sphinx 9.1.0, probed: exit 2
/// with each).
#[test]
fn manpages_url_unknown_field_exits_two() {
    for (test, url, exception) in [
        (
            "t17a-crash-manpages-url-key",
            "https://man.example/{foo}",
            "KeyError: 'foo'",
        ),
        (
            "t17a-crash-manpages-url-positional",
            "https://man.example/{}",
            "ValueError: Format string contains positional fields",
        ),
    ] {
        let conf = format!("manpages_url = '{url}'\n");
        assert_crash_exits_two(
            test,
            &[
                ("conf.py", conf.as_str()),
                ("index.rst", "Title\n=====\n\nSee :manpage:`ls(1)`.\n"),
            ],
            None,
            exception,
            "<SRCDIR>/index.rst:4",
        );
    }
}

/// Decision 13: with no `default_role`, a `.. default-role::` of a Sphinx
/// role leaks into the documents read after its own, and the first of
/// them that uses bare interpreted text calls that role with no default
/// role to name it: `SphinxError('cannot determine default role!')`,
/// reported under Sphinx's `Sphinx error!` heading. Under `-j 4` too: the
/// leak reaches `b` through the sorted re-read.
#[test]
fn leaked_sphinx_default_role_exits_two() {
    let files = [
        ("index.rst", "Index\n=====\n\n.. toctree::\n\n   a\n   b\n"),
        (
            "a.rst",
            "A\n=\n\n.. default-role:: kbd\n\nPress `Ctrl+C`.\n",
        ),
        ("b.rst", "B\n=\n\nThen `y` here.\n"),
    ];
    assert_crash_exits_two(
        "t17a-crash-default-role",
        &files,
        Some("Sphinx error"),
        "sphinx.errors.SphinxError: cannot determine default role!",
        "<SRCDIR>/b.rst:4",
    );
    // The whole crash stream, on stderr and in the `-w` file, no page.
    assert_eq!(
        crash_stream("t17a-crash-default-role-j4", &files, &[], &["-j", "4"]),
        crash_report(
            Some("Sphinx error"),
            "sphinx.errors.SphinxError: cannot determine default role!",
            Some("<SRCDIR>/b.rst:4"),
        )
    );
}

/// Decision 13: `IntersphinxRole.run` opens with `assert self.name ==
/// self.orig_name.lower()` (`_resolve.py:379`), so Sphinx 9.1.0 crashes
/// with a message-less `AssertionError` when an `:external:` role is called
/// by another name: through a custom role over it, or as a default role
/// whose name has a capital (`SphinxRole.__call__` lowercases only a
/// written name). Probed on both projects: exit 2, the traceback ending in
/// the bare `AssertionError`.
#[test]
fn external_role_called_by_another_name_exits_two() {
    for (test, index) in [
        (
            "t17a-crash-external-custom-role",
            "Title\n=====\n\n.. role:: ext(external+myinv:py:class)\n\nCustom :ext:`int`.\n",
        ),
        (
            "t17a-crash-external-default-role",
            "Title\n=====\n\n.. default-role:: external+MyInv:py:class\n\nDefault `int`.\n",
        ),
    ] {
        assert_crash_exits_two(
            test,
            &[
                ("conf.py", "extensions = ['sphinx.ext.intersphinx']\n"),
                ("index.rst", index),
            ],
            None,
            "AssertionError",
            "<SRCDIR>/index.rst:6",
        );
    }
}

/// Sphinx looks `default_role` up for each document inside
/// `sphinx_domains` but before `source-read`, where intersphinx installs
/// the dispatcher that claims the `external:` names
/// (`SP/sphinx/util/docutils.py:886-898`,
/// `SP/sphinx/ext/intersphinx/__init__.py:81`). A configured `:external:`
/// default role is therefore an unknown domain's role, not found, in every
/// document, and bare interpreted text stays a `title_reference`. Sphinx
/// 9.1.0's stream for this project, probed: both warnings once per
/// document, in read order, the first with no location and the second at
/// the document.
#[test]
fn a_configured_external_default_role_is_not_found() {
    let src = temp_source(
        "t17a-external-default-role-conf",
        &[
            (
                "conf.py",
                "extensions = ['sphinx.ext.intersphinx']\n\
                 intersphinx_mapping = {'myinv': ('https://other.example/', 'local.inv')}\n\
                 default_role = 'external+myinv:py:class'\n",
            ),
            (
                "index.rst",
                "Title\n=====\n\n.. toctree::\n\n   other\n\nDefault `int`.\n",
            ),
            ("other.rst", "Other\n=====\n\nAlso `str`.\n"),
        ],
    );
    std::fs::copy(
        fixture("intersphinx").join("local.inv"),
        src.join("local.inv"),
    )
    .unwrap();
    let out = out_dir("t17a-external-default-role-conf");
    let (result, written) = warning_stream(&src, &out, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(
        written,
        "\
WARNING: unknown role name: external+myinv:py:class
<SRCDIR>/index.rst: WARNING: default role external+myinv:py:class not found
WARNING: unknown role name: external+myinv:py:class
<SRCDIR>/other.rst: WARNING: default role external+myinv:py:class not found
"
    );
}

/// An `:external:` role that names no domain searches the document's
/// default domain, then std: `primary_domain` until `.. default-domain::`
/// changes it, std alone when there is none or it is std
/// (`SP/sphinx/ext/intersphinx/_resolve.py:426-435`). Each project writes
/// one reference against the fixture inventory, so its one record has no
/// order to disagree on (Ultra reports a role-name failure at resolve time,
/// decision 17). Sphinx 9.1.0's streams, probed
/// (`S/t19b5b/specs/<name>.json`, `S/t19b5b/base/<name>.out`; the probes
/// name the inventory's base `https://docs.example.invalid/`).
#[test]
fn an_external_role_without_a_domain_searches_the_documents_default_domain() {
    let not_in_std = |line: u32| {
        format!(
            "<SRCDIR>/index.rst:{line}: WARNING: role for external cross-reference not found \
             in domains 'std': 'func' [intersphinx.external]\n"
        )
    };
    let title = "Title\n=====\n\n";
    let no_primary = "primary_domain = None\n";
    for (test, conf, body, expected) in [
        // pd_none
        (
            "t19b5b-pd-none",
            no_primary,
            ":external+inv:func:`f`\n",
            not_in_std(4),
        ),
        // pd_none_hint
        (
            "t19b5b-pd-none-hint",
            no_primary,
            ":external+inv:cmdoption:`f`\n",
            "<SRCDIR>/index.rst:4: WARNING: role for external cross-reference not found in \
             domains 'std': 'cmdoption' (perhaps you meant one of: 'std:option') \
             [intersphinx.external]\n"
                .to_string(),
        ),
        // pd_none_ref: std answers `ref`, and `example` is in the inventory.
        (
            "t19b5b-pd-none-ref",
            no_primary,
            ":external+inv:ref:`example` and :external+inv:ref:`nolabel`\n",
            "<SRCDIR>/index.rst:4: WARNING: external std:ref reference target not found: \
             nolabel [ref.ref]\n"
                .to_string(),
        ),
        // pd_none_dd_py: `.. default-domain::` gives the document one.
        (
            "t19b5b-pd-none-dd-py",
            no_primary,
            ".. default-domain:: py\n\n:external+inv:func:`g`\n",
            "<SRCDIR>/index.rst:6: WARNING: external py:func reference target not found: g \
             [ref.func]\n"
                .to_string(),
        ),
        // dd_std
        (
            "t19b5b-dd-std",
            "",
            ".. default-domain:: std\n\n:external+inv:func:`f`\n",
            not_in_std(6),
        ),
        // dd_std_then_py: the directive changes the domain for the text
        // after it; `mymod.greet` is in the inventory.
        (
            "t19b5b-dd-std-then-py",
            "",
            ".. default-domain:: std\n\n:external+inv:func:`f`\n\n\
             .. default-domain:: py\n\n:external+inv:func:`mymod.greet`\n",
            not_in_std(6),
        ),
        // dd_unknown: a name no domain is registered under leaves none.
        (
            "t19b5b-dd-unknown",
            "",
            ".. default-domain:: nosuch\n\n:external+inv:func:`f`\n",
            not_in_std(6),
        ),
    ] {
        let conf = format!(
            "extensions = ['sphinx.ext.intersphinx']\n\
             intersphinx_mapping = {{'inv': ('https://docs.example.invalid/', 'local.inv')}}\n\
             {conf}"
        );
        let index = format!("{title}{body}");
        let src = temp_source(test, &[("conf.py", conf.as_str()), ("index.rst", &index)]);
        std::fs::copy(
            fixture("intersphinx").join("local.inv"),
            src.join("local.inv"),
        )
        .unwrap();
        let (result, written) = warning_stream(&src, &out_dir(test), &[]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(written, expected, "{test}");
    }
}

/// A resolver that logs a warning and still resolves the reference
/// resolves it on every path that calls it. `MathDomain.resolve_any_xref`
/// is the domain's `resolve_xref` (`SP/sphinx/domains/math.py:136-150`).
/// The self-referential retry of `intersphinx_resolve_self`
/// (`SP/sphinx/transforms/post_transforms/__init__.py:140-155`) runs the
/// domain again and keeps what it returns, which for `:numref:` can be the
/// content node. So a `math_eqref_format` the number cannot fill warns
/// `Invalid math_eqref_format` and the reference still links, under
/// `:any:` and after the retry as under `:eq:`. A `:numref:` that numfig
/// leaves alone warns `numfig is disabled` after the retry, with no
/// dangling warning. Sphinx 9.1.0's streams, probed on each project (the
/// two retry projects load the fixture inventory, which holds neither
/// target).
///
/// Sphinx runs the retry, and the `:external+self:` short-circuit, whenever
/// the extension is loaded, with or without an `intersphinx_mapping`: the
/// `nomap` rows set `intersphinx_resolve_self` and no mapping
/// (`S/t19b5b/base/p1_self.out`, `p1_numref.out`, `nomap.out`). In `nomap`,
/// `:external+self:ref:` builds a plain `:ref:`, and the retried
/// `:ref:`self:missing`` names the stripped target in its warning, as the
/// std domain's `warn-missing-reference` handler reads the rewritten
/// `reftarget` (`SP/sphinx/domains/std/__init__.py:1444-1461`).
#[test]
fn a_reference_resolved_with_a_warning_resolves_on_every_path() {
    let equation = "Title\n=====\n\n.. math:: x^2\n   :label: why\n\n";
    let any = format!("{equation}See :eq:`why` and :any:`why`.\n");
    let retried = format!("{equation}Self :eq:`self:why` and :any:`self:why`.\n");
    let invalid = "<SRCDIR>/index.rst:7: WARNING: Invalid math_eqref_format: KeyError('foo')\n";
    let resolve_self = "extensions = ['sphinx.ext.intersphinx']\n\
                        intersphinx_mapping = {'other': ('https://other.example/', 'local.inv')}\n\
                        intersphinx_resolve_self = 'self'\n";
    let eqref_format = "math_eqref_format = '{foo} {number}'\n";
    let resolve_self_nomap = "extensions = ['sphinx.ext.intersphinx']\n\
                              intersphinx_resolve_self = 'self'\n";
    let numref =
        "Title\n=====\n\n.. table:: The caption.\n   :name: tbl\n\n   =  =\n   a  b\n   =  =\n\n\
                  See :numref:`self:tbl`.\n";
    let numfig_disabled =
        "<SRCDIR>/index.rst:11: WARNING: numfig is disabled. :numref: is ignored.\n";
    for (test, conf, index, expected) in [
        (
            "t17a-any-eqref-format",
            eqref_format.to_string(),
            any.as_str(),
            invalid.repeat(2),
        ),
        (
            "t17a-retry-eqref-format",
            format!("{resolve_self}{eqref_format}"),
            retried.as_str(),
            invalid.repeat(2),
        ),
        (
            "t17a-retry-numref-kept",
            resolve_self.to_string(),
            numref,
            numfig_disabled.to_string(),
        ),
        (
            "t19b5b-nomap-retry-eqref-format",
            format!("{resolve_self_nomap}{eqref_format}"),
            retried.as_str(),
            invalid.repeat(2),
        ),
        (
            "t19b5b-nomap-retry-numref-kept",
            resolve_self_nomap.to_string(),
            numref,
            numfig_disabled.to_string(),
        ),
        (
            "t19b5b-nomap-self-ref",
            resolve_self_nomap.to_string(),
            "Title\n=====\n\n.. _lbl:\n\nSection\n-------\n\n\
             :external+self:ref:`lbl` and :ref:`self:lbl`.\n\n\
             :external+self:ref:`missing` and :ref:`self:missing`.\n",
            "<SRCDIR>/index.rst:11: WARNING: undefined label: 'missing' [ref.ref]\n".repeat(2),
        ),
    ] {
        let src = temp_source(test, &[("conf.py", conf.as_str()), ("index.rst", index)]);
        if conf.contains("local.inv") {
            std::fs::copy(
                fixture("intersphinx").join("local.inv"),
                src.join("local.inv"),
            )
            .unwrap();
        }
        let (result, written) = warning_stream(&src, &out_dir(test), &[]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(written, expected, "{test}");
    }
}

/// The body of [`a_retried_ref_miss_names_the_stripped_target`]'s `:doc:`
/// rows: misses of `:doc:` and of the other roles after a
/// self-referential retry.
const SELF_RETRY_ROLES: &str = ":doc:`self:missing-doc` and :doc:`self:index` and \
                                :doc:`t <self:nope>`.\n\n:ref:`self:missing`\n\n\
                                :term:`self:noterm` and :option:`self:--nope` and \
                                :envvar:`self:PATH` and :py:func:`self:f` and \
                                :numref:`self:fig`\n";

/// After a self-referential retry, a `:ref:` miss names the stripped
/// target: intersphinx rewrites `node['reftarget']` and never restores it
/// (`SP/sphinx/ext/intersphinx/_resolve.py:326-333`), and the std domain's
/// `warn-missing-reference` handler reads it
/// (`SP/sphinx/domains/std/__init__.py:1444-1461`), for `undefined label`
/// and for the label with no title alike. Nitpick matching reads the
/// target as written (`SP/sphinx/transforms/post_transforms/__init__.py:
/// 255-279`), so `nitpick_ignore` names `self:missing`. Sphinx 9.1.0's
/// streams, probed (`S/t19b5b/base/withmap_ref.out`, `nomap_split.out`,
/// `nomap_nitpick.out`).
#[test]
fn a_retried_ref_miss_names_the_stripped_target() {
    let resolve_self = "extensions = ['sphinx.ext.intersphinx']\n\
                        intersphinx_resolve_self = 'self'\n";
    for (test, conf, body, expected) in [
        // withmap_ref: the retry with a mapping loaded.
        (
            "t19b5b-withmap-ref",
            format!(
                "{resolve_self}intersphinx_mapping = \
                 {{'inv': ('https://docs.example.invalid/', 'local.inv')}}\n"
            ),
            ":ref:`self:missing`\n",
            "<SRCDIR>/index.rst:4: WARNING: undefined label: 'missing' [ref.ref]\n",
        ),
        // nomap_split
        (
            "t19b5b-nomap-split",
            resolve_self.to_string(),
            ".. _lbl:\n\nSection\n-------\n\n\
             :external+self:ref:`lbl` and :ref:`self:lbl`.\n\n\
             :ref:`self:missing`\n\n:ref:`self:notitle`\n\n.. _notitle:\n\nPara.\n",
            "<SRCDIR>/index.rst:11: WARNING: undefined label: 'missing' [ref.ref]\n\
             <SRCDIR>/index.rst:13: WARNING: Failed to create a cross reference. A title or \
             caption not found: 'notitle' [ref.ref]\n",
        ),
        // nomap_nitpick
        (
            "t19b5b-nomap-nitpick",
            format!(
                "{resolve_self}nitpicky = True\n\
                 nitpick_ignore = [('std:ref', 'self:missing')]\n"
            ),
            ":ref:`self:missing` and :ref:`self:other`\n",
            "<SRCDIR>/index.rst:4: WARNING: undefined label: 'other' [ref.ref]\n",
        ),
        // The `:doc:` half and the other roles keep the target as written
        // (scratch tfinal/fix1/item18/fw_doc_self_retry.out).
        (
            "tfinal-doc-self-retry",
            resolve_self.to_string(),
            SELF_RETRY_ROLES,
            "<SRCDIR>/index.rst:4: WARNING: unknown document: 'self:missing-doc' [ref.doc]\n\
             <SRCDIR>/index.rst:4: WARNING: unknown document: 'self:nope' [ref.doc]\n\
             <SRCDIR>/index.rst:6: WARNING: undefined label: 'missing' [ref.ref]\n\
             <SRCDIR>/index.rst:8: WARNING: term not in glossary: 'self:noterm' [ref.term]\n\
             <SRCDIR>/index.rst:8: WARNING: unknown option: 'self:--nope' [ref.option]\n\
             <SRCDIR>/index.rst:8: WARNING: undefined label: 'self:fig' [ref.numref]\n",
        ),
        // The same, nitpicky (fw_doc_self_retry_nitpicky.out).
        (
            "tfinal-doc-self-retry-nitpicky",
            format!("{resolve_self}nitpicky = True\n"),
            SELF_RETRY_ROLES,
            "<SRCDIR>/index.rst:4: WARNING: unknown document: 'self:missing-doc' [ref.doc]\n\
             <SRCDIR>/index.rst:4: WARNING: unknown document: 'self:nope' [ref.doc]\n\
             <SRCDIR>/index.rst:6: WARNING: undefined label: 'missing' [ref.ref]\n\
             <SRCDIR>/index.rst:8: WARNING: term not in glossary: 'self:noterm' [ref.term]\n\
             <SRCDIR>/index.rst:8: WARNING: unknown option: 'self:--nope' [ref.option]\n\
             <SRCDIR>/index.rst:8: WARNING: 'envvar' reference target not found: self:PATH \
             [ref.envvar]\n\
             <SRCDIR>/index.rst:8: WARNING: py:func reference target not found: self:f \
             [ref.func]\n\
             <SRCDIR>/index.rst:8: WARNING: undefined label: 'self:fig' [ref.numref]\n",
        ),
    ] {
        let index = format!("Title\n=====\n\n{body}");
        let src = temp_source(test, &[("conf.py", conf.as_str()), ("index.rst", &index)]);
        if conf.contains("local.inv") {
            std::fs::copy(
                fixture("intersphinx").join("local.inv"),
                src.join("local.inv"),
            )
            .unwrap();
        }
        let (result, written) = warning_stream(&src, &out_dir(test), &[]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(written, expected, "{test}");
    }
}

/// A local inventory that is missing, with no other location to fall back
/// on: one location-less WARNING whose last line is Python's `str(err)` of
/// the failed `open(srcdir / 'python.inv')`, with the path's repr. Sphinx
/// 9.1.0's stream, probed (`S/t19b5b/specs/missing_only.json`,
/// `S/t19b5b/base/missing_only.out`). The stream is read through
/// [`srcdir_spelled`], which spells the source directory inside the repr
/// `<SRCDIR>/` too, its backslashes doubled on Windows.
#[test]
fn a_missing_local_inventory_warns_with_pythons_file_not_found_text() {
    let test = "t19b5b-missing-local-inventory";
    let src = temp_source(
        test,
        &[
            (
                "conf.py",
                "extensions = ['sphinx.ext.intersphinx']\n\
                 intersphinx_mapping = \
                 {'python': ('https://docs.example.invalid/', ('python.inv',))}\n",
            ),
            ("index.rst", "Title\n=====\n\nText.\n"),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(
        written,
        "WARNING: failed to reach any of the inventories with the following issues:\n\
         intersphinx inventory 'python.inv' not readable due to FileNotFoundError: \
         [Errno 2] No such file or directory: '<SRCDIR>/python.inv'\n"
    );
}

/// The report a build that Sphinx 9.1.0 crashes on ends its warning stream
/// with (decision 13, `SphinxCrash::report`): the category line of one of
/// Sphinx's own errors, the exception, and where the input is, when the
/// crash has a place in a document.
fn crash_report(category: Option<&str>, exception: &str, location: Option<&str>) -> String {
    let category = category
        .map(|category| format!("{category}!\n"))
        .unwrap_or_default();
    let location = location
        .map(|location| format!("{location}: "))
        .unwrap_or_default();
    format!(
        "\n{category}\n    {exception}\n\n{location}Sphinx 9.1.0 crashes on this input; \
         sphinx-ultra stops the build as it does.\n"
    )
}

/// The report of the `SphinxError` Sphinx 9.1.0 raises on purpose when its
/// read did not find the root document, `Sphinx is unable to load the
/// master document <message>`: the category line and the exception, the
/// form of the `Configuration error!` report and all of Sphinx's report the
/// HTML oracle keeps (`reduce_sphinx_error_report`). It does not say
/// Sphinx crashes, as [`crash_report`] does: Sphinx does not.
fn root_document_error(message: &str) -> String {
    format!(
        "\nSphinx error!\n\n    sphinx.errors.SphinxError: Sphinx is unable to load the master \
         document {message}\n"
    )
}

/// The warning stream of a sphinx-build of `files` that Sphinx 9.1.0
/// crashes on (decision 13), or stops on purpose ([`root_document_error`]),
/// run with `env` set and `extra` arguments: the build exits 2, and stderr
/// holds what the `-w` file does, which is returned with the source
/// directory spelled `<SRCDIR>/`.
///
/// No page is written: Sphinx crashes, or stops, before it writes one,
/// except at resolve time ([`resolve_crash_stream`]); probed on a parse
/// crash and a configuration crash (`S/t19b10/item8-*-crash-pages.out`).
fn crash_stream(
    test: &str,
    files: &[(&str, &str)],
    env: &[(&str, &str)],
    extra: &[&str],
) -> String {
    crash_stream_after(test, files, env, extra, false, &[])
}

/// [`crash_stream`] for a crash at resolve time. Sphinx 9.1.0 resolves
/// each document as it writes it, and so does sphinx-ultra: the pages of
/// the documents before the crashing one, `pages`, are written (`a.html`
/// for `a_crash_at_resolve_time_prints_the_read_records_first`, probed:
/// `S5b/plan5b2/probes/p04_crash_pages.out`, 1).
fn resolve_crash_stream(
    test: &str,
    files: &[(&str, &str)],
    env: &[(&str, &str)],
    extra: &[&str],
    pages: &[&str],
) -> String {
    crash_stream_after(test, files, env, extra, false, pages)
}

/// [`crash_stream`] for a project whose conf.py holds statements the
/// conf.py reader drops, each with a notice on stderr outside the warning
/// stream (a `def` among them): stderr holds those notices, then what the
/// `-w` file does.
fn conf_crash_stream(
    test: &str,
    files: &[(&str, &str)],
    env: &[(&str, &str)],
    extra: &[&str],
) -> String {
    crash_stream_after(test, files, env, extra, true, &[])
}

/// [`crash_stream`], with `notices` [`conf_crash_stream`]. The build writes
/// exactly `pages`: paths below the output directory, sorted, their
/// components separated by `/`.
fn crash_stream_after(
    test: &str,
    files: &[(&str, &str)],
    env: &[(&str, &str)],
    extra: &[&str],
    notices: bool,
    pages: &[&str],
) -> String {
    let (stderr, written) = exit_two_streams(test, files, env, extra, pages);
    if notices {
        // stderr ends with what the `-w` file holds; an empty stderr, or
        // one that does not end with the stream, fails.
        let before = stderr
            .strip_suffix(written.as_str())
            .filter(|_| !written.is_empty())
            .unwrap_or_else(|| panic!("{test}: stderr does not end with the -w stream: {stderr}"));
        assert!(
            before
                .lines()
                .all(|line| line.starts_with("NOTICE: ") && line.contains("conf.py:")),
            "{test}: only the reader's notices come before the stream: {stderr}"
        );
    } else {
        assert_eq!(
            stderr, written,
            "{test}: the -w file holds what stderr does"
        );
    }
    written
}

/// A sphinx-build of `files` that exits 2 and writes exactly `pages`, as
/// [`crash_stream_after`] takes them: its stderr and its `-w` file, the
/// source directory spelled `<SRCDIR>/`.
fn exit_two_streams(
    test: &str,
    files: &[(&str, &str)],
    env: &[(&str, &str)],
    extra: &[&str],
    pages: &[&str],
) -> (String, String) {
    let src = temp_source(test, files);
    let out = out_dir(test);
    let log = out.with_extension("w");
    let _ = std::fs::remove_file(&log);
    let mut command = bin();
    command
        .arg(&src)
        .arg(&out)
        .args(["-q", "-w"])
        .arg(&log)
        .args(extra);
    for (key, value) in env {
        command.env(key, value);
    }
    let result = command.output().expect("binary should run");
    assert_eq!(
        result.status.code(),
        Some(2),
        "{test}: {}",
        stderr_of(&result)
    );
    let written = srcdir_spelled(&std::fs::read(&log).unwrap(), &src);
    let stderr = srcdir_spelled(&result.stderr, &src);
    let expected: Vec<PathBuf> = pages.iter().map(|page| page.split('/').collect()).collect();
    let pages = html_pages(&out);
    assert_eq!(pages, expected, "{test}: it wrote {pages:?}");
    (stderr, written)
}

/// The `.html` files under `out`, at any depth, relative to it; none when
/// `out` does not exist.
fn html_pages(out: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &Path, pages: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out, pages);
            } else if path
                .extension()
                .is_some_and(|extension| extension == "html")
            {
                pages.push(path.strip_prefix(out).unwrap().to_path_buf());
            }
        }
    }
    let mut pages = Vec::new();
    walk(out, out, &mut pages);
    pages.sort();
    pages
}

/// The project of the stream-before-the-crash pins: a configuration
/// warning, one in the document read before the crashing one, and the
/// crashing document's own before and after the input Sphinx crashes on.
const STREAM_BEFORE_THE_CRASH: [(&str, &str); 5] = [
    ("conf.py", "project = 'Temp'\nhtml_logo = 'missing.png'\n"),
    (
        "index.rst",
        "Index\n=====\n\n.. toctree::\n\n   a\n   b\n   c\n",
    ),
    ("a.rst", "A\n=\n\nSee :nope:`x` here.\n"),
    (
        "b.rst",
        "B\n=\n\nFirst :nope:`y`.\n\nPress :guilabel:`a&`.\n\nLater :nope:`z` and `dangling`_.\n",
    ),
    ("c.rst", "C\n=\n\nAlso :nope:`w`.\n"),
];

/// What Sphinx 9.1.0 prints for [`STREAM_BEFORE_THE_CRASH`], probed under
/// its default `-j 1`: the configuration's record, the record of `a`, read
/// before `b`, and the one `b` raised before its role crashed.
fn stream_before_the_crash() -> String {
    format!(
        "\
WARNING: logo file 'missing.png' does not exist
<SRCDIR>/a.rst:4: ERROR: Unknown interpreted text role \"nope\". [docutils]
<SRCDIR>/b.rst:4: ERROR: Unknown interpreted text role \"nope\". [docutils]
{}",
        crash_report(
            None,
            "IndexError: string index out of range",
            Some("<SRCDIR>/b.rst:6")
        )
    )
}

/// Decision 13, the stream before the crash: Sphinx 9.1.0 reads the
/// documents one at a time in sorted docname order and holds their
/// warnings back until the read ends (`logging.pending_warnings()`), which
/// flushes them when the read raises. So a crash prints, before its
/// report, the configuration's records, every record of the documents read
/// before the crashing one, and the crashing document's records up to the
/// crash: here a role's, at parse time, so not the document's later ones.
/// The build prints the same stream whatever its `-j`.
#[test]
fn a_crash_prints_the_records_before_it() {
    for jobs in ["1", "4"] {
        assert_eq!(
            crash_stream(
                &format!("t17a2-stream-parse-j{jobs}"),
                &STREAM_BEFORE_THE_CRASH,
                &[],
                &["-j", jobs],
            ),
            stream_before_the_crash(),
            "-j {jobs}"
        );
    }
}

/// The native subcommand writes the same stream to its `-w` file when the
/// build crashes: the configuration's records, which it otherwise writes
/// once the build is done, then the records before the crash, then the
/// report; and it exits 2.
#[test]
fn a_native_crash_writes_the_configuration_records_first() {
    let src = temp_source("t17a2-stream-native", &STREAM_BEFORE_THE_CRASH);
    let src = sphinx_ultra::utils::canonicalize_simplified(&src).unwrap();
    let out = out_dir("t17a2-stream-native");
    let log = out.with_extension("w");
    let _ = std::fs::remove_file(&log);
    let result = build(&src, &out, &["-w", log.to_str().unwrap()]);
    assert_eq!(
        result.status.code(),
        Some(2),
        "stderr: {}",
        stderr_of(&result)
    );
    assert_eq!(
        srcdir_spelled(&std::fs::read(&log).unwrap(), &src),
        stream_before_the_crash()
    );
}

/// Decision 13: when several documents would crash, the first in Sphinx's
/// read order decides, whatever stage it crashes in. Sphinx reads `a`
/// whole — parse and transforms — before it parses `b`, so `a`'s crash in
/// `HandleCodeBlocks` (210) wins over `b`'s role crash at parse time, and
/// `a`'s parse records print before it. Probed on Sphinx 9.1.0 (`-j 1`);
/// the build's result does not depend on its `-j`.
#[test]
fn the_first_crash_in_read_order_decides() {
    let files = [
        ("conf.py", "project = 'Temp'\nhtml_logo = 'missing.png'\n"),
        (
            "index.rst",
            "Index\n=====\n\n.. toctree::\n\n   a\n   b\n   c\n",
        ),
        (
            "a.rst",
            "A\n=\n\nSee :nope:`x`.\n\n.. epigraph::\n\n   .. default-domain:: py\n\nAfter :nope:`z`.\n",
        ),
        ("b.rst", "B\n=\n\nPress :guilabel:`a&`.\n"),
        ("c.rst", "C\n=\n\nAlso :nope:`w`.\n"),
    ];
    let expected = format!(
        "\
WARNING: logo file 'missing.png' does not exist
<SRCDIR>/a.rst:4: ERROR: Unknown interpreted text role \"nope\". [docutils]
<SRCDIR>/a.rst:10: ERROR: Unknown interpreted text role \"nope\". [docutils]
{}",
        crash_report(
            None,
            "AssertionError: Losing \"classes\" attribute: ['epigraph']",
            Some("<SRCDIR>/a.rst:8")
        )
    );
    for jobs in ["1", "4"] {
        assert_eq!(
            crash_stream(
                &format!("t17a2-two-crashes-j{jobs}"),
                &files,
                &[],
                &["-j", jobs],
            ),
            expected,
            "-j {jobs}"
        );
    }
}

/// Decision 13, C8 row 21: under `html_compact_lists = False`, a bullet
/// list of single references whose item opens with a node that has no
/// children (here a `target`) crashes Sphinx 9.1.0 in
/// `RefOnlyBulletListTransform` (100-033): `para[0]` raises `IndexError:
/// list index out of range` (`SP/sphinx/transforms/compact_bullet_list.py:81`).
/// The report comes at row 100-033 of the document's read, after the
/// parse's records (none here) and before any later transform's, at the
/// item's line. Under the default the transform returns at once and the
/// same project builds cleanly. Probed on Sphinx 9.1.0 (exit 2, nothing
/// printed before the crash; exit 0 and an empty stream without the line):
/// `S5b/t1d/e2e_crash.out`, `S5b/t1d/e2e_default.out`.
#[test]
fn a_refonly_list_item_that_opens_with_an_empty_node_crashes_as_sphinx_does() {
    let index = (
        "index.rst",
        "Title\n=====\n\n* .. _tgt:\n\n  :ref:`genindex`\n",
    );
    assert_eq!(
        crash_stream(
            "5b-t1d-refonly-empty-first-child",
            &[
                ("conf.py", "project = 'Temp'\nhtml_compact_lists = False\n"),
                index,
            ],
            &[],
            &[],
        ),
        crash_report(
            None,
            "IndexError: list index out of range",
            Some("<SRCDIR>/index.rst:4")
        )
    );
    let test = "5b-t1d-refonly-empty-first-child-default";
    let src = temp_source(test, &[("conf.py", "project = 'Temp'\n"), index]);
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, "");
}

/// The project of [`a_crash_prints_the_parse_time_duplicates_before_it`]:
/// `a` registers `x` with `register`; `b` logs a reporter record,
/// registers `x` again (the other instance is in `a`, merged before it),
/// registers `y` twice (the other instance is earlier in `b`), crashes on
/// `crash`, then registers `z` twice.
fn duplicates_then_crash(register: fn(&str) -> String, crash: &str) -> [(&'static str, String); 4] {
    [
        ("conf.py", "project = 'Temp'\n".to_string()),
        (
            "index.rst",
            "Index\n=====\n\n.. toctree::\n\n   a\n   b\n".to_string(),
        ),
        ("a.rst", format!("A\n=\n\n{}", register("x"))),
        (
            "b.rst",
            format!(
                "B\n=\n\nFirst :nope:`q`.\n\n{}\n{}\n{}\n{crash}\n{}\n{}",
                register("x"),
                register("y"),
                register("y"),
                register("z"),
                register("z"),
            ),
        ),
    ]
}

/// Decision 13, the parse-time duplicates before a crash: Sphinx 9.1.0
/// warns about a duplicate description while the directive registers it,
/// during the parse, so a document that crashes later prints those
/// warnings before the crash report, among its parse records in the order
/// the parse made them; and the crashed document's registrations reach no
/// later document. That holds for the std domain's objects, the py
/// domain's, glossary terms and equation labels, whether the other
/// instance is in a document read before or earlier in the crashing one.
/// A crash in the parse (`:guilabel:`) cuts off the duplicates after it; a
/// crash in a read transform (the epigraph's `HandleCodeBlocks`, 210)
/// comes after the whole parse, so every duplicate prints. An equation's
/// warning precedes the `Duplicate ID` error docutils reports at the
/// same registration. The stream is the same in both CLI modes, whatever
/// the `-j`.
//
// oracle: Sphinx 9.1.0, `sphinx-build -q -w` at -j 1 over these projects
//   (.superpowers/sdd/2026-11-22-m2-wave5a-read-parity/scratch/t19b4b/
//   mkspecs.py, spec_*_j1.json, p_before.out). At -j 4 Sphinx reports a
//   `Sphinx parallel build error!` with no records instead; the build
//   prints the -j 1 stream whatever its -j, as the other crash pins do.
#[test]
fn a_crash_prints_the_parse_time_duplicates_before_it() {
    let parse = (
        "Press :guilabel:`a&`.\n",
        "IndexError: string index out of range",
    );
    let transform = (
        ".. epigraph::\n\n   .. default-domain:: py\n",
        "AssertionError: Losing \"classes\" attribute: ['epigraph']",
    );
    let nope = "<SRCDIR>/b.rst:4: ERROR: Unknown interpreted text role \"nope\". [docutils]\n";
    let duplicate_id = |label: &str| {
        format!(
            "<SRCDIR>/b.rst:10: ERROR: Duplicate ID: \"equation-{label}\" used by \
             <target ids=\"equation-{label}\"> and <target ids=\"equation-{label}\"> [docutils]\n"
        )
    };
    type Kind = (
        &'static str,
        fn(&str) -> String,
        fn(&str, &str, u32) -> String,
    );
    let kinds: [Kind; 4] = [
        (
            "std",
            |name| format!(".. envvar:: {name}\n"),
            |name, other, line| {
                format!(
                    "<SRCDIR>/b.rst:{line}: WARNING: duplicate envvar description of {name}, \
                     other instance in {other}\n"
                )
            },
        ),
        (
            "py",
            |name| format!(".. py:function:: {name}()\n"),
            |name, other, line| {
                format!(
                    "<SRCDIR>/b.rst:{line}: WARNING: duplicate object description of {name}, \
                     other instance in {other}, use :no-index: for one of them\n"
                )
            },
        ),
        (
            "term",
            |name| format!(".. glossary::\n\n   {name}\n      Def.\n"),
            |name, other, line| {
                format!(
                    "<SRCDIR>/b.rst:{line}: WARNING: duplicate term description of {name}, \
                     other instance in {other}\n"
                )
            },
        ),
        (
            "equation",
            |name| format!(".. math::\n   :label: {name}\n\n   x\n"),
            |name, other, line| {
                format!(
                    "<SRCDIR>/b.rst:{line}: WARNING: duplicate label of equation {name}, \
                     other instance in {other} [ref.equation]\n"
                )
            },
        ),
    ];
    for (kind, register, duplicate) in kinds {
        // The duplicates' lines, and the crash's, per kind and crash.
        let (x, y, z, parse_line, transform_line) = match kind {
            "std" | "py" => (6, 10, 18, 12, 14),
            "term" => (7, 17, 31, 21, 23),
            _ => (6, 16, 30, 21, 23),
        };
        let after = |label: &str| {
            if kind == "equation" {
                duplicate_id(label)
            } else {
                String::new()
            }
        };
        let before_the_crash = format!(
            "{nope}{}{}{}",
            duplicate("x", "a", x),
            duplicate("y", "b", y),
            after("y")
        );
        let cases = [
            (
                "parse",
                parse,
                format!(
                    "{before_the_crash}{}",
                    crash_report(None, parse.1, Some(&format!("<SRCDIR>/b.rst:{parse_line}")))
                ),
            ),
            (
                "transform",
                transform,
                format!(
                    "{before_the_crash}{}{}{}",
                    duplicate("z", "b", z),
                    after("z"),
                    crash_report(
                        None,
                        transform.1,
                        Some(&format!("<SRCDIR>/b.rst:{transform_line}"))
                    )
                ),
            ),
        ];
        for (crash_name, (crash, _), expected) in cases {
            let files = duplicates_then_crash(register, crash);
            let files: Vec<(&str, &str)> = files
                .iter()
                .map(|(name, text)| (*name, text.as_str()))
                .collect();
            for jobs in ["1", "4"] {
                let test = format!("t19b4b-{kind}-{crash_name}-j{jobs}");
                assert_eq!(
                    crash_stream(&test, &files, &[], &["-j", jobs]),
                    expected,
                    "{test}"
                );
                assert_eq!(
                    native_crash_stream_with(&format!("{test}-native"), &files, &[], &["-j", jobs]),
                    expected,
                    "{test} native"
                );
            }
        }
    }
}

/// Decision 13, a crash at resolve time: Sphinx 9.1.0 resolves each
/// document as it writes it, in sorted docname order, after the whole
/// read and the consistency checks. So the stream holds every read
/// record, the consistency check's, the resolve records of the documents
/// written before the crashing one, and the crashing document's up to the
/// reference that crashes; here an explicit `:numref:` title with a
/// positional field, which `str.format` cannot fill (`IndexError`, which
/// `_resolve_numref_xref` does not catch). Probed on Sphinx 9.1.0.
#[test]
fn a_crash_at_resolve_time_prints_the_read_records_first() {
    let table = ".. _tbl:\n\n.. table:: Cap\n\n   ===  ===\n   a    b\n   ===  ===\n\n";
    let b = format!(
        "B\n=\n\nFirst :nope:`y` and :ref:`nolabel-b1`.\n\n{table}\
         See :numref:`Tab {{0}} {{number}} <tbl>` and :ref:`nolabel-b2`.\n"
    );
    let files = [
        (
            "conf.py",
            "project = 'Temp'\nhtml_logo = 'missing.png'\nnumfig = True\n",
        ),
        (
            "index.rst",
            "Index\n=====\n\n.. toctree::\n\n   a\n   b\n   c\n",
        ),
        ("a.rst", "A\n=\n\nSee :nope:`x` and :ref:`nolabel-a`.\n"),
        ("b.rst", b.as_str()),
        ("c.rst", "C\n=\n\nAlso :nope:`w` and :ref:`nolabel-c`.\n"),
        ("orphan.rst", "Orphan\n======\n\nText.\n"),
    ];
    assert_eq!(
        resolve_crash_stream("t17a2-stream-resolve", &files, &[], &[], &["a.html"]),
        format!(
            "\
WARNING: logo file 'missing.png' does not exist
<SRCDIR>/a.rst:4: ERROR: Unknown interpreted text role \"nope\". [docutils]
<SRCDIR>/b.rst:4: ERROR: Unknown interpreted text role \"nope\". [docutils]
<SRCDIR>/c.rst:4: ERROR: Unknown interpreted text role \"nope\". [docutils]
<SRCDIR>/orphan.rst: WARNING: document isn't included in any toctree [toc.not_included]
<SRCDIR>/a.rst:4: WARNING: undefined label: 'nolabel-a' [ref.ref]
<SRCDIR>/b.rst:4: WARNING: undefined label: 'nolabel-b1' [ref.ref]
{}",
            crash_report(
                None,
                "IndexError: Replacement index 0 out of range for positional args tuple",
                Some("<SRCDIR>/b.rst:14")
            )
        )
    );
    // `out_dir` would empty it.
    let out = std::env::temp_dir().join("sphinx-ultra-e2e-t17a2-stream-resolve");
    assert!(out.join("_sources").join("a.rst.txt").is_file());
    for name in [".buildinfo", "searchindex.js", "objects.inv"] {
        assert!(!out.join(name).exists(), "{name}");
    }
}

/// Decision 13, crash input 1: `HandleCodeBlocks` (210) replaces an empty
/// block quote by its no children, and docutils' `replace_self([])`
/// asserts that no basic attribute is lost, so a quote with a class whose
/// content makes no node crashes Sphinx 9.1.0 there, where the quote is.
fn assert_empty_quote_exits_two(test: &str, index: &str, classes: &str) {
    assert_eq!(
        crash_stream(test, &[("index.rst", index)], &[], &[]),
        crash_report(
            None,
            &format!("AssertionError: Losing \"classes\" attribute: {classes}"),
            Some("<SRCDIR>/index.rst:5")
        )
    );
}

/// Crash input 1: an `epigraph` whose content parses to nothing.
#[test]
fn empty_epigraph_exits_two() {
    assert_empty_quote_exits_two(
        "t17a2-crash-epigraph",
        "Para.\n\n.. epigraph::\n\n   .. default-domain:: py\n",
        "['epigraph']",
    );
}

/// Crash input 1: a `highlights` whose content parses to nothing.
#[test]
fn empty_highlights_exits_two() {
    assert_empty_quote_exits_two(
        "t17a2-crash-highlights",
        "Para.\n\n.. highlights::\n\n   .. default-domain:: py\n",
        "['highlights']",
    );
}

/// Crash input 1: a `pull-quote` whose content parses to nothing.
#[test]
fn empty_pull_quote_exits_two() {
    assert_empty_quote_exits_two(
        "t17a2-crash-pull-quote",
        "Para.\n\n.. pull-quote::\n\n   .. default-domain:: py\n",
        "['pull-quote']",
    );
}

/// Crash input 1: `.. rst-class::` gives its classes to each node its
/// content makes, an indented block that parses to nothing among them.
#[test]
fn empty_quote_under_rst_class_exits_two() {
    assert_empty_quote_exits_two(
        "t17a2-crash-rst-class",
        ".. rst-class:: foo bar\n\n   Para.\n\n      .. default-domain:: py\n",
        "['foo', 'bar']",
    );
}

/// Decision 13, crash input 2: `Substitutions` (220) looks a nested
/// reference's name up with `normed[name.lower()]`, which raises
/// `KeyError` when no definition has it, while the copy of the reference
/// that holds it is made.
#[test]
fn undefined_nested_substitution_exits_two() {
    assert_eq!(
        crash_stream(
            "t17a2-crash-subst-undefined",
            &[(
                "index.rst",
                "Use |a| here.\n\n.. |a| replace:: x |Nope| y\n"
            )],
            &[],
            &[],
        ),
        crash_report(None, "KeyError: 'nope'", Some("<SRCDIR>/index.rst:1"))
    );
}

/// Crash input 2: a definition found circular a second time, after the
/// first message took its place, is replaced again: `replace_self` looks
/// it up among its former parent's children (`ValueError`, naming it by
/// docutils' `repr`), after the second message is logged.
#[test]
fn circular_substitution_reported_twice_exits_two() {
    let detected = "<SRCDIR>/index.rst:3: ERROR: Circular substitution definition detected:\n\n\
                    .. |c| replace:: |c| |c| [docutils]\n";
    assert_eq!(
        crash_stream(
            "t17a2-crash-subst-twice",
            &[("index.rst", "P0 |c| q.\n\n.. |c| replace:: |c| |c|\n")],
            &[],
            &[],
        ),
        format!(
            "<SRCDIR>/index.rst:1: ERROR: Circular substitution definition referenced: \"c\". \
             [docutils]\n{detected}{detected}{}",
            crash_report(
                None,
                "ValueError: <substitution_definition \"c\": <substitution_reference...><#text: \
                 ' '><substitution_ref ...> is not in list",
                Some("<SRCDIR>/index.rst:3")
            )
        )
    );
}

/// Crash input 2: a reference left in a copy that a circular reference
/// stopped before it was placed is reached by the loop all the same, and
/// when its own copy is circular, the copy it stands in is replaced by the
/// message: that copy has no parent (`AttributeError`).
#[test]
fn circular_substitution_in_a_dropped_copy_exits_two() {
    let detected = |line: u32, definition: &str| {
        format!(
            "<SRCDIR>/index.rst:{line}: ERROR: Circular substitution definition detected:\n\n\
             {definition} [docutils]\n"
        )
    };
    let referenced = |name: &str, line: u32| {
        format!(
            "<SRCDIR>/index.rst:{line}: ERROR: Circular substitution definition referenced: \
             \"{name}\". [docutils]\n"
        )
    };
    let a = ".. |a| replace:: |b| |a|";
    assert_eq!(
        crash_stream(
            "t17a2-crash-subst-dropped",
            &[(
                "index.rst",
                "P0 |a| q.\n\nP1 |a| q.\n\n.. |a| replace:: |b| |a|\n.. |b| replace:: |b|\n",
            )],
            &[],
            &[],
        ),
        format!(
            "{}{}{}{}{}{}{}",
            referenced("a", 3),
            detected(5, a),
            detected(6, ".. |b| replace:: |b|"),
            referenced("b", 1),
            referenced("a", 1),
            detected(5, a),
            crash_report(
                None,
                "AttributeError: 'NoneType' object has no attribute 'replace'",
                Some("<SRCDIR>/index.rst:5")
            )
        )
    );
}

/// Decision 13, crash input 3: `today_fmt`'s `%U` and `%W` map to babel's
/// `WW`, which babel rejects. Sphinx's `babel_format_date` takes the
/// `ValueError` for an unknown locale, warns `Invalid Babel locale`, and
/// tries `en`, which raises it again, where `|today|` is substituted
/// (`DefaultSubstitutions`, 210).
#[test]
fn today_fmt_week_number_exits_two() {
    for (test, today_fmt) in [
        ("t17a2-crash-today-fmt-u", "%U"),
        ("t17a2-crash-today-fmt-w", "%Y week %W"),
    ] {
        let conf = format!("project = 'Temp'\ntoday_fmt = '{today_fmt}'\n");
        assert_eq!(
            crash_stream(
                test,
                &[
                    ("conf.py", conf.as_str()),
                    ("index.rst", "Index\n=====\n\nToday |today|.\n"),
                ],
                &[],
                &[],
            ),
            format!(
                "WARNING: Invalid Babel locale: 'en'. [i18n.babel]\n{}",
                crash_report(
                    None,
                    "ValueError: Invalid length for field: 'WW'",
                    Some("<SRCDIR>/index.rst:4")
                )
            ),
            "{today_fmt}"
        );
    }
}

/// Decision 13, crash input 4: Sphinx 9.1.0 reads `SOURCE_DATE_EPOCH`
/// three times, and each can crash it. `sphinx.builders.gettext`, which
/// Sphinx loads before it logs anything about the configuration, takes
/// `time.gmtime(float(value))` when it is imported; `correct_copyright_year`,
/// a `config-inited` handler, `int(value)`, which Sphinx reports as an
/// `ExtensionError` naming the handler (its address in memory, which no
/// build can repeat, is elided), after the records of the handlers before
/// it; and `format_date`, where `|today|` is substituted,
/// `datetime.fromtimestamp(float(value))`, which holds only years 1 to
/// 9999. Probed on Sphinx 9.1.0.
#[test]
fn unreadable_source_date_epoch_exits_two() {
    let conf = ("conf.py", "project = 'Temp'\nhtml_logo = 'missing.png'\n");
    let index = ("index.rst", "Index\n=====\n\nToday :nope:`x` |today|.\n");
    let logo = "WARNING: logo file 'missing.png' does not exist\n";
    let role = "<SRCDIR>/index.rst:4: ERROR: Unknown interpreted text role \"nope\". [docutils]\n";
    // 4,301 digits, which `float()` reads as 1.
    let over_the_int_limit = format!("{}1", "0".repeat(4300));
    let eoverflow = if cfg!(target_os = "macos") {
        "[Errno 84] Value too large to be stored in data type"
    } else {
        "[Errno 75] Value too large for defined data type"
    };
    let gmtime_int = format!(
        "{logo}{}",
        crash_report(
            Some("Extension error (sphinx.config)"),
            &format!(
                "sphinx.errors.ExtensionError: Handler <function correct_copyright_year at 0x...> \
                 for event 'config-inited' threw an exception (exception: {eoverflow})"
            ),
            None,
        )
    );
    for (test, epoch, expected) in [
        // `gmtime(int(value))` raises for a year `struct tm` does not
        // hold, where the import's `gmtime(float(value))` read the rounded
        // value (S/t19b8a/specs/epoch_*, epoch_notoday_*: also without
        // `|today|` in the project).
        (
            "t19b8a-crash-epoch-gmtime-int",
            "-67768040609740801",
            gmtime_int.clone(),
        ),
        (
            "t17a2-crash-epoch-float",
            "soon",
            crash_report(
                None,
                "ValueError: could not convert string to float: 'soon'",
                None,
            ),
        ),
        (
            "t17a2-crash-epoch-int",
            "1.5",
            format!(
                "{logo}{}",
                crash_report(
                    Some("Extension error (sphinx.config)"),
                    "sphinx.errors.ExtensionError: Handler <function correct_copyright_year at \
                     0x...> for event 'config-inited' threw an exception (exception: invalid \
                     literal for int() with base 10: '1.5')",
                    None,
                )
            ),
        ),
        (
            "t17a2-crash-epoch-year",
            "300000000000",
            format!(
                "{logo}{role}{}",
                crash_report(
                    None,
                    "ValueError: year 11476 is out of range",
                    Some("<SRCDIR>/index.rst:4"),
                )
            ),
        ),
        // `float()` and `int()` read a decimal digit of any script
        // (ARABIC-INDIC here) and strip ASCII whitespace alone, not the C0
        // separators `str.isspace` also admits.
        (
            "t17a2-crash-epoch-int-digits",
            "\u{661}.\u{665}",
            format!(
                "{logo}{}",
                crash_report(
                    Some("Extension error (sphinx.config)"),
                    "sphinx.errors.ExtensionError: Handler <function correct_copyright_year at \
                     0x...> for event 'config-inited' threw an exception (exception: invalid \
                     literal for int() with base 10: '\u{661}.\u{665}')",
                    None,
                )
            ),
        ),
        (
            "t17a2-crash-epoch-year-digits",
            "\u{663}\u{660}\u{660}\u{660}\u{660}\u{660}\u{660}\u{660}\u{660}\u{660}\u{660}\u{660}",
            format!(
                "{logo}{role}{}",
                crash_report(
                    None,
                    "ValueError: year 11476 is out of range",
                    Some("<SRCDIR>/index.rst:4"),
                )
            ),
        ),
        (
            "t17a2-crash-epoch-separator",
            "\x1c1700000000",
            crash_report(
                None,
                "ValueError: could not convert string to float: '\\x1c1700000000'",
                None,
            ),
        ),
        // `int()` reads no more than 4,300 digits, leading zeros among
        // them, where `float()` reads any number.
        (
            "t17a2-crash-epoch-int-limit",
            over_the_int_limit.as_str(),
            format!(
                "{logo}{}",
                crash_report(
                    Some("Extension error (sphinx.config)"),
                    "sphinx.errors.ExtensionError: Handler <function correct_copyright_year at \
                     0x...> for event 'config-inited' threw an exception (exception: Exceeds the \
                     limit (4300 digits) for integer string conversion: value has 4301 digits; use \
                     sys.set_int_max_str_digits() to increase the limit)",
                    None,
                )
            ),
        ),
    ] {
        assert_eq!(
            crash_stream(test, &[conf, index], &[("SOURCE_DATE_EPOCH", epoch)], &[]),
            expected,
            "{test}"
        );
    }
    // The native subcommand reads `SOURCE_DATE_EPOCH` as sphinx-build mode
    // does (decision 13: an input both modes take crashes both).
    assert_eq!(
        native_crash_stream(
            "t19b8b-crash-epoch-gmtime-int-native",
            &[conf, index],
            &[("SOURCE_DATE_EPOCH", "-67768040609740801")]
        ),
        gmtime_int
    );
}

/// Python's `float()` and `int()` read a decimal digit of any script as
/// its ASCII digit, and whitespace past ASCII as a space (CPython's
/// `_PyUnicode_TransformDecimalAndSpaceToASCII`), so Sphinx 9.1.0 reads a
/// `SOURCE_DATE_EPOCH` of ARABIC-INDIC or FULLWIDTH digits, grouped or
/// not, or one between a NO-BREAK SPACE and an IDEOGRAPHIC SPACE, as it
/// reads `1700000000`: the build succeeds with no record, and `|today|`
/// is that day. Probed on Sphinx 9.1.0 (`Built on20231114`); the pages
/// are 5b's, so the date is read from the search index.
#[test]
fn a_source_date_epoch_of_any_decimal_digits_dates_the_build() {
    let src = temp_source(
        "t17a2-epoch-digits",
        &[
            ("conf.py", "project = 'Temp'\ntoday_fmt = 'on%Y%m%d'\n"),
            ("index.rst", "Index\n=====\n\nBuilt |today|.\n"),
        ],
    );
    for (name, epoch) in [
        (
            "arabic",
            "\u{661}\u{667}\u{660}\u{660}\u{660}\u{660}\u{660}\u{660}\u{660}\u{660}",
        ),
        (
            "fullwidth",
            "\u{ff11}\u{ff17}\u{ff10}\u{ff10}\u{ff10}\u{ff10}\u{ff10}\u{ff10}\u{ff10}\u{ff10}",
        ),
        (
            "grouped",
            "\u{661}_\u{667}\u{660}\u{660}_\u{660}\u{660}\u{660}_\u{660}\u{660}\u{660}",
        ),
        ("spaced", "\u{a0}1700000000\u{3000}"),
    ] {
        let out = out_dir(&format!("t17a2-epoch-digits-{name}"));
        let log = out.with_extension("w");
        let _ = std::fs::remove_file(&log);
        let result = bin()
            .arg(&src)
            .arg(&out)
            .args(["-q", "-w"])
            .arg(&log)
            .env("SOURCE_DATE_EPOCH", epoch)
            .output()
            .expect("binary should run");
        assert!(result.status.success(), "{name}: {}", stderr_of(&result));
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "", "{name}");
        let terms = search_value(&out)["terms"].clone();
        assert!(
            terms.get("on20231114").is_some(),
            "{name}: no term on20231114 in {terms}"
        );
    }
}

/// Decision 13, crash input 4, the configuration's records: those Sphinx
/// logs before `correct_copyright_year` raises — the ignored `-D`
/// override, `deprecate_source_encoding` (790) and the HTML builder's logo
/// check (800, registered before `sphinx.config`'s handlers) — print
/// before the report, and the type and `primary_domain` checks that would
/// follow it do not. Probed on Sphinx 9.1.0.
#[test]
fn a_configuration_crash_prints_the_records_before_it() {
    assert_eq!(
        crash_stream(
            "t17a2-crash-config-records",
            &[
                (
                    "conf.py",
                    "project = 'Temp'\nhtml_logo = 'missing.png'\nsmartquotes = 'yes'\n\
                     primary_domain = 'nope'\nsource_encoding = 'latin-1'\n",
                ),
                ("index.rst", "Index\n=====\n\nText.\n"),
            ],
            &[("SOURCE_DATE_EPOCH", "1.5")],
            &["-D", "nonexistent_key=1"],
        ),
        format!(
            "\
WARNING: unknown config value 'nonexistent_key' in override, ignoring
WARNING: Support for source encodings other than UTF-8 is deprecated and will be removed in \
             Sphinx 10. Please comment at https://github.com/sphinx-doc/sphinx/issues/13665 if \
             this causes a problem.
WARNING: logo file 'missing.png' does not exist
{}",
            crash_report(
                Some("Extension error (sphinx.config)"),
                "sphinx.errors.ExtensionError: Handler <function correct_copyright_year at 0x...> \
                 for event 'config-inited' threw an exception (exception: invalid literal for \
                 int() with base 10: '1.5')",
                None,
            )
        )
    );
}

/// `check_confval_types` reports a discovery key's literal under its Python
/// type, a tuple `include_patterns` as `tuple`, in Sphinx's registration
/// order among the other checked keys, after the 790 and the HTML
/// builder's 800 records; a tuple `html_static_path` and a dict
/// `html_extra_path` warn nothing (the HTML builder's validators leave a
/// list), and a tuple `smartquotes` or `maximum_signature_line_length` is
/// a `tuple`. A `-D` override of the key is a list (`convert_overrides`
/// splits it), which nothing reports. Both CLI modes print the same
/// stream.
//
// oracle: Sphinx 9.1.0 over S/t19b8a/specs/types_e2e.json and
//   types_e2e_D.json (exit 0 with each; outputs in S/t19b8a/out/).
#[test]
fn discovery_key_type_warnings_follow_sphinx() {
    let files = [
        (
            "conf.py",
            "source_encoding = 'latin-1'\nhtml_logo = 'missing.png'\nprimary_domain = 'nope'\n\
             rst_prolog = 0\nsmartquotes = ()\ninclude_patterns = ('**',)\n\
             html_static_path = ('_static',)\nmaximum_signature_line_length = ()\n\
             html_extra_path = {'_extra': 1}\n",
        ),
        ("index.rst", "Index\n=====\n\nText.\n"),
        ("_static/keep.txt", "x\n"),
        ("_extra/robots.txt", "x\n"),
    ];
    let src = temp_source("t19b8a-discovery-types", &files);
    let include =
        "WARNING: The config value `include_patterns' has type `tuple'; expected `str'.\n";
    let rest = "\
WARNING: The config value `rst_prolog' has type `int'; expected `str'.
WARNING: The config value `maximum_signature_line_length' has type `tuple'; expected `NoneType' \
or `int'.
WARNING: The config value `smartquotes' has type `tuple'; expected `bool'.
WARNING: primary_domain 'nope' not found, ignored.
";
    let (result, written) = warning_stream(&src, &out_dir("t19b8a-discovery-types"), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(
        written,
        format!("{CONFIG_RECORDS_BEFORE_THE_COPYRIGHT_YEAR}{include}{rest}")
    );
    let (result, written) = warning_stream(
        &src,
        &out_dir("t19b8a-discovery-types-d"),
        &["-D", "include_patterns=**"],
    );
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(
        written,
        format!("{CONFIG_RECORDS_BEFORE_THE_COPYRIGHT_YEAR}{rest}"),
        "-D include_patterns"
    );
    let out = out_dir("t19b8a-discovery-types-native");
    let log = out.with_extension("w");
    let result = bin()
        .args(["build", "--source"])
        .arg(&src)
        .arg("--output")
        .arg(&out)
        .arg("-w")
        .arg(&log)
        .output()
        .expect("binary should run");
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(
        srcdir_spelled(&std::fs::read(&log).unwrap(), &src),
        format!("{CONFIG_RECORDS_BEFORE_THE_COPYRIGHT_YEAR}{include}{rest}"),
        "native"
    );
}

/// The configuration of [`configuration_records_follow_the_handler_order`]:
/// one value for each `config-inited` check that warns.
const CONFIG_RECORDS_CONF: &str = "project = 'Temp'\nhtml_logo = 'missing.png'\n\
                                   smartquotes = 'yes'\nprimary_domain = 'nope'\n\
                                   source_encoding = 'latin-1'\n";

/// The records Sphinx 9.1.0 logs for [`CONFIG_RECORDS_CONF`] up to
/// `correct_copyright_year`: `deprecate_source_encoding` (790), then the
/// HTML builder's logo check (800, `sphinx.builders.html` registers it
/// before `sphinx.config` registers its handlers).
const CONFIG_RECORDS_BEFORE_THE_COPYRIGHT_YEAR: &str = "\
WARNING: Support for source encodings other than UTF-8 is deprecated and will be removed in \
Sphinx 10. Please comment at https://github.com/sphinx-doc/sphinx/issues/13665 if this causes a \
problem.
WARNING: logo file 'missing.png' does not exist
";

/// The `config-inited` records in Sphinx's handler order (priority, then
/// registration), whatever the order of conf.py: `deprecate_source_encoding`
/// (790), the HTML builder's logo check (800), then, after
/// `correct_copyright_year`, `sphinx.config`'s `check_confval_types` and
/// `check_primary_domain` (800). Probed on Sphinx 9.1.0, which exits 0.
#[test]
fn configuration_records_follow_the_handler_order() {
    let src = temp_source(
        "t17a2-config-order",
        &[
            ("conf.py", CONFIG_RECORDS_CONF),
            ("index.rst", "Index\n=====\n\nText.\n"),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir("t17a2-config-order"), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(
        written,
        format!(
            "{CONFIG_RECORDS_BEFORE_THE_COPYRIGHT_YEAR}\
             WARNING: The config value `smartquotes' has type `str'; expected `bool'.\n\
             WARNING: primary_domain 'nope' not found, ignored.\n"
        )
    );
}

/// A native build of `files` with `env` set that Sphinx 9.1.0 would crash
/// on (decision 13): it exits 2, and its `-w` file, returned with the
/// source directory spelled `<SRCDIR>/`, holds the stream sphinx-build
/// mode prints.
fn native_crash_stream(test: &str, files: &[(&str, &str)], env: &[(&str, &str)]) -> String {
    native_crash_stream_with(test, files, env, &[])
}

/// [`native_crash_stream`], with `extra` arguments after the subcommand's
/// own.
fn native_crash_stream_with(
    test: &str,
    files: &[(&str, &str)],
    env: &[(&str, &str)],
    extra: &[&str],
) -> String {
    let src = temp_source(test, files);
    let src = sphinx_ultra::utils::canonicalize_simplified(&src).unwrap();
    let out = out_dir(test);
    let log = out.with_extension("w");
    let _ = std::fs::remove_file(&log);
    let mut command = bin();
    command
        .arg("build")
        .arg("--source")
        .arg(&src)
        .arg("--output")
        .arg(&out)
        .arg("-w")
        .arg(&log)
        .args(extra);
    for (key, value) in env {
        command.env(key, value);
    }
    let result = command.output().expect("binary should run");
    assert_eq!(
        result.status.code(),
        Some(2),
        "{test}: {}",
        stderr_of(&result)
    );
    srcdir_spelled(&std::fs::read(&log).unwrap(), &src)
}

/// The native subcommand writes a `config-inited` crash's stream to its
/// `-w` file as sphinx-build mode prints it: the configuration's records
/// logged before `correct_copyright_year` raises, which it otherwise
/// writes once the build is done, then the report; and it exits 2.
#[test]
fn a_native_configuration_crash_writes_the_records_before_it() {
    assert_eq!(
        native_crash_stream(
            "t17a2-native-config-crash",
            &[
                ("conf.py", CONFIG_RECORDS_CONF),
                ("index.rst", "Index\n=====\n\nText.\n"),
            ],
            &[("SOURCE_DATE_EPOCH", "1.5")],
        ),
        format!(
            "{CONFIG_RECORDS_BEFORE_THE_COPYRIGHT_YEAR}{}",
            crash_report(
                Some("Extension error (sphinx.config)"),
                "sphinx.errors.ExtensionError: Handler <function correct_copyright_year at 0x...> \
                 for event 'config-inited' threw an exception (exception: invalid literal for \
                 int() with base 10: '1.5')",
                None,
            )
        )
    );
}

/// The native subcommand crashes on a `SOURCE_DATE_EPOCH` `float()`
/// rejects where Sphinx 9.1.0 does, while it sets its application up,
/// before it logs anything about the configuration: the `-w` file holds
/// the report alone, and the build exits 2.
#[test]
fn a_native_build_crashes_on_an_unreadable_source_date_epoch_first() {
    assert_eq!(
        native_crash_stream(
            "t17a2-native-epoch-crash",
            &[
                ("conf.py", CONFIG_RECORDS_CONF),
                ("index.rst", "Index\n=====\n\nText.\n"),
            ],
            &[("SOURCE_DATE_EPOCH", "soon")],
        ),
        crash_report(
            None,
            "ValueError: could not convert string to float: 'soon'",
            None,
        )
    );
}

/// Decision 13: `del app.config.<key>` in conf.py's `setup(app)`, or `del
/// app.config['<key>']`, which `Config.__delitem__` turns into the same
/// `delattr` (`SP/sphinx/config.py:484-485`), crashes Sphinx 9.1.0 with
/// `AttributeError`: `Config` has no `__delattr__`, and the value is in no
/// instance `__dict__` yet. `setup()` runs before Sphinx logs anything
/// about the configuration, so the report comes alone, with a `-D`
/// override of the key or of an unknown key as without, in both CLI
/// modes; a `SOURCE_DATE_EPOCH` the builtin extensions' import rejects
/// crashes Sphinx before conf.py runs, and its report wins.
//
// oracle: Sphinx 9.1.0 over each project (S/t19b8a/specs/del_attr_setup_*,
//   del_item_setup_*, del_attr_setup_records, del_item_records,
//   pair_setup_epoch_import, pair_setup_epoch_config; outputs in
//   S/t19b8a/out/): exit 2, no record, the AttributeError.
#[test]
fn a_config_value_deleted_in_setup_exits_two() {
    let index = ("index.rst", "T\n=\n\nText.\n");
    for (test, conf, key) in [
        (
            "t19b8a-del-attr-setup",
            "extensions = []\ndef setup(app):\n    del app.config.rst_prolog\n",
            "rst_prolog",
        ),
        (
            "t19b8a-del-item-setup",
            "extensions = []\nrst_epilog = 'a'\ndef setup(app):\n    \
             del app.config['rst_epilog']\n",
            "rst_epilog",
        ),
        // S/t19b8a/specs/ss_del_setup.json
        (
            "t19b8a-del-attr-setup-suffix",
            "extensions = []\ndef setup(app):\n    del app.config.source_suffix\n",
            "source_suffix",
        ),
    ] {
        let expected = crash_report(
            None,
            &format!("AttributeError: 'Config' object has no attribute '{key}'"),
            None,
        );
        let override_ = format!("{key}=x");
        for extra in [
            &[][..],
            &["-D", "nonexistent_key=1"][..],
            &["-D", override_.as_str()][..],
        ] {
            assert_eq!(
                conf_crash_stream(test, &[("conf.py", conf), index], &[], extra),
                expected,
                "{test} {extra:?}"
            );
        }
        assert_eq!(
            native_crash_stream(test, &[("conf.py", conf), index], &[]),
            expected,
            "{test} native"
        );
        assert_eq!(
            conf_crash_stream(
                test,
                &[("conf.py", conf), index],
                &[("SOURCE_DATE_EPOCH", "1.5")],
                &[]
            ),
            expected,
            "{test}: setup() runs before config-inited"
        );
        assert_eq!(
            conf_crash_stream(
                test,
                &[("conf.py", conf), index],
                &[("SOURCE_DATE_EPOCH", "soon")],
                &[]
            ),
            crash_report(
                None,
                "ValueError: could not convert string to float: 'soon'",
                None,
            ),
            "{test}: the import's crash comes first"
        );
    }
}

/// Decision 13: `config.rst_epilog += ...` (or `rst_prolog`) in a
/// `config-inited` handler conf.py's `setup(app)` connects at the default
/// priority, 500, with no value of the key in conf.py and no `-D` override
/// of it, adds to `None`: Sphinx 9.1.0's event manager raises the
/// `TypeError` as an `ExtensionError` naming the handler
/// (`SP/sphinx/events.py:452`), whose module, conf.py's, has no name, so
/// the report's heading is `Extension error`. The handler runs after the
/// override warnings and before `deprecate_source_encoding` (790) and the
/// logo check (800), and before `correct_copyright_year`'s crash; the first
/// handler connected that crashes is the one reported. The native
/// subcommand writes the same stream.
//
// oracle: Sphinx 9.1.0 over each project (S/t19b8a/specs/
//   attr_inited_plus_noD_*, inited_plus_two_handlers, inited_plus_none_literal,
//   pair_inited_epoch_config; outputs in S/t19b8a/out/).
#[test]
fn a_config_inited_handler_adding_to_an_unset_value_exits_two() {
    let index = ("index.rst", "T\n=\n\nText.\n");
    let handler_crash = |handler: &str, right: &str| {
        crash_report(
            Some("Extension error"),
            &format!(
                "sphinx.errors.ExtensionError: Handler <function {handler} at 0x...> for event \
                 'config-inited' threw an exception (exception: unsupported operand type(s) for \
                 +=: 'NoneType' and '{right}')"
            ),
            None,
        )
    };
    let records = "extensions = []\nhtml_logo = 'missing.png'\nsource_encoding = 'latin-1'\n\
                   smartquotes = 'yes'\n\
                   def f(app, config):\n    config.rst_epilog += '.. |a| replace:: A\\n'\n\
                   def setup(app):\n    app.connect('config-inited', f)\n";
    assert_eq!(
        conf_crash_stream(
            "t19b8a-inited-plus",
            &[("conf.py", records), index],
            &[("SOURCE_DATE_EPOCH", "1.5")],
            &["-D", "nonexistent_key=1"],
        ),
        format!(
            "WARNING: unknown config value 'nonexistent_key' in override, ignoring\n{}",
            handler_crash("f", "str")
        )
    );
    assert_eq!(
        native_crash_stream("t19b8a-inited-plus", &[("conf.py", records), index], &[]),
        handler_crash("f", "str"),
        "native"
    );
    // With an override of the key, Sphinx adds to the override and builds
    // (S/t19b8a/specs/attr_inited_plus_D_*); this crate keeps the
    // configuration error of an attribute binding no override replaces
    // ([`an_attribute_binding_is_fatal_even_with_a_d_override`]).
    let src = temp_source("t19b8a-inited-plus-d", &[("conf.py", records), index]);
    let (result, written) = warning_stream(
        &src,
        &out_dir("t19b8a-inited-plus-d"),
        &["-D", "rst_epilog=x"],
    );
    assert_eq!(result.status.code(), Some(2), "{}", stderr_of(&result));
    assert!(
        written.ends_with(
            "cannot evaluate rst_epilog (conf.py, line 6: an assignment to an attribute of that \
             name): sphinx-ultra reads conf.py without running it, so rst_prolog and rst_epilog \
             must be string literals; conf.py changes an attribute or item of that name, which a \
             -D rst_epilog=... override does not replace, so edit conf.py\n"
        ),
        "{written}"
    );
    for (test, conf, handler, right) in [
        (
            "t19b8a-inited-plus-prolog",
            "extensions = []\ndef on_init(app, config):\n    config.rst_prolog += 'x'\n\
             def setup(app):\n    app.connect('config-inited', on_init)\n",
            "on_init",
            "str",
        ),
        (
            "t19b8a-inited-plus-none",
            "extensions = []\nrst_epilog = None\ndef f(app, config):\n    \
             config.rst_epilog += ['x']\ndef setup(app):\n    app.connect('config-inited', f)\n",
            "f",
            "list",
        ),
        (
            "t19b8a-inited-plus-two",
            "extensions = []\ndef f(app, config):\n    config.rst_prolog += 'x'\n\
             def g(app, config):\n    config.rst_epilog += 'y'\ndef setup(app):\n    \
             app.connect('config-inited', g)\n    app.connect('config-inited', f)\n",
            "g",
            "str",
        ),
    ] {
        assert_eq!(
            conf_crash_stream(test, &[("conf.py", conf), index], &[], &[]),
            handler_crash(handler, right),
            "{test}"
        );
    }
}

/// A conf.py `source_suffix` this crate cannot evaluate is a configuration
/// error naming the key and the line, as an unevaluable `rst_prolog` is
/// (ruling D2, T17c-06): Sphinx 9.1.0 builds `ss_concat` with both
/// suffixes. A `-D source_suffix=<suffix>` override replaces it, and both
/// build with that one suffix read as reStructuredText, here leaving
/// `other.txt` out of the documents. An attribute of that name set in
/// `setup(app)` is a binding no override replaces. The native subcommand
/// fails its configuration with the same error.
//
// oracle: Sphinx 9.1.0 over S/t19b8a/specs/ss_concat.json (exit 0),
//   ss_concat_D_rst.json (exit 0, the toctree warning below),
//   ss_attr_setup.json (exit 0); outputs in S/t19b8a/out/ss_*.base.out.
#[test]
fn an_unevaluable_source_suffix_is_a_configuration_error() {
    let files = |conf| {
        [
            ("conf.py", conf),
            ("index.rst", "Index\n=====\n\n.. toctree::\n\n   other\n"),
            ("other.txt", "Other\n=====\n\nText.\n"),
        ]
    };
    let concat = files("source_suffix = ['.rst'] + ['.txt']\n");
    let src = temp_source("t19b8a-suffix-concat", &concat);
    let out = out_dir("t19b8a-suffix-concat");
    let error = "\nConfiguration error!\n\n    sphinx.errors.ConfigError: cannot evaluate \
                 source_suffix (conf.py, line 1: trailing expression): sphinx-ultra reads conf.py \
                 without running it, so source_suffix must be a string, list, tuple or dict \
                 literal; set it with -D source_suffix=... to build without editing conf.py (the \
                 override is one suffix, read as reStructuredText)\n";
    let (result, written) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(2), "{}", stderr_of(&result));
    assert_eq!(written, error);
    let (result, written) = warning_stream(&src, &out, &["-D", "source_suffix=.rst"]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(
        written,
        "<SRCDIR>/index.rst:4: WARNING: toctree contains reference to nonexisting document \
         'other' [toc.not_readable]\n"
    );
    let native = bin()
        .args(["build", "--source"])
        .arg(&src)
        .arg("--output")
        .arg(out_dir("t19b8a-suffix-concat-native"))
        .output()
        .expect("binary should run");
    assert_eq!(native.status.code(), Some(1), "{}", stderr_of(&native));
    // The native subcommand takes no `-D`: its error names the
    // sphinx-build form of the command.
    let native_error = "Error: cannot evaluate source_suffix (conf.py, line 1: trailing \
                        expression): sphinx-ultra reads conf.py without running it, so \
                        source_suffix must be a string, list, tuple or dict literal; run \
                        `sphinx-ultra SOURCEDIR OUTPUTDIR -D source_suffix=...` (`sphinx-ultra \
                        build` takes no -D) to build without editing conf.py (the override is \
                        one suffix, read as reStructuredText)";
    assert!(
        stderr_of(&native).lines().any(|line| line == native_error),
        "{}",
        stderr_of(&native)
    );

    // A list changed in place (S/t19b8a/specs/ss_append.json: Sphinx
    // builds with both suffixes; ss_append_D.json: the override's one).
    let append = files("source_suffix = ['.rst']\nsource_suffix.append('.txt')\n");
    let src = temp_source("t19b8a-suffix-append", &append);
    let out = out_dir("t19b8a-suffix-append");
    let (result, written) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(2), "{}", stderr_of(&result));
    assert_eq!(
        written,
        "\nConfiguration error!\n\n    sphinx.errors.ConfigError: cannot evaluate \
         source_suffix (conf.py, line 2: a call of a method that changes it): sphinx-ultra \
         reads conf.py without running it, so source_suffix must be a string, list, tuple or \
         dict literal; set it with -D source_suffix=... to build without editing conf.py (the \
         override is one suffix, read as reStructuredText)\n"
    );
    let (result, written) = warning_stream(&src, &out, &["-D", "source_suffix=.rst"]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(
        written,
        "<SRCDIR>/index.rst:4: WARNING: toctree contains reference to nonexisting document \
         'other' [toc.not_readable]\n"
    );

    let attr = files("def setup(app):\n    app.config.source_suffix = ['.rst', '.txt']\n");
    let src = temp_source("t19b8a-suffix-attr-setup", &attr);
    for extra in [&[][..], &["-D", "source_suffix=.rst"][..]] {
        let (result, written) = warning_stream(&src, &out_dir("t19b8a-suffix-attr-setup"), extra);
        assert_eq!(
            result.status.code(),
            Some(2),
            "{extra:?}: {}",
            stderr_of(&result)
        );
        assert_eq!(
            written,
            "\nConfiguration error!\n\n    sphinx.errors.ConfigError: cannot evaluate \
             source_suffix (conf.py, line 2: an assignment to an attribute of that name): \
             sphinx-ultra reads conf.py without running it, so source_suffix must be a string, \
             list, tuple or dict literal; conf.py changes an attribute or item of that name, \
             which a -D source_suffix=... override does not replace, so edit conf.py\n",
            "{extra:?}"
        );
    }
}

/// Decision 13, crash input 5: `DocInfo` (340) words its warning about a
/// bibliographic field that is not one paragraph from the body's children
/// other than system messages, and `content[0]` of a body holding only
/// messages raises `IndexError`.
#[test]
fn bibliographic_field_of_messages_exits_two() {
    assert_eq!(
        crash_stream(
            "t17a2-crash-docinfo",
            &[("index.rst", ":Author: .. bogus::\n\nText.\n")],
            &[],
            &[],
        ),
        format!(
            "<SRCDIR>/index.rst:1: ERROR: Unknown directive type \"bogus\".\n\n.. bogus:: \
             [docutils]\n{}",
            crash_report(
                None,
                "IndexError: list index out of range",
                Some("<SRCDIR>/index.rst:1")
            )
        )
    );
}

/// Decision 13, crash input 6: with `numfig` on, `MathDomain.resolve_xref`
/// reads an equation's number from `env.toc_fignumbers[docname]
/// ['displaymath']`, which a numbered document whose figures the toctree
/// numbered but which holds no numbered equation lacks (`KeyError`): here
/// the equation's block went with a list-table its parse rejected, while
/// its label stayed registered. Probed on Sphinx 9.1.0.
#[test]
fn numfig_without_displaymath_numbers_exits_two() {
    let list_table = ".. list-table::\n\n   * - .. math:: x\n          :label: e1\n   \
                      * - text\n     - more\n\n";
    let index = format!(
        "Index\n=====\n\n.. figure:: pic.png\n\n   Caption.\n\n{list_table}See :eq:`e1`.\n"
    );
    assert_eq!(
        crash_stream(
            "t17a2-crash-displaymath",
            &[
                ("conf.py", "project = 'Temp'\nnumfig = True\n"),
                ("index.rst", index.as_str()),
            ],
            &[],
            &[],
        ),
        format!(
            "<SRCDIR>/index.rst:8: ERROR: Error parsing content block for the \"list-table\" \
             directive: uniform two-level bullet list expected, but row 2 does not contain the \
             same number of items as row 1 (2 vs 1).\n\n{}[docutils]\n\
             <SRCDIR>/index.rst:4: WARNING: image file not readable: pic.png \
             [image.not_readable]\n{}",
            list_table.trim_end().to_string() + " ",
            crash_report(
                None,
                "KeyError: 'displaymath'",
                Some("<SRCDIR>/index.rst:15")
            )
        )
    );
}

/// Decision 13, crash input 7: the `index` directive hands each entry to
/// `process_index_entry`, which raises `ValueError` for an entry type it
/// no longer supports, as for the role (`index_role_removed_entry_type_exits_two`),
/// at parse time: nothing the document holds after it prints.
#[test]
fn index_directive_removed_entry_type_exits_two() {
    assert_eq!(
        crash_stream(
            "t17a2-crash-index-directive",
            &[(
                "index.rst",
                "Title\n=====\n\n.. index::\n   single: ok\n   module: os\n\nText :nope:`x`.\n",
            )],
            &[],
            &[],
        ),
        crash_report(
            None,
            "ValueError: 'module' is no longer supported for index entries (from entry 'module: \
             os'). Use 'pair: module; os' instead.",
            Some("<SRCDIR>/index.rst:4")
        )
    );
}

/// Decision 13, crash input 8: a new-style format that Python's
/// `str.format` cannot parse (`ValueError`) or fill (`IndexError` for a
/// positional field) in `math_eqref_format`, in `numfig_format` or in an
/// explicit `:numref:` title (`a_crash_at_resolve_time_prints_the_read_records_first`):
/// `MathDomain` catches only `KeyError` and `StandardDomain` `KeyError`
/// and `TypeError`, so Sphinx 9.1.0 crashes where the reference is
/// resolved. A doubled brace is a literal one, so `{{x}` ends on a single
/// `}`. The rest of a field is looked up on the string its keyword gives
/// (`a_format_field_indexes_a_string_as_python_does`): an empty attribute
/// or anything but `.` or `[` after a `]` is a `ValueError`, an index past
/// the string's end an `IndexError`, an attribute `str` lacks an
/// `AttributeError` (with the suggestion Python's traceback adds), and a
/// name in brackets a `TypeError`, which `MathDomain` does not catch.
/// Python reads a decimal digit of any script as a digit, in a positional
/// field and in an index alike. Probed on Sphinx 9.1.0.
#[test]
fn invalid_new_style_format_exits_two() {
    let equation = "Index\n=====\n\n.. math:: x\n   :label: e1\n\nSee :eq:`e1`.\n";
    let any_equation = equation.replace(":eq:", ":any:");
    let math_numref = equation.replace(":eq:", ":math:numref:");
    let table = "Index\n=====\n\n.. _tbl:\n\n.. table:: Cap\n\n   ===  ===\n   a    b\n   \
                 ===  ===\n\nSee :numref:`tbl`.\n";
    let titled = table.replace(":numref:`tbl`", ":numref:`Tab {name[3]} {number} <tbl>`");
    // A decimal digit of any script is a digit (ARABIC-INDIC DIGIT THREE,
    // twenty ARABIC-INDIC DIGIT NINEs).
    let nines = "\u{669}".repeat(20);
    let eqref_many_digits = format!("math_eqref_format = 'Eq {{number[{nines}]}}'\n");
    let titled_many_digits = table.replace(
        ":numref:`tbl`",
        &format!(":numref:`Tab {{name[{nines}]}} {{number}} <tbl>`"),
    );
    let titled_positional =
        table.replace(":numref:`tbl`", ":numref:`Tab {\u{663}} {number} <tbl>`");
    for (test, conf, index, exception, line) in [
        (
            "t17a2-crash-eqref-positional",
            "math_eqref_format = 'Eq {0}'\n",
            equation,
            "IndexError: Replacement index 0 out of range for positional args tuple",
            7,
        ),
        (
            "t17a2-crash-eqref-single-close",
            "math_eqref_format = 'Eq }'\n",
            equation,
            "ValueError: Single '}' encountered in format string",
            7,
        ),
        (
            "t17a2-crash-eqref-doubled-open",
            "math_eqref_format = '{{x} {number}'\n",
            equation,
            "ValueError: Single '}' encountered in format string",
            7,
        ),
        (
            "t17a2-crash-numfig-format-unbalanced",
            "numfig = True\nnumfig_format = {'table': 'Table {number'}\n",
            table,
            "ValueError: expected '}' before end of string",
            12,
        ),
        // `MathDomain.resolve_any_xref` is the domain's `resolve_xref`, and
        // `:math:numref:` is the domain's other role.
        (
            "t17a2-crash-eqref-any",
            "math_eqref_format = 'Eq {0}'\n",
            any_equation.as_str(),
            "IndexError: Replacement index 0 out of range for positional args tuple",
            7,
        ),
        (
            "t17a2-crash-eqref-math-numref",
            "math_eqref_format = 'Eq }'\n",
            math_numref.as_str(),
            "ValueError: Single '}' encountered in format string",
            7,
        ),
        (
            "t17a2-crash-eqref-empty-attribute",
            "math_eqref_format = 'Eq {number.}'\n",
            equation,
            "ValueError: Empty attribute in format string",
            7,
        ),
        (
            "t17a2-crash-eqref-after-index",
            "math_eqref_format = 'Eq {number[0]x}'\n",
            equation,
            "ValueError: Only '.' or '[' may follow ']' in format field specifier",
            7,
        ),
        (
            "t17a2-crash-eqref-index-range",
            "math_eqref_format = 'Eq {number[5]}'\n",
            equation,
            "IndexError: string index out of range",
            7,
        ),
        (
            "t17a2-crash-eqref-attribute",
            "math_eqref_format = 'Eq {number.uper}'\n",
            equation,
            "AttributeError: 'str' object has no attribute 'uper'. Did you mean: 'upper'?",
            7,
        ),
        (
            "t17a2-crash-eqref-string-index",
            "math_eqref_format = 'Eq {number[x]}'\n",
            any_equation.as_str(),
            "TypeError: string indices must be integers, not 'str'",
            7,
        ),
        (
            "t17a2-crash-numfig-format-empty-attribute",
            "numfig = True\nnumfig_format = {'table': 'Table {number.}'}\n",
            table,
            "ValueError: Empty attribute in format string",
            12,
        ),
        (
            "t17a2-crash-numref-title-index-range",
            "numfig = True\n",
            titled.as_str(),
            "IndexError: string index out of range",
            12,
        ),
        (
            "t17a2-crash-eqref-arabic-positional",
            "math_eqref_format = 'Eq {\u{663}}'\n",
            equation,
            "IndexError: Replacement index 3 out of range for positional args tuple",
            7,
        ),
        (
            "t17a2-crash-eqref-many-digits",
            eqref_many_digits.as_str(),
            equation,
            "ValueError: Too many decimal digits in format string",
            7,
        ),
        (
            "t17a2-crash-numref-title-many-digits",
            "numfig = True\n",
            titled_many_digits.as_str(),
            "ValueError: Too many decimal digits in format string",
            12,
        ),
        (
            "t17a2-crash-numref-title-arabic-positional",
            "numfig = True\n",
            titled_positional.as_str(),
            "IndexError: Replacement index 3 out of range for positional args tuple",
            12,
        ),
    ] {
        let conf = format!("project = 'Temp'\n{conf}");
        assert_eq!(
            crash_stream(
                test,
                &[("conf.py", conf.as_str()), ("index.rst", index)],
                &[],
                &[],
            ),
            crash_report(None, exception, Some(&format!("<SRCDIR>/index.rst:{line}"))),
            "{test}"
        );
    }
}

/// `str.format` looks up the rest of a field on the string its keyword
/// gives (CPython's `FieldNameIterator`): an index of digits is that
/// string's character, so `Eq {number[0]}` and `Tab {name[0]}{number[0]}`
/// fill without a record, as do their digits of another script (here
/// ARABIC-INDIC DIGIT ZERO and ONE), which Python reads as decimal digits;
/// a name in brackets is a `TypeError`, which `_resolve_numref_xref`
/// catches and warns about without the exception (`invalid numfig_format:
/// <title>`), where `MathDomain` crashes
/// (`invalid_new_style_format_exits_two`). Sphinx 9.1.0's streams, probed
/// on each project.
#[test]
fn a_format_field_indexes_a_string_as_python_does() {
    let equation = "Index\n=====\n\n.. math:: x\n   :label: e1\n\nSee :eq:`e1`.\n";
    let titled = |title: &str| {
        format!(
            "Index\n=====\n\n.. _tbl:\n\n.. table:: Cap\n\n   ===  ===\n   a    b\n   ===  \
             ===\n\nSee :numref:`{title} <tbl>`.\n"
        )
    };
    for (test, conf, index, expected) in [
        (
            "t17a2-eqref-index",
            "math_eqref_format = 'Eq {number[0]}'\n",
            equation.to_string(),
            "",
        ),
        (
            "t17a2-numref-title-index",
            "numfig = True\n",
            titled("Tab {name[0]}{number[0]}"),
            "",
        ),
        (
            "t17a2-numref-title-string-index",
            "numfig = True\n",
            titled("Tab {name[x]} {number}"),
            "<SRCDIR>/index.rst:12: WARNING: invalid numfig_format: Tab {name[x]} {number}\n",
        ),
        (
            "t17a2-eqref-arabic-index",
            "math_eqref_format = 'Eq {number[\u{660}]}'\n",
            equation.to_string(),
            "",
        ),
        (
            "t17a2-numref-title-arabic-index",
            "numfig = True\n",
            titled("Tab {name[\u{661}]}{number[\u{660}]}"),
            "",
        ),
    ] {
        let conf = format!("project = 'Temp'\n{conf}");
        let src = temp_source(test, &[("conf.py", conf.as_str()), ("index.rst", &index)]);
        let (result, written) = warning_stream(&src, &out_dir(test), &[]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(written, expected, "{test}");
    }
}

/// Decision 13, crash input 9, the HTML oracle's reference crash
/// `docutils-0500`: a figure whose `:figname:` registered the name before
/// Sphinx's `Figure` gives it `:name:` and registers its names again, so
/// `set_duplicate_name_id` finds the figure's own name taken by the figure
/// and `dupname` removes it from the figure twice (`ValueError`), before
/// any message is made. The build's stream opens with Sphinx's own, which
/// the oracle recorded with its exit status.
#[test]
fn figure_name_after_figname_exits_two() {
    let input = fixture("html_oracle/core/inputs/docutils_snippets/docutils-0500");
    let files: Vec<(String, String)> = ["conf.py", "index.rst"]
        .into_iter()
        .map(|name| {
            (
                name.to_string(),
                std::fs::read_to_string(input.join(name)).unwrap(),
            )
        })
        .collect();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    let index: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(fixture("html_oracle/core/index.json")).unwrap(),
    )
    .unwrap();
    let case = index["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["case_id"] == "docutils-0500")
        .expect("the oracle records docutils-0500");
    assert_eq!(case["status"], "reference-crash");
    assert_eq!(case["exit_code"], 2);
    let written = crash_stream("t17a2-crash-figname", &files, &[], &[]);
    assert_eq!(
        written,
        crash_report(
            None,
            "ValueError: list.remove(x): x not in list",
            Some("<SRCDIR>/index.rst:1")
        )
    );
    assert!(
        written.starts_with(case["warnings"].as_str().unwrap()),
        "{written:?} opens with the oracle's stream"
    );
}

/// Decision 13, crash input 9's variant: a figure whose `:name:` is its
/// `:figname:` carries the name twice when Sphinx's `Figure` registers
/// its names again. docutils' `dupname` removes one occurrence per call,
/// so the first duplicate's `dupname`s of the figure as the new node and
/// as the old one both succeed and its `Duplicate explicit target name`
/// warning is logged; the second duplicate's `dupname` finds the name
/// gone and raises `ValueError`. So the build prints that warning, after
/// the document's records before it and before the report; the earlier
/// implicit target a section title made does not change it. Probed on
/// Sphinx 9.1.0.
#[test]
fn figure_named_as_its_figname_exits_two() {
    let figure = ".. figure:: pic.png\n   :figname: x\n   :name: x\n\n   Caption.\n";
    let duplicate = |line: u32| {
        format!(
            "<SRCDIR>/index.rst:{line}: WARNING: Duplicate explicit target name: \"x\". \
             [docutils]\n"
        )
    };
    let crash = |line: u32| {
        crash_report(
            None,
            "ValueError: list.remove(x): x not in list",
            Some(&format!("<SRCDIR>/index.rst:{line}")),
        )
    };
    for (test, index, expected) in [
        (
            "t17a2-crash-figname-twice",
            figure.to_string(),
            format!("{}{}", duplicate(1), crash(1)),
        ),
        (
            "t17a2-crash-figname-twice-later",
            format!("Title\n=====\n\nText :nope:`a`.\n\n{figure}\nLater :nope:`b`.\n"),
            format!(
                "<SRCDIR>/index.rst:4: ERROR: Unknown interpreted text role \"nope\". \
                 [docutils]\n{}{}",
                duplicate(6),
                crash(6)
            ),
        ),
        (
            "t17a2-crash-figname-twice-section",
            format!("x\n=\n\nText.\n\n{figure}"),
            format!("{}{}", duplicate(6), crash(6)),
        ),
    ] {
        assert_eq!(
            crash_stream(test, &[("index.rst", index.as_str())], &[], &[]),
            expected,
            "{test}"
        );
    }
}

/// The project of the Task 17a3 math pins: one numbered equation and one
/// reference to it, at line 7.
const EQUATION: &str = "Index\n=====\n\n.. math:: x^2\n   :label: e1\n\nSee :eq:`e1`.\n";

/// The project of the Task 17a3 numref pins: one numbered table, labelled
/// `tbl`, and one reference to it, at line 12, written as `reference`.
fn numbered_table(reference: &str) -> String {
    format!(
        "Index\n=====\n\n.. _tbl:\n\n.. table:: Cap\n\n   ===  ===\n   a    b\n   ===  ===\n\n\
         See {reference}.\n"
    )
}

/// `MathDomain.resolve_xref` formats `math_eqref_format` with Python's
/// `str.format`, which renders a format spec (`str.__format__`) and a
/// conversion (`repr()`) before it: `Eq{number:x>4}` gives `Eqxxx1` and
/// `Eq{number!r}` gives `Eq'1'`, with no record. Sphinx 9.1.0's pages,
/// probed; here the text is read from the search index (the pages are
/// 5b's), whose terms hold `eqxxx1` and `eq` only when the format renders,
/// not `(1)`.
#[test]
fn math_eqref_format_renders_a_format_spec_and_a_conversion() {
    for (test, eqref_format, term) in [
        ("t17a3-eqref-spec", "Eq{number:x>4}", "eqxxx1"),
        ("t17a3-eqref-conversion", "Eq{number!r}", "eq"),
    ] {
        let conf = format!("project = 'Temp'\nmath_eqref_format = '{eqref_format}'\n");
        let src = temp_source(test, &[("conf.py", conf.as_str()), ("index.rst", EQUATION)]);
        let out = out_dir(test);
        let (result, written) = warning_stream(&src, &out, &[]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(written, "", "{test}");
        let terms = search_value(&out)["terms"].clone();
        assert!(
            terms.get(term).is_some(),
            "{test}: no term {term} in {terms}"
        );
    }
}

/// Decision 13: `str.format` raises `ValueError` for a format spec a
/// `str` does not take (`Unknown format code 'd'`) and for a conversion
/// other than `s`, `r` and `a`, which `MathDomain.resolve_xref` does not
/// catch: Sphinx 9.1.0 crashes where the reference is resolved. Probed.
#[test]
fn math_eqref_format_invalid_spec_or_conversion_exits_two() {
    for (test, eqref_format, exception) in [
        (
            "t17a3-crash-eqref-spec",
            "Eq {number:d}",
            "ValueError: Unknown format code 'd' for object of type 'str'",
        ),
        (
            "t17a3-crash-eqref-conversion",
            "Eq {number!z}",
            "ValueError: Unknown conversion specifier z",
        ),
    ] {
        let conf = format!("project = 'Temp'\nmath_eqref_format = '{eqref_format}'\n");
        assert_eq!(
            crash_stream(
                test,
                &[("conf.py", conf.as_str()), ("index.rst", EQUATION)],
                &[],
                &[],
            ),
            crash_report(None, exception, Some("<SRCDIR>/index.rst:7")),
            "{test}"
        );
    }
}

/// Decision 13: a `numfig_format` entry, or an explicit `:numref:` title,
/// that holds neither `{name}` nor `number` is applied with `%`
/// (`title % fignum`), and `_resolve_numref_xref` catches `KeyError` and
/// `TypeError` only. A format that ends in its `%` is `ValueError:
/// incomplete format`, and a conversion character `%` does not know is
/// `ValueError: unsupported format character`, after the argument is
/// taken: Sphinx 9.1.0 crashes where the reference is resolved. Probed.
#[test]
fn old_style_numfig_format_value_error_exits_two() {
    let plain = numbered_table(":numref:`tbl`");
    let titled = numbered_table(":numref:`Tab %z <tbl>`");
    for (test, conf, index, exception) in [
        (
            "t17a3-crash-numfig-format-incomplete",
            "numfig = True\nnumfig_format = {'table': 'Table %'}\n",
            plain.as_str(),
            "ValueError: incomplete format",
        ),
        (
            "t17a3-crash-numref-title-unsupported",
            "numfig = True\n",
            titled.as_str(),
            "ValueError: unsupported format character 'z' (0x7a) at index 5",
        ),
    ] {
        let conf = format!("project = 'Temp'\n{conf}");
        assert_eq!(
            crash_stream(
                test,
                &[("conf.py", conf.as_str()), ("index.rst", index)],
                &[],
                &[],
            ),
            crash_report(None, exception, Some("<SRCDIR>/index.rst:12")),
            "{test}"
        );
    }
}

/// `title % fignum` renders `%r` as `repr()` of the number, so an explicit
/// `:numref:` title `Tab%r` gives `Tab'1'` with no record, where a title
/// with no conversion is `TypeError: not all arguments converted`, which
/// `_resolve_numref_xref` catches: `invalid numfig_format: <title>`, and the
/// content node stays (its text `Tab%r` would index the term `r`). Sphinx
/// 9.1.0's streams and pages, probed.
#[test]
fn old_style_numref_titles_render_or_warn_as_python_formats_them() {
    for (test, title, expected) in [
        ("t17a3-numref-title-repr", "Tab%r", ""),
        (
            "t17a3-numref-title-no-conversion",
            "Figure 1",
            "<SRCDIR>/index.rst:12: WARNING: invalid numfig_format: Figure 1\n",
        ),
    ] {
        let index = numbered_table(&format!(":numref:`{title} <tbl>`"));
        let src = temp_source(
            test,
            &[
                ("conf.py", "project = 'Temp'\nnumfig = True\n"),
                ("index.rst", index.as_str()),
            ],
        );
        let out = out_dir(test);
        let (result, written) = warning_stream(&src, &out, &[]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(written, expected, "{test}");
        if expected.is_empty() {
            let terms = search_value(&out)["terms"].clone();
            assert!(terms.get("r").is_none(), "{test}: the title rendered");
        }
    }
}

/// Decision 13: `Manpage.run` builds its link with
/// `manpages_url.format_map(info)`, whose `section` is `None` for a page the
/// target names no section of (`ls.`). `None` takes no format spec
/// (`TypeError: unsupported format string passed to NoneType.__format__`),
/// which nothing catches: Sphinx 9.1.0 crashes at parse time. Probed.
#[test]
fn manpages_url_spec_on_a_missing_section_exits_two() {
    assert_crash_exits_two(
        "t17a3-crash-manpages-url-none-spec",
        &[
            (
                "conf.py",
                "manpages_url = 'https://man.example/{page}.{section:>3}'\n",
            ),
            ("index.rst", "Title\n=====\n\nSee :manpage:`ls.`.\n"),
        ],
        None,
        "TypeError: unsupported format string passed to NoneType.__format__",
        "<SRCDIR>/index.rst:4",
    );
}

/// `manpages_url.format_map(info)` renders a format spec on a `str` and a
/// conversion of the `None` section as Python does
/// (`https://man.example/ls____.'1'` and `https://man.example/ls____.None`,
/// pinned in the role's tree by `manpage_matches_sphinx`), with no record.
/// Probed on Sphinx 9.1.0.
#[test]
fn manpages_url_with_a_valid_spec_renders() {
    let test = "t17a3-manpages-url-spec";
    let src = temp_source(
        test,
        &[
            (
                "conf.py",
                "manpages_url = 'https://man.example/{page:_<6}.{section!r}'\n",
            ),
            (
                "index.rst",
                "Title\n=====\n\nSee :manpage:`ls(1)` and :manpage:`ls.`.\n",
            ),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(written, "");
}

/// Decision 13: Python formats the value of an attribute a string has
/// (`{page.upper}`, a bound method whose text names its address, which
/// sphinx-ultra does not model) and reads on, so a later field raises what
/// it raises: in `manpages_url`, a `KeyError` for a key `info` lacks and
/// the `ValueError` of a positional field, at parse time; in
/// `math_eqref_format`, a format spec a `str` does not take, at resolve
/// time. Sphinx 9.1.0 crashes on each. Probed.
#[test]
fn a_field_after_an_attribute_value_exits_two() {
    for (test, url, exception) in [
        (
            "t17a3-crash-manpages-url-after-attribute-key",
            "https://m/{page.upper}/{nope}",
            "KeyError: 'nope'",
        ),
        (
            "t17a3-crash-manpages-url-after-attribute-positional",
            "https://m/{page.upper}/{0}",
            "ValueError: Format string contains positional fields",
        ),
    ] {
        let conf = format!("manpages_url = '{url}'\n");
        assert_crash_exits_two(
            test,
            &[
                ("conf.py", conf.as_str()),
                ("index.rst", "Title\n=====\n\nSee :manpage:`ls(1)`.\n"),
            ],
            None,
            exception,
            "<SRCDIR>/index.rst:4",
        );
    }
    let test = "t17a3-crash-eqref-after-attribute";
    assert_eq!(
        crash_stream(
            test,
            &[
                (
                    "conf.py",
                    "project = 'Temp'\nmath_eqref_format = 'Eq {number.upper} {number:d}'\n",
                ),
                ("index.rst", EQUATION),
            ],
            &[],
            &[],
        ),
        crash_report(
            None,
            "ValueError: Unknown format code 'd' for object of type 'str'",
            Some("<SRCDIR>/index.rst:7")
        ),
        "{test}"
    );
}

/// Decision 13: after `!r` the value of an attribute a string has
/// (`{number.upper!r}`, whose text sphinx-ultra does not model) is a
/// `str`, so Python checks its format spec as `str.__format__` does,
/// whatever the text, and reads on. In `math_eqref_format`, a spec a `str`
/// does not take crashes Sphinx 9.1.0 where the reference is resolved, and
/// a later field that names no argument is the `KeyError` it warns about.
/// Probed.
#[test]
fn math_eqref_format_checks_a_spec_after_a_converted_attribute_value() {
    let test = "t17a3-crash-eqref-converted-attribute-spec";
    assert_eq!(
        crash_stream(
            test,
            &[
                (
                    "conf.py",
                    "project = 'Temp'\nmath_eqref_format = '{number.upper!r:d}'\n",
                ),
                ("index.rst", EQUATION),
            ],
            &[],
            &[],
        ),
        crash_report(
            None,
            "ValueError: Unknown format code 'd' for object of type 'str'",
            Some("<SRCDIR>/index.rst:7")
        ),
        "{test}"
    );
    let test = "t17a3-eqref-converted-attribute-then-key";
    let src = temp_source(
        test,
        &[
            (
                "conf.py",
                "project = 'Temp'\nmath_eqref_format = '{number.upper!r:>3} {nope}'\n",
            ),
            ("index.rst", EQUATION),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    assert!(result.status.success(), "{test}: {}", stderr_of(&result));
    assert_eq!(
        written, "<SRCDIR>/index.rst:7: WARNING: Invalid math_eqref_format: KeyError('nope')\n",
        "{test}"
    );
}

/// docutils reads a `unicode` directive's character code with
/// `chr(int(code))`, or `chr(int(value, 16))` for a hexadecimal one, and
/// CPython 3.12's `chr` takes a C `int`: up to `2**31 - 1` a code past
/// 0x10FFFF is `ValueError: chr() arg not in range(0x110000)`, and past it
/// `OverflowError: Python int too large to convert to C int`, which
/// `unicode_code` words as its own `ValueError`, `code too large (...)`.
/// `csv-table`'s `:delim:` reads a code the same way. Sphinx 9.1.0's
/// stream, probed.
#[test]
fn character_codes_past_chr_range_read_as_python_words_them() {
    let test = "t17a3-unicode-code-chr-bounds";
    let index = "Title\n=====\n\n\
                 .. |c| unicode:: 2147483647\n.. |d| unicode:: 2147483648\n\
                 .. |e| unicode:: U+7FFFFFFF\n.. |f| unicode:: U+80000000\n\n\
                 .. csv-table::\n   :delim: 2147483648\n\n   a, b\n";
    let not_in_range = "ValueError: chr() arg not in range(0x110000)";
    let too_large = "code too large (Python int too large to convert to C int)";
    let src = temp_source(test, &[("index.rst", index)]);
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(
        written,
        format!(
            "<SRCDIR>/index.rst:4: ERROR: Invalid character code: 2147483647\n\
             {not_in_range} [docutils]\n\
             <SRCDIR>/index.rst:4: WARNING: Substitution definition \"c\" empty or invalid.\n\n\
             .. |c| unicode:: 2147483647 [docutils]\n\
             <SRCDIR>/index.rst:5: ERROR: Invalid character code: 2147483648\n\
             ValueError: {too_large} [docutils]\n\
             <SRCDIR>/index.rst:5: WARNING: Substitution definition \"d\" empty or invalid.\n\n\
             .. |d| unicode:: 2147483648 [docutils]\n\
             <SRCDIR>/index.rst:6: ERROR: Invalid character code: U+7FFFFFFF\n\
             {not_in_range} [docutils]\n\
             <SRCDIR>/index.rst:6: WARNING: Substitution definition \"e\" empty or invalid.\n\n\
             .. |e| unicode:: U+7FFFFFFF [docutils]\n\
             <SRCDIR>/index.rst:7: ERROR: Invalid character code: U+80000000\n\
             ValueError: {too_large} [docutils]\n\
             <SRCDIR>/index.rst:7: WARNING: Substitution definition \"f\" empty or invalid.\n\n\
             .. |f| unicode:: U+80000000 [docutils]\n\
             <SRCDIR>/index.rst:9: ERROR: Error in \"csv-table\" directive:\n\
             invalid option value: (option: \"delim\"; value: '2147483648')\n\
             {too_large}.\n\n\
             .. csv-table::\n   :delim: 2147483648\n\n   a, b [docutils]\n"
        )
    );
}

/// Sphinx's `CSVTable` patch reads a csv-table `:file:` that starts with
/// `/` (or, on Windows, `\`) from the source directory, rewritten relative
/// to the document's directory, unless that absolute path exists
/// (`SP/sphinx/directives/patches.py:58-81`). Each table's cell is read, so
/// its inline warning is printed. Sphinx 9.1.0's stream, probed (scratch
/// t19b3/spec_e2e_rooted.json, p_e2e_rooted.out).
#[test]
fn csv_table_reads_a_rooted_file_from_the_source_directory() {
    let test = "t19b3-csv-rooted-file";
    let windows_table = if cfg!(windows) {
        "\n.. csv-table:: Backslash\n   :file: \\sub\\deep.csv\n"
    } else {
        ""
    };
    let page = format!(
        "Page\n====\n\n.. csv-table:: Up\n   :file: /data.csv\n\n\
         .. csv-table:: Here\n   :file: /sub/deep.csv\n{windows_table}"
    );
    let src = temp_source(
        test,
        &[
            (
                "index.rst",
                "Title\n=====\n\n.. toctree::\n\n   sub/page\n\n\
                 .. csv-table:: Root\n   :file: /data.csv\n",
            ),
            ("data.csv", "a, *b\n"),
            ("sub/page.rst", &page),
            ("sub/deep.csv", "c, *d\n"),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    let page_path = format!("<SRCDIR>/sub{}page.rst", std::path::MAIN_SEPARATOR);
    let emphasis = "WARNING: Inline emphasis start-string without end-string. [docutils]";
    let mut expected = format!(
        "<SRCDIR>/index.rst:11: {emphasis}\n{page_path}:7: {emphasis}\n{page_path}:10: {emphasis}\n"
    );
    if cfg!(windows) {
        expected.push_str(&format!("{page_path}:13: {emphasis}\n"));
    }
    assert_eq!(written, expected);
}

/// When a csv-table's `/`-led `:file:` exists as an absolute path, Sphinx
/// reads it as given and warns at the document and the directive's line
/// (`SP/sphinx/directives/patches.py:65-73`). A Windows absolute path
/// starts with its drive, which the patch does not see: it is read as
/// docutils reads it, with no warning. Sphinx 9.1.0's stream, probed
/// (scratch t19b3/spec_e2e_absolute.json, p_e2e_absolute.out).
#[test]
fn csv_table_warns_on_an_existing_absolute_file() {
    let test = "t19b3-csv-absolute-file";
    let src = temp_source(test, &[("data.csv", "a, *b\n")]);
    let absolute = src.join("data.csv");
    let index = format!(
        "Title\n=====\n\n.. csv-table:: Abs\n   :file: {}\n",
        absolute.display()
    );
    std::fs::write(src.join("index.rst"), index).unwrap();
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    let patch_warning = if cfg!(windows) {
        ""
    } else {
        "<SRCDIR>/index.rst:4: WARNING: \":file:\" option for csv-table directive now \
         recognizes an absolute path as a relative path from source directory. Please update \
         your document.\n"
    };
    assert_eq!(
        written,
        format!(
            "{patch_warning}<SRCDIR>/index.rst:7: WARNING: Inline emphasis start-string without \
             end-string. [docutils]\n"
        )
    );
}

/// The patch warning's line is Sphinx's `self.lineno`, the
/// `abs_line_number()` that counts rst_prolog's lines and the lines an
/// include inserts. Sphinx 9.1.0's stream, probed (scratch
/// t19b3/fix1/spec_e2e_abs_prolog.json, p_e2e_abs_prolog.out).
#[test]
fn csv_table_absolute_file_warning_counts_prolog_and_included_lines() {
    let test = "t19b3-csv-absolute-file-prolog";
    let src = temp_source(
        test,
        &[
            ("data.csv", "a, b\n"),
            (
                "conf.py",
                "project = 'Temp'\nrst_prolog = 'One.\\n\\nTwo.\\n'\n\
                 exclude_patterns = ['inc.rst']\n",
            ),
        ],
    );
    let absolute = src.join("data.csv");
    let absolute = absolute.display();
    std::fs::write(
        src.join("index.rst"),
        format!(
            "Title\n=====\n\n.. csv-table:: Abs\n   :file: {absolute}\n\n\
             .. include:: inc.rst\n\n.. csv-table:: After\n   :file: {absolute}\n"
        ),
    )
    .unwrap();
    std::fs::write(
        src.join("inc.rst"),
        format!("Inc.\n\n.. csv-table:: Inside\n   :file: {absolute}\n"),
    )
    .unwrap();
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    let expected = if cfg!(windows) {
        String::new()
    } else {
        [8, 16, 21]
            .iter()
            .map(|line| {
                format!(
                    "<SRCDIR>/index.rst:{line}: WARNING: \":file:\" option for csv-table \
                     directive now recognizes an absolute path as a relative path from source \
                     directory. Please update your document.\n"
                )
            })
            .collect()
    };
    assert_eq!(written, expected);
}

/// docutils reads a csv-table `:file:` with `splitlines()`, so `\r\n`, a
/// lone `\r` and `\f` end CSV lines and a quoted field before one is not
/// followed by a stray `\r` the strict dialect rejects. Each table builds;
/// the `*` cells show each row read. Sphinx 9.1.0's stream, probed
/// (scratch t19b3/fix1/spec_csv_crlf.json, p_csv_crlf.native.out).
#[test]
fn csv_table_file_reads_python_line_ends() {
    let test = "t19b3-csv-crlf-file";
    let src = temp_source(
        test,
        &[
            (
                "index.rst",
                "Title\n=====\n\n.. csv-table:: CRLF\n   :file: crlf.csv\n\n\
                 .. csv-table:: CR\n   :file: cr.csv\n\n\
                 .. csv-table:: FF\n   :file: ff.csv\n\n\
                 .. csv-table:: Span\n   :file: span.csv\n\n\
                 .. csv-table:: Plain\n   :file: plain.csv\n",
            ),
            ("crlf.csv", "a,\"*b\"\r\nc,\"d\"\r\n"),
            ("cr.csv", "a,\"*b\"\rc,\"d\"\r"),
            ("ff.csv", "a,\"*b\"\x0cc,\"*d\"\n"),
            ("span.csv", "\"*a\r\nb\",c\r\nx,\"*y\"\r\n"),
            ("plain.csv", "a, *b\r\nc, *d\r\n"),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    let expected: String = [7, 10, 13, 13, 16, 16, 19, 19]
        .iter()
        .map(|line| {
            format!(
                "<SRCDIR>/index.rst:{line}: WARNING: Inline emphasis start-string without \
                 end-string. [docutils]\n"
            )
        })
        .collect();
    assert_eq!(written, expected);
}

/// A message in a cell of a `:file:` csv-table stands at the line the
/// directive's `content_offset` counts in the top-level input: under a
/// three-line `rst_prolog` it is past the input's end, so it keeps the
/// document and the absolute line (11, not 7); after an include likewise
/// (20, not 11); with only an `rst_epilog` and the table at the end it is
/// the epilog's first line. Sphinx 9.1.0's streams, probed (scratch
/// tfinal/fix1/item1/fw1_csv_file_cells_{prolog,after_include,epilog_only}.out).
#[test]
fn csv_table_file_cell_messages_stand_at_the_absolute_line() {
    type Row<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], &'a str);
    let rows: [Row; 3] = [
        (
            "tfinal-csv-cells-prolog",
            "project = 'p'\nrst_prolog = 'One.\\n\\nTwo.\\n'\n",
            &[(
                "index.rst",
                "Title\n=====\n\n.. csv-table:: Rel\n   :file: rel.csv\n",
            )],
            "<SRCDIR>/index.rst:11:",
        ),
        (
            "tfinal-csv-cells-include",
            "project = 'p'\nexclude_patterns = ['inc.rst']\n",
            &[
                (
                    "index.rst",
                    "Title\n=====\n\nPara.\n\n.. include:: inc.rst\n\n\
                     .. csv-table:: After\n   :file: rel.csv\n",
                ),
                ("inc.rst", "Inc.\n\nMore.\n\nMore.\n"),
            ],
            "<SRCDIR>/index.rst:20:",
        ),
        (
            "tfinal-csv-cells-epilog",
            "project = 'p'\nrst_epilog = 'End.\\n'\n",
            &[(
                "index.rst",
                "Title\n=====\n\n.. csv-table:: Rel\n   :file: rel.csv\n",
            )],
            "<rst_epilogue>:1:",
        ),
    ];
    for (test, conf, files, location) in rows {
        let mut all = vec![("conf.py", conf), ("rel.csv", "a, *b\n")];
        all.extend_from_slice(files);
        let src = temp_source(test, &all);
        let (result, written) = warning_stream(&src, &out_dir(test), &[]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(
            written,
            format!(
                "{location} WARNING: Inline emphasis start-string without end-string. \
                 [docutils]\n"
            ),
            "{test}"
        );
    }
}

/// A `.. rst-class::` first in a figure's content stays in the figure as
/// docutils passes a `pending` through (`images.py:167`), so the caption,
/// the legend and the label stand: Sphinx 9.1.0 builds with an empty
/// stream and resolves `:ref:` to the figure (scratch
/// tfinal/fix1/item9/fig_class_ref.out).
#[test]
fn a_figure_keeps_its_caption_after_an_rst_class() {
    let test = "tfinal-fig-class-ref";
    let src = temp_source(
        test,
        &[
            ("x.png", ""),
            (
                "index.rst",
                "Doc\n===\n\n.. _f2:\n\n.. figure:: x.png\n\n   .. rst-class:: cap\n\n   \
                 Second caption.\n\n   Legend text.\n\nSee :ref:`f2`.\n",
            ),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(written, "");
}

/// `csv-table :file:` and `raw :file:` read their file with `:encoding:`:
/// Sphinx 9.1.0 builds both latin-1 files under `-W` with exit 0 and an
/// empty stream (scratch tfinal/fix1/item11/csv_latin1_W.out,
/// raw_file_latin1.out).
#[test]
fn csv_and_raw_files_read_with_their_encoding_option() {
    let test = "tfinal-file-latin1";
    let src = temp_source(
        test,
        &[(
            "index.rst",
            "T\n=\n\n.. csv-table:: Data\n   :file: data.csv\n   :encoding: latin-1\n   \
             :header-rows: 1\n\n.. raw:: html\n   :file: frag.html\n   :encoding: latin-1\n\n\
             After.\n",
        )],
    );
    std::fs::write(src.join("data.csv"), b"Name,Value\ncaf\xe9,1\n").unwrap();
    std::fs::write(src.join("frag.html"), b"<p>caf\xe9</p>\n").unwrap();
    let (result, written) = warning_stream(&src, &out_dir(test), &["-W"]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(written, "");
}

/// docutils reads `:header-rows:` with `int()`, which reads no more than
/// 4,300 digits, leading zeros among them: 4,300 zeros and a 1 is the
/// option error Python's message words, not a table of one header row.
/// Sphinx 9.1.0's stream, probed.
#[test]
fn a_directive_option_past_int_digit_limit_is_invalid() {
    let digits = format!("{}1", "0".repeat(4300));
    let index = format!("Title\n=====\n\n.. csv-table::\n   :header-rows: {digits}\n\n   a, b\n");
    let test = "t17a3-option-int-limit";
    let src = temp_source(test, &[("index.rst", index.as_str())]);
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(
        written,
        format!(
            "<SRCDIR>/index.rst:4: ERROR: Error in \"csv-table\" directive:\n\
             invalid option value: (option: \"header-rows\"; value: '{digits}')\n\
             Exceeds the limit (4300 digits) for integer string conversion: value has 4301 \
             digits; use sys.set_int_max_str_digits() to increase the limit.\n\n\
             .. csv-table::\n   :header-rows: {digits}\n\n   a, b [docutils]\n"
        )
    );
}

/// Every caller of `int()` reads Python's one: its message names a literal
/// it cannot read by its `repr()` cut to 200 characters (`%.200R`), and its
/// 4,300-digit limit holds for a `unicode` directive's character code,
/// which `code.isdigit()` lets through to `int()`, as for an option.
/// Sphinx 9.1.0's streams, probed.
#[test]
fn int_errors_read_as_python_words_them() {
    let xs = "x".repeat(250);
    let ones = "1".repeat(4301);
    for (test, index, expected) in [
        (
            "t17a3-option-int-literal",
            format!("Title\n=====\n\n.. csv-table::\n   :header-rows: {xs}\n\n   a, b\n"),
            format!(
                "<SRCDIR>/index.rst:4: ERROR: Error in \"csv-table\" directive:\n\
                 invalid option value: (option: \"header-rows\"; value: '{xs}')\n\
                 invalid literal for int() with base 10: '{}.\n\n\
                 .. csv-table::\n   :header-rows: {xs}\n\n   a, b [docutils]\n",
                "x".repeat(199)
            ),
        ),
        (
            "t17a3-unicode-code-int-limit",
            format!("Title\n=====\n\n.. |x| unicode:: {ones}\n\nText |x|.\n"),
            format!(
                "<SRCDIR>/index.rst:4: ERROR: Invalid character code: {ones}\n\
                 ValueError: Exceeds the limit (4300 digits) for integer string conversion: value \
                 has 4301 digits; use sys.set_int_max_str_digits() to increase the limit \
                 [docutils]\n\
                 <SRCDIR>/index.rst:4: WARNING: Substitution definition \"x\" empty or invalid.\n\n\
                 .. |x| unicode:: {ones} [docutils]\n\
                 <SRCDIR>/index.rst:6: ERROR: Undefined substitution referenced: \"x\". \
                 [docutils]\n"
            ),
        ),
    ] {
        let src = temp_source(test, &[("index.rst", index.as_str())]);
        let (result, written) = warning_stream(&src, &out_dir(test), &[]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(written, expected, "{test}");
    }
}

/// The `config:` hash of the `.buildinfo` the build into `out` wrote.
fn buildinfo_config_hash(out: &Path) -> String {
    std::fs::read_to_string(out.join(".buildinfo"))
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("config: "))
        .unwrap()
        .to_string()
}

/// A one-page project of `conf`, built in sphinx-build mode with `-q` and
/// `extra`: the output directory, after the build exited 0 and printed
/// nothing.
fn quiet_build(test: &str, conf: &str, extra: &[&str]) -> PathBuf {
    let src = temp_source(test, &[("conf.py", conf), ("index.rst", "Title\n=====\n")]);
    let out = out_dir(test);
    let mut args = vec![
        src.to_str().unwrap(),
        out.to_str().unwrap(),
        "-b",
        "html",
        "-q",
    ];
    args.extend_from_slice(extra);
    let result = sphinx_build(&args);
    assert!(result.status.success(), "{test}: {}", stderr_of(&result));
    assert_eq!(stderr_of(&result), "", "{test}");
    out
}

/// The first three lines of an `objects.inv`, its uncompressed header.
fn inventory_header(out: &Path) -> Vec<String> {
    let inventory = std::fs::read(out.join("objects.inv")).unwrap();
    inventory
        .split(|byte| *byte == b'\n')
        .take(3)
        .map(|line| String::from_utf8(line.to_vec()).unwrap())
        .collect()
}

/// A `conf.py` that sets nothing leaves the project Sphinx's name and no
/// version, in the inventory and in the `.buildinfo` hash. The hash is
/// Sphinx 9.1.0's (`S5b/plan5b1/probes/config_probe3.out`, "empty conf").
#[test]
fn an_empty_conf_py_is_named_as_sphinx_names_it() {
    for (test, extra) in [
        ("t10b-empty-conf", &[][..]),
        (
            "t10b-empty-conf-d",
            &["-D", "project=Project name not set"][..],
        ),
    ] {
        let out = quiet_build(test, "", extra);
        assert_eq!(
            buildinfo_config_hash(&out),
            "d7b4a57640e4c26090239007aa237f4a",
            "{test}"
        );
        assert_eq!(
            inventory_header(&out)[1..],
            ["# Project: Project name not set", "# Version: "],
            "{test}"
        );
    }
}

/// A `-D` of a value the HTML builder reads takes Sphinx's grammar and
/// reaches the `.buildinfo` hash, which is the one Sphinx 9.1.0 writes for
/// the same command line (`S5b/plan5b1/probes/config_probe3.out`).
#[test]
fn table_keys_override_as_in_sphinx() {
    let conf = "project = 'Fixture'\n";
    for (test, define, hash) in [
        (
            "t10b-d-permalinks",
            "html_permalinks=0",
            "1062e833535867f922a73c505366d6df",
        ),
        (
            "t10b-d-style",
            "html_style=mine.css",
            "2d7529f3d661323be31601c8657efa94",
        ),
        (
            "t10b-d-project-copyright",
            "project_copyright=P",
            "c36bdd3b399d66652089efd96ea62b32",
        ),
        (
            "t10b-d-domain-indices",
            "html_domain_indices=0",
            "8c9ed7290d53908725b23dce0de93a2c",
        ),
        (
            "t10b-d-mathjax3",
            "mathjax3_config.tex=1",
            "952ebd1dee37be25fa192f0573730a25",
        ),
        (
            "t10b-d-secnumber",
            "html_secnumber_suffix= - ",
            "82a25d21dce84ce3f1c6b2ac60995b7c",
        ),
    ] {
        let out = quiet_build(test, conf, &["-D", define]);
        assert_eq!(buildinfo_config_hash(&out), hash, "{define}");
    }

    // Its NOTICE is `an_unsupported_html_value_prints_one_notice_outside_the_stream`'s.
    let test = "t10b-d-opensearch";
    let src = temp_source(test, &[("conf.py", conf), ("index.rst", "Title\n=====\n")]);
    let (result, written, out) = sphinx_build_warnings(
        test,
        &src,
        &["-D", "html_use_opensearch=https://example.org"],
    );
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(written, "");
    assert_eq!(
        buildinfo_config_hash(&out),
        "0acadda62c6d2f4f946d7a0fa145cd53"
    );
}

/// A bool value the read phase follows too takes `0` and `1` from a `-D`,
/// and any other text ends the build with Sphinx 9.1.0's error and exit
/// status (`S5b/t10b/fix1/probe.after.out`).
#[test]
fn a_bool_override_of_other_text_is_sphinxs_error() {
    let files = [("conf.py", ""), ("index.rst", "Title\n=====\n")];
    for key in ["html_use_index", "add_module_names"] {
        for value in ["x", "true"] {
            let test = format!("t10b-bool-{key}-{value}");
            let src = temp_source(&test, &files);
            let define = format!("{key}={value}");
            let (result, written) = warning_stream(&src, &out_dir(&test), &["-D", &define]);
            let error = format!(
                "\nConfiguration error!\n\n    sphinx.errors.ConfigError: '{key}' must be '0' or \
                 '1', got '{value}'\n"
            );
            assert_eq!(result.status.code(), Some(2), "{define}");
            assert_eq!(stderr_of(&result), error, "{define}");
            assert_eq!(written, error, "{define}");
        }
    }
}

/// The top-level keys of a native configuration file that carry a Sphinx
/// name configure the build as `conf.py`'s do: the hash is the one Sphinx
/// 9.1.0 writes for `project = 'Native'` and `html_title = 'Native Title'`
/// (`S5b/plan5b1/probes/config_probe3.out`). A key of a native table has no
/// reader and says so once.
#[test]
fn a_native_config_file_configures_the_html_view() {
    let native = |test: &str, files: &[(&str, &str)]| {
        let src = temp_source(test, files);
        // `conf.py` would be read in the file's place.
        std::fs::remove_file(src.join("conf.py")).unwrap();
        let out = out_dir(test);
        let result = build(&src, &out, &[]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        (out, stderr_of(&result))
    };
    let index = ("index.rst", "Title\n=====\n");
    let (out, stderr) = native(
        "t10b-native-yaml",
        &[
            (
                "sphinx-ultra.yaml",
                "project: Native\nhtml_title: Native Title\noutput:\n  \
                 html_theme: sphinx_rtd_theme\n",
            ),
            index,
        ],
    );
    assert_eq!(
        buildinfo_config_hash(&out),
        "f9673168cda12cbf7753907f6bc70bce"
    );
    assert_eq!(inventory_header(&out)[1], "# Project: Native");
    let notice = "NOTICE: output.html_theme is not read by sphinx-ultra\n";
    assert_eq!(stderr.matches(notice).count(), 1, "{stderr}");
    assert_eq!(stderr.matches("NOTICE").count(), 1, "{stderr}");

    // Discovery leaves out `_static` and `_templates`, whatever a file says
    // about the settings that name them.
    for (test, config) in [
        ("t10b-native-static", None),
        (
            "t10b-native-static-unset",
            Some("html_static_path: []\ntemplates_path: []\n"),
        ),
    ] {
        let page = |dir: &str| Path::new(dir).join("page.rst").display().to_string();
        let (asset, template) = (page("_static"), page("_templates"));
        let mut files = vec![
            index,
            (asset.as_str(), "Static\n======\n"),
            (template.as_str(), "Template\n========\n"),
        ];
        files.extend(config.map(|text| ("sphinx-ultra.yaml", text)));
        let (out, _) = native(test, &files);
        assert!(out.join("index.html").is_file());
        for dir in ["_static", "_templates"] {
            assert!(!out.join(dir).join("page.html").exists(), "{test}: {dir}");
        }
        assert_eq!(
            search_value(&out)["docnames"],
            serde_json::json!(["index"]),
            "{test}"
        );
    }
}

/// A value this crate does not support is named on stderr alone: not in the
/// `-w` file, not counted by `-W`, and only when it is set to something
/// else than its default.
#[test]
fn an_unsupported_html_value_prints_one_notice_outside_the_stream() {
    let run = |test: &str, conf: &str, extra: &[&str]| {
        let src = temp_source(test, &[("conf.py", conf), ("index.rst", "Title\n=====\n")]);
        let (result, written) = warning_stream(&src, &out_dir(test), extra);
        assert_eq!(
            result.status.code(),
            Some(0),
            "{test}: {}",
            stderr_of(&result)
        );
        assert_eq!(written, "", "{test}");
        stderr_of(&result)
    };
    let conf = "html_split_index = True\nlanguage = 'de'\n";
    let both = "NOTICE: html_split_index is not supported by sphinx-ultra and is ignored\n\
                NOTICE: language 'de' is not translated by sphinx-ultra: interface strings, the \
                search language and dates stay English\n";
    assert_eq!(run("t10b-notice", conf, &[]), both);
    assert_eq!(run("t10b-notice-w", conf, &["-W"]), both);
    assert_eq!(
        run("t10b-notice-off", "html_split_index = False\n", &[]),
        ""
    );
    assert_eq!(
        run(
            "t10b-notice-d",
            "project = 'Fixture'\n",
            &["-D", "html_use_opensearch=https://example.org"]
        ),
        "NOTICE: html_use_opensearch is not supported by sphinx-ultra and is ignored\n"
    );
}

/// A value the HTML writer follows that `conf.py` computes: the build uses
/// Sphinx's default for it and says so once per value on stderr, outside
/// the stream, unless a `-D` sets the value. The hashes are the ones Sphinx
/// 9.1.0 writes for `project = 'RF1'`, alone and with `-D release=1.0`
/// (`S5b/plan5b1/probes/config_review_probe.out`).
#[test]
fn unevaluable_html_keys_use_sphinx_defaults_with_one_notice_each() {
    let conf = "import datetime\nimport pkg\nproject = 'RF1'\n\
                copyright = f'{datetime.date.today().year}, Org'\nrelease = pkg.__version__\n\
                version = '.'.join(release.split('.')[:2])\n";
    for (test, extra, noticed, hash) in [
        (
            "t10b-unevaluable",
            &[][..],
            &[(4, "copyright"), (5, "release"), (6, "version")][..],
            "384a066583ed87948406f69149735ba3",
        ),
        (
            "t10b-unevaluable-w",
            &["-W"][..],
            &[(4, "copyright"), (5, "release"), (6, "version")][..],
            "384a066583ed87948406f69149735ba3",
        ),
        (
            "t10b-unevaluable-d",
            &["-D", "release=1.0"][..],
            &[(4, "copyright"), (6, "version")][..],
            "785032f7a676edbaa46ba0a5ad59f061",
        ),
    ] {
        let src = temp_source(test, &[("conf.py", conf), ("index.rst", "Title\n=====\n")]);
        let out = out_dir(test);
        let (result, written) = warning_stream(&src, &out, extra);
        assert_eq!(
            result.status.code(),
            Some(0),
            "{test}: {}",
            stderr_of(&result)
        );
        assert_eq!(written, "", "{test}");
        let conf_py = src.join("conf.py");
        let expected: String = noticed
            .iter()
            .map(|(line, key)| {
                format!(
                    "NOTICE: {}:{line}: sphinx-ultra cannot evaluate {key}; the build uses \
                     Sphinx's default for it; set the value with -D {key}=<value>\n",
                    conf_py.display()
                )
            })
            .collect();
        assert_eq!(stderr_of(&result), expected, "{test}");
        assert_eq!(buildinfo_config_hash(&out), hash, "{test}");
    }

    // A dict takes entries, from a `-A` or a dotted `-D`, which do not stand
    // for the dict `conf.py` gives (Sphinx holds `{'a': 1, 'x': 1}` and
    // `{'a': 1, 'x': '1'}`, `S5b/t10b/fix2/entries.after.out`); a whole `-D`
    // does stand for a value of another type.
    let context = "html_context = dict(a=1)\n";
    let default = "sphinx-ultra cannot evaluate html_context; the build uses Sphinx's default for \
                   it; set its entries with -D html_context.<name>=<value>\n";
    let entries = |key: &str| {
        format!(
            "sphinx-ultra cannot evaluate {key}; the build uses Sphinx's default for it with the \
             entries the command line gives; set the others with -D {key}.<name>=<value>\n"
        )
    };
    for (test, conf, extra, notice) in [
        ("t10b-context", context, &[][..], Some(default.to_string())),
        (
            "t10b-context-a",
            context,
            &["-A", "x=1"][..],
            Some(entries("html_context")),
        ),
        (
            "t10b-context-d",
            context,
            &["-D", "html_context.x=1"][..],
            Some(entries("html_context")),
        ),
        (
            "t10b-numfig-format-d",
            "numfig_format = dict(figure='F %s')\n",
            &["-D", "numfig_format.table=T %s"][..],
            Some(entries("numfig_format")),
        ),
        (
            "t10b-mathjax3-d",
            "mathjax3_config = dict(a=1)\n",
            &["-D", "mathjax3_config.x=1"][..],
            Some(entries("mathjax3_config")),
        ),
        (
            "t10b-title-d",
            "html_title = str(5)\n",
            &["-D", "html_title=T"][..],
            None,
        ),
    ] {
        let src = temp_source(test, &[("conf.py", conf), ("index.rst", "Title\n=====\n")]);
        let (result, written) = warning_stream(&src, &out_dir(test), extra);
        let stderr = stderr_of(&result);
        assert_eq!(result.status.code(), Some(0), "{test}: {stderr}");
        assert_eq!(written, "", "{test}");
        let expected = notice.map_or(String::new(), |notice| {
            format!("NOTICE: {}:1: {notice}", src.join("conf.py").display())
        });
        assert_eq!(stderr, expected, "{test}");
    }

    // An earlier assignment the reader evaluated stands, not the default:
    // the reader's line about the dropped one says so.
    let test = "t10b-unevaluable-after-literal";
    let conf = "release = '1.0'\nrelease = f'{release}.dev'\n";
    let src = temp_source(test, &[("conf.py", conf), ("index.rst", "Title\n=====\n")]);
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    let stderr = stderr_of(&result);
    assert!(result.status.success(), "{stderr}");
    assert_eq!(written, "");
    let conf_py = src.join("conf.py");
    assert_eq!(
        stderr,
        format!(
            "NOTICE: {}:2: unsupported value for 'release' dropped (unsupported expression): \
             f'{{release}}.dev'\n",
            conf_py.display()
        )
    );
}

/// What the `conf.py` reader drops is named by NOTICE lines, in the file's
/// order: not counted by `-W`, not in the `-w` file and, as they are no
/// logger lines, printed whatever `RUST_LOG` says. The native subcommand
/// prints the same lines.
#[test]
fn dropped_conf_py_values_are_notices_in_both_modes() {
    let src = temp_source(
        "t43-dropped",
        &[
            (
                "conf.py",
                "import os\nfoo = os.sep\nfoo()\nbar = f'{foo}'\n",
            ),
            ("index.rst", "Title\n=====\n"),
        ],
    );
    let conf_py = src.join("conf.py");
    let conf_py = conf_py.display();
    let expected = format!(
        "NOTICE: {conf_py}:2: unsupported value for 'foo' dropped (unsupported expression): os.sep\n\
         NOTICE: {conf_py}:3: unsupported statement dropped: foo()\n\
         NOTICE: {conf_py}:4: unsupported value for 'bar' dropped (unsupported expression): f'{{foo}}'\n"
    );

    let out = out_dir("t43-dropped");
    let log = out.with_extension("w");
    let result = bin()
        .env("RUST_LOG", "off")
        .arg(&src)
        .arg(&out)
        .args(["-q", "-W", "-w"])
        .arg(&log)
        .output()
        .unwrap();
    assert_eq!(stderr_of(&result), expected);
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "");

    let result = bin()
        .env("RUST_LOG", "off")
        .args(["build", "--source"])
        .arg(&src)
        .arg("--output")
        .arg(out_dir("t43-dropped-native"))
        .output()
        .unwrap();
    assert_eq!(stderr_of(&result), expected);
    assert_eq!(result.status.code(), Some(0));
}

/// An asset list given as a `str` or a dict links and hashes as the list
/// Sphinx makes of it, without a record: the hashes are Sphinx 9.1.0's
/// (`S5b/plan5b2/probes/p01_view_values.out`, "assets").
#[test]
fn asset_lists_given_as_text_or_dict_link_as_sphinx_links() {
    for (test, setting, hash) in [
        (
            "t43-css-text",
            "html_css_files = 'ab'\n",
            "a78579d5f12dc1a1a09e2eff6b516ae8",
        ),
        (
            "t43-css-dict",
            "html_css_files = {'a.css': 1, 'b.css': 2}\n",
            "18e55d72a5f19ec815c932f701cdc20b",
        ),
        (
            "t43-js-dict",
            "html_js_files = {'a.js': 1}\n",
            "038b448a62b2604f317c97955bc45194",
        ),
    ] {
        let out = quiet_build(test, &format!("html_theme = 'basic'\n{setting}"), &[]);
        assert_eq!(buildinfo_config_hash(&out), hash, "{test}");
    }
}

/// The report of the `ExtensionError` Sphinx 9.1.0 crashes with when
/// `evaluate_copyright_placeholders` raises `cause`.
fn copyright_crash(cause: &str) -> String {
    crash_report(
        Some("Extension error (sphinx.config)"),
        &format!(
            "sphinx.errors.ExtensionError: Handler <function evaluate_copyright_placeholders at \
             0x...> for event 'config-inited' threw an exception (exception: {cause})"
        ),
        None,
    )
}

/// The report of a `ConfigError` of Sphinx's.
fn configuration_error(message: &str) -> String {
    format!("\nConfiguration error!\n\n    sphinx.errors.ConfigError: {message}\n")
}

/// The `.buildinfo` hash covers `copyright` as Sphinx rewrites it: `%Y` is
/// the current year, which a past `SOURCE_DATE_EPOCH` then corrects. For a
/// list the correction leaves one in `epub_copyright`, which Sphinx's type
/// check reports. The hashes and the record are Sphinx 9.1.0's
/// (`S5b/plan5b1/probes/config_probe3.out`).
#[test]
fn a_percent_y_copyright_hashes_as_its_rewritten_value() {
    let record = "WARNING: The config value `epub_copyright' has type `list'; expected `str'.\n";
    for (test, copyright, hash, stream) in [
        (
            "t10c-percent-y",
            "'%Y, A'",
            "3466f97e7997babaf4d2cdaf9120f689",
            "",
        ),
        (
            "t10c-percent-y-list",
            "['%Y, A', 'plain']",
            "ae11a8694ab05cad7234063a9f11a9c6",
            record,
        ),
        (
            "t10c-percent-y-tuple",
            "('%Y, A', 'plain')",
            "ae11a8694ab05cad7234063a9f11a9c6",
            "",
        ),
    ] {
        let conf = format!("project = 'Fixture'\ncopyright = {copyright}\n");
        let src = temp_source(
            test,
            &[("conf.py", conf.as_str()), ("index.rst", "Title\n=====\n")],
        );
        let out = out_dir(test);
        let log = out.with_extension("w");
        let result = bin()
            .arg(&src)
            .arg(&out)
            .args(["-q", "-w"])
            .arg(&log)
            .env("SOURCE_DATE_EPOCH", "1622505600")
            .output()
            .expect("binary should run");
        assert_eq!(result.status.code(), Some(0), "{test}");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), stream, "{test}");
        assert_eq!(stderr_of(&result), stream, "{test}");
        assert_eq!(buildinfo_config_hash(&out), hash, "{test}");
    }
}

/// A `copyright` that is neither a string nor lines of strings crashes
/// Sphinx 9.1.0 at `config-inited`, after `deprecate_source_encoding`'s
/// record and before the logo's (`S5b/t10c/pins_a.after.out`).
#[test]
fn a_non_string_copyright_crashes_as_sphinx_does() {
    let files = |conf: &'static str| [("conf.py", conf), ("index.rst", "Title\n=====\n")];
    let conf = "copyright = 2026\nsource_encoding = 'latin-1'\nhtml_logo = 'nope.png'\n";
    let expected = format!(
        "WARNING: Support for source encodings other than UTF-8 is deprecated and will be \
         removed in Sphinx 10. Please comment at \
         https://github.com/sphinx-doc/sphinx/issues/13665 if this causes a problem.\n{}",
        copyright_crash("'int' object is not iterable")
    );
    let test = "t10c-copyright-int";
    assert_eq!(crash_stream(test, &files(conf), &[], &[]), expected);
    let out = std::env::temp_dir().join(format!("sphinx-ultra-e2e-{test}"));
    assert!(!out.join(".buildinfo").exists());
    assert_eq!(
        native_crash_stream("t10c-copyright-int-native", &files(conf), &[]),
        expected
    );
    for (test, conf, cause) in [
        (
            "t10c-copyright-none",
            "copyright = None\n",
            "'NoneType' object is not iterable",
        ),
        (
            "t10c-copyright-int-line",
            "copyright = ['2030, A', 7]\n",
            "argument of type 'int' is not iterable",
        ),
        (
            "t10c-copyright-int-replace",
            "copyright = ('%Y', 7)\n",
            "'int' object has no attribute 'replace'",
        ),
        // An int no `i64` holds.
        (
            "t10c-copyright-big-int",
            "copyright = 9223372036854775808\n",
            "'int' object is not iterable",
        ),
        (
            "t10c-copyright-big-int-line",
            "copyright = ('a', 9223372036854775808)\n",
            "argument of type 'int' is not iterable",
        ),
    ] {
        assert_eq!(
            crash_stream(test, &files(conf), &[], &[]),
            copyright_crash(cause),
            "{test}"
        );
    }
}

/// A pattern of `html_sidebars` whose value is a string is Sphinx's
/// `ConfigError`, after the favicon's record and before `html4_writer`'s
/// error (`S5b/t10c/pins_a.after.out`). A dotted `-D` gives a string.
#[test]
fn a_string_sidebar_value_is_a_configuration_error() {
    let error = configuration_error(
        "Values in 'html_sidebars' must be a list of strings. At least one pattern has a string \
         value: 'a'. Change to `html_sidebars = {'a': ['x.html']}`.",
    );
    let conf = "html_sidebars = {'a': 'x.html'}\nhtml4_writer = True\nhtml_favicon = 'no.ico'\n";
    assert_eq!(
        crash_stream(
            "t10c-sidebars",
            &[("conf.py", conf), ("index.rst", "Title\n=====\n")],
            &[],
            &[],
        ),
        format!("WARNING: favicon file 'no.ico' does not exist\n{error}")
    );
    assert_eq!(
        crash_stream(
            "t10c-sidebars-d",
            &[("conf.py", ""), ("index.rst", "Title\n=====\n")],
            &[],
            &["-D", "html_sidebars.a=x.html"],
        ),
        error
    );
}

/// Entries of `html_css_files` and `html_js_files` that are neither a name
/// nor a pair, where Sphinx 9.1.0 reports them: `epub3`'s handler reads
/// `html_css_files` too while `epub_css_files` is not set, and both run
/// between `source_encoding`'s record and the favicon's (`S5b/t11/e2e.out`).
#[test]
fn invalid_css_and_js_entries_warn_where_sphinx_does() {
    const ENCODING: &str = "WARNING: Support for source encodings other than UTF-8 is \
                            deprecated and will be removed in Sphinx 10. Please comment at \
                            https://github.com/sphinx-doc/sphinx/issues/13665 if this causes a \
                            problem.\n";
    let conf = "html_css_files = [1, 'ok.css', (2, 3, 4)]\nhtml_js_files = [None, 'ok.js']\n";
    let css = "WARNING: invalid css_file: 1, ignored\n\
               WARNING: invalid css_file: (2, 3, 4), ignored\n";
    let js = "WARNING: invalid js_file: None, ignored\n";
    let conf_epub = format!("{conf}epub_css_files = []\n");
    let conf_unevaluable = "html_css_files = [1]\nepub_css_files = [str(5)]\n";
    let conf_order = "html_js_files = [3]\nhtml_favicon = 'no.ico'\nsource_encoding = 'latin-1'\n";
    let twice = format!("{css}{css}{js}");
    for (test, conf, extra, status, records) in [
        ("t11-invalid", conf, &[][..], 0, twice.clone()),
        ("t11-invalid-w", conf, &["-W"][..], 1, twice),
        (
            "t11-invalid-epub",
            conf_epub.as_str(),
            &[][..],
            0,
            format!("{css}{js}"),
        ),
        // A value this crate cannot evaluate is set all the same
        // (`S5b/t11/fix1/probe.out`).
        (
            "t11-unevaluable-epub-w",
            conf_unevaluable,
            &["-W"][..],
            1,
            "WARNING: invalid css_file: 1, ignored\n".to_string(),
        ),
        (
            "t11-invalid-order",
            conf_order,
            &[][..],
            0,
            format!(
                "{ENCODING}WARNING: invalid js_file: 3, ignored\n\
                 WARNING: favicon file 'no.ico' does not exist\n"
            ),
        ),
    ] {
        let files = [("conf.py", conf), ("index.rst", "Title\n=====\n")];
        let src = temp_source(test, &files);
        let out = out_dir(test);
        let (result, written) = warning_stream(&src, &out, extra);
        assert_eq!(result.status.code(), Some(status), "{test}");
        assert_eq!(written, records, "{test}");
        let mut stderr = stderr_of(&result);
        if test == "t11-unevaluable-epub-w" {
            // Before the records, this crate's line for the dropped value.
            let (dropped, records) = stderr.split_once('\n').unwrap();
            assert!(dropped.contains("'epub_css_files' dropped"), "{dropped}");
            stderr = records.to_string();
        }
        assert_eq!(stderr, written, "{test}");
        if test == "t11-invalid" {
            assert_eq!(
                buildinfo_config_hash(&out),
                "4383741ffcf380396caf349a44b0e94f"
            );
        }
    }
}

/// A true `html4_writer` is Sphinx's `ConfigError`, before the type checks
/// and `check_primary_domain` (`S5b/t10c/pins_a.after.out`).
#[test]
fn html4_writer_is_a_configuration_error() {
    assert_eq!(
        crash_stream(
            "t10c-html4",
            &[
                (
                    "conf.py",
                    "html4_writer = True\nprimary_domain = 'nosuch'\n"
                ),
                ("index.rst", "Title\n=====\n"),
            ],
            &[],
            &[],
        ),
        configuration_error(HTML4_ERROR)
    );
    quiet_build(
        "t10c-html4-d",
        "html4_writer = True\n",
        &["-D", "html4_writer=0"],
    );
}

const HTML4_ERROR: &str = "HTML 4 is no longer supported by Sphinx. (\"html4_writer=True\" \
                           detected in configuration options)";

const LANGUAGE_NONE: &str = "\
WARNING: Invalid configuration value found: 'language = None'. Update your configuration to a \
valid language code. Falling back to 'en' (English).
";

/// `language = None` in `conf.py` is Sphinx's first record, whatever a `-D`
/// gives and however the configuration ends (`S5b/t10c/pins_a.after.out`).
#[test]
fn language_none_warns_first() {
    let unknown = "WARNING: unknown config value 'nosuch' in override, ignoring\n";
    for (test, extra, status, rest) in [
        ("t10c-language-none", &["-D", "nosuch=1"][..], 0, unknown),
        (
            "t10c-language-none-d",
            &["-D", "language=en", "-D", "nosuch=1"][..],
            0,
            unknown,
        ),
        ("t10c-language-none-w", &["-W"][..], 1, ""),
    ] {
        let src = temp_source(
            test,
            &[
                ("conf.py", "language = None\n"),
                ("index.rst", "Title\n=====\n"),
            ],
        );
        let out = out_dir(test);
        let (result, written) = warning_stream(&src, &out, extra);
        assert_eq!(result.status.code(), Some(status), "{test}");
        assert_eq!(written, format!("{LANGUAGE_NONE}{rest}"), "{test}");
        assert_eq!(stderr_of(&result), written, "{test}");
        assert_eq!(
            buildinfo_config_hash(&out),
            "d7b4a57640e4c26090239007aa237f4a",
            "{test}"
        );
    }

    for (test, conf, env, extra, rest) in [
        (
            "t10c-language-none-dotted",
            "language = None\nhtml_context = [1]\n",
            &[][..],
            &["-D", "html_context.a=b"][..],
            crash_report(
                None,
                "TypeError: list indices must be integers or slices, not str",
                None,
            ),
        ),
        (
            "t10c-language-none-html4",
            "language = None\nhtml4_writer = True\n",
            &[][..],
            &[][..],
            configuration_error(HTML4_ERROR),
        ),
        // Sphinx reads the bool after it has reported every unknown name.
        (
            "t10c-language-none-bool",
            "language = None\n",
            &[][..],
            &["-D", "keep_warnings=x", "-D", "nosuch=1"][..],
            format!(
                "{unknown}{}",
                configuration_error("'keep_warnings' must be '0' or '1', got 'x'")
            ),
        ),
        (
            "t10c-language-none-epoch",
            "language = None\n",
            &[("SOURCE_DATE_EPOCH", "soon")][..],
            &[][..],
            crash_report(
                None,
                "ValueError: could not convert string to float: 'soon'",
                None,
            ),
        ),
    ] {
        let files = [("conf.py", conf), ("index.rst", "Title\n=====\n")];
        assert_eq!(
            crash_stream(test, &files, env, extra),
            format!("{LANGUAGE_NONE}{rest}"),
            "{test}"
        );
    }
}

/// Sphinx 9.1.0 reports every unknown `-D` before it reads a bool it
/// refuses, whether `conf.py` gives it a first record or not, and whatever
/// the command line's order (`final/fix-config/p6.after.out`).
#[test]
fn an_unknown_override_is_reported_before_a_refused_bool() {
    let unknown = "WARNING: unknown config value 'nope' in override, ignoring\n";
    let error = configuration_error("'html_permalinks' must be '0' or '1', got 'x'");
    for (test, conf, first) in [
        ("final-nope-bool", "project = 'P'\n", ""),
        ("final-nope-bool-none", "language = None\n", LANGUAGE_NONE),
    ] {
        let files = [("conf.py", conf), ("index.rst", "Title\n=====\n")];
        for (order, extra) in [
            ["-D", "nope=1", "-D", "html_permalinks=x"],
            ["-D", "html_permalinks=x", "-D", "nope=1"],
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(
                crash_stream(&format!("{test}-{order}"), &files, &[], extra),
                format!("{first}{unknown}{error}"),
                "{test} {extra:?}"
            );
        }
    }
}

/// `version = release = '1.0'` sets both: the inventory's version and the
/// hash are the ones Sphinx 9.1.0 writes (`final/fix-config/p2_3.after.out`).
#[test]
fn a_chained_assignment_sets_the_version_and_the_release() {
    let out = quiet_build("final-chain", "version = release = '1.0'\n", &["-W"]);
    assert_eq!(
        inventory_header(&out)[1..],
        ["# Project: Project name not set", "# Version: 1.0"]
    );
    assert_eq!(
        buildinfo_config_hash(&out),
        "23853ba58e84634a9f571824b947d1b1"
    );
}

/// A true `language` that is no string crashes Sphinx 9.1.0 while it loads
/// its translations, before any record about the configuration, unless a
/// `-D` replaces it (`S5b/t10c/pins_a.after.out`).
#[test]
fn a_non_string_language_crashes_while_translations_load() {
    for (test, conf, extra, type_name) in [
        (
            "t10c-language-int",
            "language = 5\n",
            &["-D", "nosuch=1"][..],
            "int",
        ),
        ("t10c-language-float", "language = 5.5\n", &[][..], "float"),
        ("t10c-language-list", "language = ['en']\n", &[][..], "list"),
        (
            "t10c-language-dotted",
            "",
            &["-D", "language.a=b"][..],
            "dict",
        ),
    ] {
        let files = [("conf.py", conf), ("index.rst", "Title\n=====\n")];
        assert_eq!(
            crash_stream(test, &files, &[], extra),
            crash_report(
                None,
                &format!(
                    "TypeError: unsupported operand type(s) for /: '_StrPath' and '{type_name}'"
                ),
                None,
            ),
            "{test}"
        );
    }
    // The directories are the ones an override leaves.
    let test = "t10c-language-locale-dirs";
    let conf = "language = 5\nlocale_dirs = []\n";
    let src = temp_source(test, &[("conf.py", conf), ("index.rst", "Title\n=====\n")]);
    let (result, written) = warning_stream(&src, &out_dir(test), &["-D", "locale_dirs=x"]);
    assert_eq!(result.status.code(), Some(2));
    assert_eq!(
        written,
        crash_report(
            None,
            "TypeError: unsupported operand type(s) for /: '_StrPath' and 'int'",
            None,
        )
    );
    let out = quiet_build(
        "t10c-language-int-d",
        "language = 5\n",
        &["-D", "language=en"],
    );
    assert_eq!(
        buildinfo_config_hash(&out),
        "d7b4a57640e4c26090239007aa237f4a"
    );
}

/// An empty `language` ends Sphinx 9.1.0's build as docutils looks up the
/// language of the first document it parses: after the records of the
/// configuration, before any record of a document, with nothing written.
/// What stops a build before that keeps its own error: a `config-inited`
/// handler, the HTML builder's `init`, a project that has no document.
#[test]
fn an_empty_language_ends_the_build_before_the_read() {
    const EMPTY: &str = "language = ''\n";
    // Sphinx-ultra's own word on the language, outside the stream.
    const NOTICE: &str = "NOTICE: language '' is not translated by sphinx-ultra: interface \
                          strings, the search language and dates stay English\n";
    let index = ("index.rst", "T\n=\n\ntext :undefined:`x`\n");
    let crash = crash_report(None, "ValueError: Empty module name", None);
    let stream = |row: &str, files: &[(&str, &str)], extra: &[&str]| {
        let test = format!("t41-language-{row}");
        let src = temp_source(&test, files);
        let out = out_dir(&test);
        let (result, written) = warning_stream(&src, &out, extra);
        assert_eq!(result.status.code(), Some(2), "{row}: {written}");
        assert_eq!(
            srcdir_spelled(&result.stderr, &src),
            format!("{NOTICE}{written}"),
            "{row}"
        );
        if out.exists() {
            let files: Vec<String> = output_files(&out).into_keys().collect();
            assert!(files.is_empty(), "{row}: it wrote {files:?}");
        }
        written
    };

    let css = format!("{EMPTY}html_css_files = [5]\n");
    assert_eq!(
        stream("css", &[("conf.py", &css), index], &[]),
        format!(
            "{}{crash}",
            "WARNING: invalid css_file: 5, ignored\n".repeat(2)
        )
    );
    assert_eq!(
        stream("d", &[("conf.py", ""), index], &["-D", "language="]),
        crash
    );
    assert_eq!(
        native_crash_stream("t41-language-native", &[("conf.py", EMPTY), index], &[]),
        crash
    );

    let theme = format!("{EMPTY}html_theme = ''\n");
    assert_eq!(
        stream("theme", &[("conf.py", &theme), index], &[]),
        "\nTheme error!\n\n    sphinx.errors.ThemeError: no theme named '' found (missing \
         theme.toml?)\n"
    );
    let project = format!("{EMPTY}project = 5\n");
    let written = stream("project", &[("conf.py", &project), index], &[]);
    assert!(
        written.contains("\n    sphinx.errors.ExtensionError: Handler <function "),
        "{written}"
    );
    assert!(!written.contains("Empty module name"), "{written}");
    assert_eq!(
        stream("no-document", &[("conf.py", EMPTY)], &[]),
        root_document_error(
            "(<SRCDIR>/index.rst). The master document must be within the source directory or a \
             subdirectory of it."
        )
    );
}

/// A build with an empty `language` after one without it reads every
/// document again, as Sphinx 9.1.0's does for a changed `language`, so it
/// ends the same way though no source changed, and leaves the pages of the
/// first build; and so does the build after it. Without the value the next
/// build succeeds.
#[test]
fn an_empty_language_ends_a_later_build_of_unchanged_sources() {
    let test = "t41-language-later";
    let src = temp_source(test, &[("conf.py", ""), ("index.rst", "T\n=\n\ntext\n")]);
    let out = out_dir(test);
    let pages = silent_build(&src, &out);
    std::fs::write(src.join("conf.py"), "language = ''\n").unwrap();
    for build in ["second", "third"] {
        let (result, written) = warning_stream(&src, &out, &[]);
        assert_eq!(result.status.code(), Some(2), "{build}: {written}");
        assert_eq!(
            written,
            crash_report(None, "ValueError: Empty module name", None),
            "{build}"
        );
        assert!(output_files(&out) == pages, "{build}: the output changed");
    }
    std::fs::write(src.join("conf.py"), "").unwrap();
    assert!(silent_build(&src, &out).contains_key("index.html"));
}

/// A `project`, `version` or `release` that is no `str`: Sphinx 9.1.0
/// reports its type, then crashes, on `project` in the type check itself,
/// on `release` before it writes a page and on `version` after the pages.
/// Here all three end the configuration, after intersphinx's own error for
/// the last two (`S5b/t10c/names_b.before.out`,
/// `S5b/t10c/fix1/names_two.after.out`).
#[test]
fn a_name_that_is_no_string_crashes_as_sphinx_does() {
    let record = |key: &str, type_name: &str| {
        format!("WARNING: The config value `{key}' has type `{type_name}'; expected `str'.\n")
    };
    let cause =
        |type_name: &str| format!("expected string or bytes-like object, got '{type_name}'");
    let project_crash = |type_name: &str| {
        crash_report(
            Some("Extension error (sphinx.config)"),
            &format!(
                "sphinx.errors.ExtensionError: Handler <function check_confval_types at 0x...> \
                 for event 'config-inited' threw an exception (exception: {})",
                cause(type_name)
            ),
            None,
        )
    };
    let type_error =
        |type_name: &str| crash_report(None, &format!("TypeError: {}", cause(type_name)), None);
    let unknown = "WARNING: unknown config value 'nosuch' in override, ignoring\n";
    let smartquotes = "WARNING: The config value `smartquotes' has type `str'; expected `bool'.\n";
    let domain = "WARNING: primary_domain 'nosuch' not found, ignored.\n";
    let others = "smartquotes = 'x'\nprimary_domain = 'nosuch'\n";
    for (test, conf, extra, expected) in [
        (
            "t10c-project-int",
            format!("project = 5\n{others}"),
            &["-D", "nosuch=1", "-W"][..],
            format!(
                "{unknown}{}{smartquotes}{}",
                record("project", "int"),
                project_crash("int")
            ),
        ),
        (
            "t10c-version-float",
            format!("version = 1.5\n{others}"),
            &[][..],
            format!(
                "{}{smartquotes}{domain}{}",
                record("version", "float"),
                type_error("float")
            ),
        ),
        (
            "t10c-release-none",
            "release = None\n".to_string(),
            &[][..],
            format!(
                "{}{}",
                record("release", "NoneType"),
                type_error("NoneType")
            ),
        ),
        (
            "t10c-version-release",
            "release = 1\nversion = 1.5\n".to_string(),
            &[][..],
            format!(
                "{}{}{}",
                record("version", "float"),
                record("release", "int"),
                type_error("int")
            ),
        ),
        (
            "t10c-project-release",
            "release = 1\nproject = []\n".to_string(),
            &[][..],
            format!(
                "{}{}{}",
                record("project", "list"),
                record("release", "int"),
                project_crash("list")
            ),
        ),
        (
            "t10c-release-intersphinx",
            "release = 5\nextensions = ['sphinx.ext.intersphinx']\n\
             intersphinx_mapping = {'a': 5}\n"
                .to_string(),
            &[][..],
            format!(
                "{}ERROR: Invalid value `5` in intersphinx_mapping['a']. Expected a two-element \
                 tuple or list.\n{}",
                record("release", "int"),
                configuration_error("Invalid `intersphinx_mapping` configuration (1 error).")
            ),
        ),
    ] {
        let files = [("conf.py", conf.as_str()), ("index.rst", "Title\n=====\n")];
        assert_eq!(crash_stream(test, &files, &[], extra), expected, "{test}");
    }
    let files = [
        ("conf.py", "version = 2\n"),
        ("index.rst", "Title\n=====\n"),
    ];
    assert_eq!(
        native_crash_stream("t10c-version-native", &files, &[]),
        format!("{}{}", record("version", "int"), type_error("int"))
    );
    for key in ["project", "version", "release"] {
        let conf = format!("{key} = 1.5\n");
        let test = format!("t10c-{key}-d");
        quiet_build(&test, &conf, &["-W", "-D", &format!("{key}=1.5")]);
    }
}

/// A null in a native configuration file is an unset value, in both modes:
/// `version:` with no value builds as a file without the key does.
#[test]
fn a_null_version_in_a_yaml_configuration_is_unset() {
    let test = "t10c-yaml-null-version";
    let files = [
        ("sphinx-ultra.yaml", "project: P\nversion:\n"),
        ("index.rst", "Title\n=====\n"),
    ];
    let src = temp_source(test, &files);
    std::fs::remove_file(src.join("conf.py")).unwrap();
    let out = out_dir(test);
    let (result, written) = warning_stream(&src, &out, &["-W"]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(stderr_of(&result), "");
    assert_eq!(written, "");
    assert_eq!(inventory_header(&out)[1..], ["# Project: P", "# Version: "]);

    let out = out_dir("t10c-yaml-null-version-native");
    let log = out.with_extension("w");
    let result = build(&src, &out, &["-w", log.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "");
    assert_eq!(inventory_header(&out)[1..], ["# Project: P", "# Version: "]);
}

/// An `epub_copyright` this crate cannot evaluate is set all the same:
/// Sphinx 9.1.0 does not report the list a corrected `copyright` leaves in
/// an unset one (`S5b/t10c/fix1/epub.after.out`).
#[test]
fn an_unevaluable_epub_copyright_is_not_reported_as_a_list() {
    let test = "t10c-epub-copyright";
    let conf = "copyright = ['%Y, A', '%Y, B']\nepub_copyright = ', '.join(copyright)\n";
    let src = temp_source(test, &[("conf.py", conf), ("index.rst", "Title\n=====\n")]);
    let out = out_dir(test);
    let log = out.with_extension("w");
    let result = bin()
        .arg(&src)
        .arg(&out)
        .args(["-q", "-W", "-w"])
        .arg(&log)
        .env("SOURCE_DATE_EPOCH", "1622505600")
        .output()
        .expect("binary should run");
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "");
    assert_eq!(
        buildinfo_config_hash(&out),
        "1e896608468853f5ea24dcc8f67b03aa"
    );
}

/// Sphinx's type warnings for the values only the HTML builder and the
/// C-like domains read, from `conf.py` and from a `-D`: they count for
/// `-W`. Records and hashes are Sphinx 9.1.0's
/// (`S5b/t10c/types_b.after.out`); it prints the enum's candidates in hash
/// order.
#[test]
fn html_values_of_another_type_warn_in_the_stream() {
    let mathjax = "WARNING: The config value `mathjax3_config' has type `str'; expected \
                   `NoneType' or `dict'.\n";
    let signature = "WARNING: The config value `cpp_maximum_signature_line_length' has type \
                     `float'; expected `NoneType' or `int'.\n";
    let style = "WARNING: The config value `html_codeblock_linenos_style` has to be a one of \
                 frozenset({'table', 'inline'}), but `x` is given.\n";
    for (test, conf, extra, status, stream, hash) in [
        (
            "t10c-type-conf",
            "cpp_maximum_signature_line_length = 1.5\n",
            &[][..],
            0,
            signature,
            "d7b4a57640e4c26090239007aa237f4a",
        ),
        (
            "t10c-type-d",
            "",
            &["-D", "html_codeblock_linenos_style=x"][..],
            0,
            style,
            "cb050753dcc10d13b0a20d0b32e42587",
        ),
        (
            "t10c-type-w",
            "",
            &["-D", "mathjax3_config=x", "-W"][..],
            1,
            mathjax,
            "cc228b5affd50cd8d441a6294f436681",
        ),
    ] {
        let src = temp_source(test, &[("conf.py", conf), ("index.rst", "Title\n=====\n")]);
        let out = out_dir(test);
        let (result, written) = warning_stream(&src, &out, extra);
        assert_eq!(result.status.code(), Some(status), "{test}");
        assert_eq!(written, stream, "{test}");
        assert_eq!(stderr_of(&result), stream, "{test}");
        assert_eq!(buildinfo_config_hash(&out), hash, "{test}");
    }
}

/// Every value Sphinx registers is checked, where its handlers stand: a
/// record for each of another type, counted by `-W`, after the records of the
/// overrides and of the HTML builder's handlers and before
/// `primary_domain`'s. Each stream is Sphinx 9.1.0's
/// (`S5b/plan5b2/probes/p01_confval_types.out`, `S5b/t43/b/named.out`).
#[test]
fn values_of_another_type_warn_as_sphinx_does() {
    let mistyped = |key: &str, type_name: &str, expected: &str| {
        format!("WARNING: The config value `{key}' has type `{type_name}'; expected {expected}.\n")
    };
    let title = mistyped("html_title", "int", "`str'");
    let three = [
        mistyped("html_show_sphinx", "str", "`bool'"),
        mistyped("html_baseurl", "NoneType", "`str'"),
        mistyped("html4_writer", "NoneType", "`bool'"),
    ]
    .concat();
    let ordered = format!(
        "WARNING: unknown config value 'nosuch' in override, ignoring\n\
         WARNING: cannot override dictionary config setting 'latex_elements', ignoring (use \
         'latex_elements.key=value' to set individual elements)\n\
         WARNING: Support for source encodings other than UTF-8 is deprecated and will be removed \
         in Sphinx 10. Please comment at https://github.com/sphinx-doc/sphinx/issues/13665 if \
         this causes a problem.\n\
         WARNING: invalid css_file: 5, ignored\n\
         WARNING: invalid css_file: 5, ignored\n\
         WARNING: invalid js_file: 6, ignored\n\
         WARNING: html_extra_path entry 'nosuch2' does not exist\n\
         WARNING: html_static_path entry 'nosuch' does not exist\n\
         WARNING: logo file 'nologo.png' does not exist\n\
         WARNING: favicon file 'nofav.ico' does not exist\n\
         {title}\
         WARNING: primary_domain 'nosuch' not found, ignored.\n"
    );
    let bytes = "TypeError: cannot use a string pattern on a bytes-like object";
    let release = mistyped("release", "bytes", "`str'") + &crash_report(None, bytes, None);
    let cause = "'int' object has no attribute 'translate'";
    let author = mistyped("author", "int", "`str'")
        + &title
        + &crash_report(
            Some("Extension error (sphinx.config)"),
            &format!(
                "sphinx.errors.ExtensionError: Handler <function check_confval_types at 0x...> \
                 for event 'config-inited' threw an exception (exception: {cause})"
            ),
            None,
        );
    for (test, conf, extra, status, stream) in [
        (
            "t43-type-w",
            "html_title = 5\n",
            &["-W"][..],
            1,
            title.as_str(),
        ),
        (
            "t43-type-three",
            "html_show_sphinx = 'yes'\nhtml_baseurl = None\nhtml4_writer = None\n",
            &[][..],
            0,
            &three,
        ),
        (
            "t43-type-order",
            "html_css_files = [5]\nhtml_js_files = [6]\nhtml_static_path = ['nosuch']\n\
             html_extra_path = ['nosuch2']\nhtml_logo = 'nologo.png'\n\
             html_favicon = 'nofav.ico'\nsource_encoding = 'latin-1'\nhtml_title = 5\n\
             xml_pretty = 5\nprimary_domain = 'nosuch'\nproject = 'p'\n",
            &["-D", "nosuch=1", "-D", "latex_elements=x"][..],
            0,
            &ordered,
        ),
        ("t43-type-release", "release = b'1'\n", &[][..], 2, &release),
        (
            "t43-type-author",
            "author = 5\nhtml_title = 5\nprimary_domain = 'nosuch'\n",
            &[][..],
            2,
            &author,
        ),
    ] {
        let src = temp_source(test, &[("conf.py", conf), ("index.rst", "Title\n=====\n")]);
        let (result, written) = warning_stream(&src, &out_dir(test), extra);
        assert_eq!(written, stream, "{test}");
        assert_eq!(stderr_of(&result), stream, "{test}");
        assert_eq!(result.status.code(), Some(status), "{test}");
    }
}

/// `copyright` and `project_copyright`, `root_doc` and `master_doc` are two
/// names of one setting each, and the second wins in Sphinx
/// (`S5b/t10c/two_names.out`): a value of the first this crate cannot
/// evaluate has no NOTICE when the second is set, and one of the second
/// names whose value the build takes.
#[test]
fn an_unevaluable_name_yields_to_its_settings_other_name() {
    for (test, conf, extra, noticed) in [
        (
            "t10c-names-copyright",
            "copyright = str('A')\nproject_copyright = 'P'\n",
            &[][..],
            None,
        ),
        (
            "t10c-names-project-copyright",
            "project_copyright = str('A')\ncopyright = 'P'\n",
            &[][..],
            Some(("project_copyright", "copyright")),
        ),
        (
            "t10c-names-root-doc",
            "root_doc = str('index')\n",
            &["-D", "master_doc=index"][..],
            None,
        ),
        // Sphinx reads conf.py's `master_doc`, not the `-D root_doc`.
        (
            "t10c-names-master-doc",
            "master_doc = str('index')\n",
            &["-D", "root_doc=index"][..],
            Some(("master_doc", "root_doc")),
        ),
    ] {
        let src = temp_source(test, &[("conf.py", conf), ("index.rst", "Title\n=====\n")]);
        let (result, written) = warning_stream(&src, &out_dir(test), extra);
        assert_eq!(result.status.code(), Some(0), "{test}");
        assert_eq!(written, "", "{test}");
        let expected = noticed.map_or(String::new(), |(key, other)| {
            format!(
                "NOTICE: {}:1: sphinx-ultra cannot evaluate {key}; the build uses the value of \
                 {other} for it; set the value with -D {key}=<value>\n",
                src.join("conf.py").display()
            )
        });
        assert_eq!(stderr_of(&result), expected, "{test}");
    }
}

/// `-D html_compact_lists=0` turns `RefOnlyBulletListTransform` on as
/// `html_compact_lists = False` does: the read gives the items of a list of
/// single references `compact_paragraph`s, and crashes on an item that
/// opens with an empty node ([`a_refonly_list_item_that_opens_with_an_empty_node_crashes_as_sphinx_does`]).
/// The tree is the doctree Sphinx 9.1.0 pickles, the hash the one it
/// writes (`S5b/t10b/compact_lists_dflag.out`).
#[test]
fn a_compact_lists_override_reaches_the_read() {
    assert_eq!(
        crash_stream(
            "t10b-d-compact-crash",
            &[
                ("conf.py", "project = 'Temp'\n"),
                (
                    "index.rst",
                    "Title\n=====\n\n* .. _tgt:\n\n  :ref:`genindex`\n",
                ),
            ],
            &[],
            &["-D", "html_compact_lists=0"],
        ),
        crash_report(
            None,
            "IndexError: list index out of range",
            Some("<SRCDIR>/index.rst:4")
        )
    );

    let item = |paragraph: &str, target: &str| {
        format!(
            "            <list_item>\n                <{paragraph}>\n                    \
             <pending_xref refdoc=\"index\" refdomain=\"std\" refexplicit=\"0\" \
             reftarget=\"{target}\" reftype=\"ref\" refwarn=\"1\">\n                        \
             <inline classes=\"xref std std-ref\">\n                            {target}\n"
        )
    };
    for (test, extra, paragraph, hash) in [
        (
            "t10b-d-compact-default",
            &[][..],
            "paragraph",
            "c330af65ce3c81af784d0af5e0c9086f",
        ),
        (
            "t10b-d-compact-off",
            &["-D", "html_compact_lists=0"][..],
            "compact_paragraph",
            "b0de082dcc148bfc6187cc90a9255157",
        ),
    ] {
        let src = temp_source(
            test,
            &[
                ("conf.py", "project = 'Temp'\n"),
                (
                    "index.rst",
                    "Title\n=====\n\n* :ref:`genindex`\n* :ref:`search`\n",
                ),
            ],
        );
        let (result, written, out) = sphinx_build_warnings(test, &src, extra);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(written, "", "{test}");
        assert_eq!(buildinfo_config_hash(&out), hash, "{test}");
        let pformat = only_saved_doctree(&out).root.pformat();
        let list = &pformat[pformat.find("        <bullet_list").expect("a list")..];
        assert_eq!(
            list,
            format!(
                "        <bullet_list bullet=\"*\">\n{}{}",
                item(paragraph, "genindex"),
                item(paragraph, "search")
            ),
            "{test}"
        );
    }
}

/// The post-read doctree a build of one document saved in its cache: the
/// bincode after the file's 8-byte header.
fn only_saved_doctree(out: &Path) -> sphinx_ultra::doctree::Doctree {
    let dir = out.join(".sphinx-ultra-cache").join("doctrees");
    let files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    let bytes = std::fs::read(&files[0]).unwrap();
    sphinx_ultra::doctree::from_bincode(&bytes[8..]).expect("a doctree")
}

/// Sphinx's `Config.__init__` keeps a dotted `-D html_context.<key>=<text>`
/// as the `str` given (`config.py:309-312`), so `.buildinfo` hashes the text
/// as typed, whatever number it spells, and the `str` replaces an entry
/// `conf.py` gave another type, with no warning. The hashes are the ones
/// Sphinx 9.1.0 writes for the same `conf.py` and command line. Probed.
#[test]
fn a_dotted_html_context_override_hashes_the_text_given() {
    let typed =
        "project = 'Fixture'\nhtml_context = {'x': 1, 'y': True, 'z': [1, 2], 'w': {'v': 1}}\n";
    for (test, conf, defines, hash) in [
        (
            "t17a3-d-html-context-fixed",
            "project = 'Fixture'\n",
            &["html_context.x=0.00001"][..],
            "69e66bb85cad83a51b8604826fe329af",
        ),
        (
            "t17a3-d-html-context-short-exponent",
            "project = 'Fixture'\n",
            &["html_context.x=1e-7"][..],
            "8632daeb5d418bb25b3332372ab8d54f",
        ),
        (
            "t17a3-d-html-context-unsigned-exponent",
            "project = 'Fixture'\n",
            &["html_context.x=1e16"][..],
            "aba83ce55c1a8736a05ebc77b0c899e6",
        ),
        (
            "t17a3-d-html-context-typed",
            typed,
            &[
                "html_context.x=2",
                "html_context.y=yes",
                "html_context.z=a,b",
                "html_context.w=u",
                "html_context.a.b=c",
            ][..],
            "da25bc31eb8d89cf120ce1efdb743ef2",
        ),
    ] {
        let extra: Vec<&str> = defines.iter().flat_map(|define| ["-D", define]).collect();
        let out = quiet_build(test, conf, &extra);
        assert_eq!(buildinfo_config_hash(&out), hash, "{test}");
    }
}

/// Sphinx's `_parse_confoverrides` stores each `-A name=value` in
/// `html_context` as `int(value)` where Python's `int()` reads it (leading
/// zeros, underscores, a sign, surrounding whitespace, decimal digits of
/// any script), and the `str` otherwise (`SP/sphinx/cmd/build.py:379-387`),
/// so `.buildinfo` hashes the int. An int outside `i64` is hashed as the
/// `str` of its canonical digits, which Sphinx's hash reads alike. The
/// hashes are the ones Sphinx 9.1.0 writes for the same `conf.py` and
/// command line (S/t19b8a/a_hash_probe.py, outputs in
/// S/t19b8a/a_hash_probe.sphinx.out). Sphinx-build mode only: the native
/// subcommand has no `-A`.
#[test]
fn html_define_values_read_through_int() {
    for (test, defines, hash) in [
        (
            "t19b8a-a-leading-zeros",
            &["x=007"][..],
            "e73125ddeaf77cd0b8ab1c74f49e2e80",
        ),
        (
            "t19b8a-a-underscores",
            &["x=1_000"][..],
            "bdb1a128c44870c2077a3e828a046a85",
        ),
        (
            "t19b8a-a-spaced",
            &["x= 12 "][..],
            "32a583a94cee67002cbe51070b5df01f",
        ),
        (
            "t19b8a-a-arabic-indic",
            &["x=\u{661}\u{662}"][..],
            "32a583a94cee67002cbe51070b5df01f",
        ),
        (
            "t19b8a-a-plus",
            &["x=+5"][..],
            "4220aae0db1e8023335630694610eadf",
        ),
        (
            "t19b8a-a-two",
            &["x=007", "y=1_000"][..],
            "fa1edae4728bcb50f6bd1c4b74598876",
        ),
        (
            "t19b8a-a-past-u64",
            &["x=00099999999999999999999"][..],
            "c9b08769491f8183f649ebbec18584af",
        ),
        (
            "t19b8a-a-past-i64-grouped",
            &["x=-99_999_999_999_999_999_999"][..],
            "7db7319cc25b3cacea191ac967be0485",
        ),
        (
            "t19b8a-a-not-an-int",
            &["x=1.5"][..],
            "6f5b0e1b10ea5a93b0ca03da75fe8c8b",
        ),
        (
            "t19b8a-a-empty",
            &["x="][..],
            "facb2a529db0d42b53d6cb5231fa773c",
        ),
        // The boundaries `i64::MIN` and `u64::MAX`, and a negative int
        // (S/t19b8a/out/a_hash_probe.sphinx.out).
        (
            "t19b8b-a-i64-min",
            &["x=-9223372036854775808"][..],
            "b2dbb8b09ecd94434e9c38a67137417e",
        ),
        (
            "t19b8b-a-u64-max",
            &["x=18446744073709551615"][..],
            "b18ef29eaae8e91e0254d351e1112a0b",
        ),
        (
            "t19b8b-a-negative",
            &["x=-5"][..],
            "9faa2e287589378620335ce482648d9d",
        ),
    ] {
        let extra: Vec<&str> = defines.iter().flat_map(|define| ["-A", define]).collect();
        let out = quiet_build(test, "project = 'Fixture'\n", &extra);
        assert_eq!(buildinfo_config_hash(&out), hash, "{test}");
    }
}

/// The types a template sees in `html_context`: an `-A` value is an int
/// where Python's `int()` reads it and a str otherwise, and a
/// `-D html_context.name` value is a str whatever it holds. Probed.
#[test]
fn typed_context_values_reach_a_template() {
    let template = "{% extends '!page.html' %}{% block body %}\
                    [a={{ a }}|{{ a is number }}|{{ a is string }}]\
                    [b={{ b }}|{{ b is number }}|{{ b is string }}]\
                    [c={{ c }}]\
                    [d={{ d }}|{{ d is string }}]\
                    [e={{ e }}|{{ e is number }}]\
                    [f={{ f }}|{{ f is number }}]\
                    [g={{ g }}|{{ g is string }}]{% endblock %}";
    let test = "t41-typed-context";
    let src = temp_source(
        test,
        &[
            (
                "conf.py",
                "templates_path = ['_t']\nhtml_context = {'e': 7}\nhtml_theme = 'basic'\n",
            ),
            ("index.rst", "T\n=\n\nx\n"),
            ("_t/page.html", template),
        ],
    );
    let out = out_dir(test);
    let extra = [
        "-A",
        "a=1",
        "-A",
        "b=1.5",
        "-A",
        "c=abc",
        "-D",
        "html_context.d=2",
        "-A",
        "e=08",
        "-A",
        "f=-3",
        "-A",
        "g=",
    ];
    let (result, written) = warning_stream(&src, &out, &extra);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(written, "");
    let page = std::fs::read_to_string(out.join("index.html")).unwrap();
    let expected = "[a=1|True|False][b=1.5|False|True][c=abc][d=2|True][e=8|True][f=-3|True]\
                    [g=|True]";
    assert!(page.contains(expected), "{page}");
}

/// A `conf.py` float literal whose exponent has a sign is Python's float:
/// Sphinx 9.1.0 prints nothing, and `.buildinfo` hashes the floats'
/// `repr()`. Probed.
#[test]
fn conf_py_floats_with_a_signed_exponent_are_read() {
    let out = quiet_build(
        "t17a3-conf-py-signed-exponent",
        "project = 'Fixture'\nhtml_context = {'a': 1e-05, 'b': -1e-07, 'c': 1e+16}\n",
        &[],
    );
    assert_eq!(
        buildinfo_config_hash(&out),
        "f61e44fa098222f240ecbdf89dc96a4d"
    );
}

// ---------------------------------------------------------------------------
// -D fidelity (wave 5a T19b8b)
// ---------------------------------------------------------------------------

/// Sphinx's `Config.__init__` files every dotted `-D name.entry=value` as
/// `raw_config.setdefault(name, {})[entry] = value`, split at the first dot
/// (`SP/sphinx/config.py:309-312`), with no warning, whatever the name, and
/// the `.buildinfo` hash reads the raw configuration: these are the hashes
/// Sphinx 9.1.0 writes for the same `conf.py` and command line, each build
/// printing nothing. This crate's own sections (`output`, `theme`,
/// `conf_values`) are out of `-D`'s reach, as Sphinx files them under a raw
/// name it never reads (`S/t19b8b/cases_dotted.json`, `out/dotted.out`).
#[test]
fn a_dotted_override_hashes_as_sphinx_does() {
    let default = "bc9d5af5c9b6d45a25e31a5ff598283a";
    for (test, conf, defines, hash) in [
        (
            "t19b8b-d-numfig-dotted-entry",
            "project = 'Fixture'\n",
            &["numfig_format.a.b=x"][..],
            default,
        ),
        (
            "t19b8b-d-numfig-conf-dict",
            "project = 'Fixture'\nnumfig_format = {'figure': 'F %s'}\n",
            &["numfig_format.table=T %s"][..],
            default,
        ),
        (
            "t19b8b-d-output-section",
            "project = 'Fixture'\n",
            &["output.minify_html=true"][..],
            default,
        ),
        (
            "t19b8b-d-theme-section",
            "project = 'Fixture'\n",
            &["theme.name=furo"][..],
            default,
        ),
        (
            "t19b8b-d-conf-values-section",
            "project = 'Fixture'\n",
            &["conf_values.x=1"][..],
            default,
        ),
        (
            "t19b8b-d-unknown-name",
            "project = 'Fixture'\n",
            &["foo.bar=1"][..],
            default,
        ),
        (
            "t19b8b-d-unknown-name-conf-dict",
            "project = 'Fixture'\nfoo = {'a': 1}\n",
            &["foo.bar=1"][..],
            default,
        ),
        (
            "t19b8b-d-source-suffix-conf-dict",
            "project = 'Fixture'\nsource_suffix = {'.rst': 'restructuredtext'}\n",
            &["source_suffix..md=markdown"][..],
            default,
        ),
    ] {
        let extra: Vec<&str> = defines.iter().flat_map(|define| ["-D", define]).collect();
        let out = quiet_build(test, conf, &extra);
        assert_eq!(buildinfo_config_hash(&out), hash, "{test}");
    }

    // `html_theme_options`, which only the raw configuration holds here.
    // Sphinx also warns `unsupported theme option 'x' given` for each entry
    // alabaster does not know, which is the theme's, wave 5b's: the build
    // here prints nothing, and only the hash is pinned.
    for (test, conf, defines, hash) in [
        (
            "t19b8b-d-theme-options",
            "project = 'Fixture'\n",
            &["html_theme_options.x=1"][..],
            "30e40e96a60ae2c93fa0b369833efffc",
        ),
        (
            "t19b8b-d-theme-options-conf-dict",
            "project = 'Fixture'\nhtml_theme_options = {'y': 2}\n",
            &["html_theme_options.x=1"][..],
            "783514e0a0aad882727fecbfbd177619",
        ),
        (
            "t19b8b-d-theme-options-two",
            "project = 'Fixture'\n",
            &["html_theme_options.x=1", "html_theme_options.y=2"][..],
            "783514e0a0aad882727fecbfbd177619",
        ),
    ] {
        let src = temp_source(test, &[("conf.py", conf), ("index.rst", "Title\n=====\n")]);
        let extra: Vec<&str> = defines.iter().flat_map(|define| ["-D", define]).collect();
        let (result, _, out) = sphinx_build_warnings(test, &src, &extra);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(buildinfo_config_hash(&out), hash, "{test}");
    }
}

/// An `-A name=value` is the dotted override `html_context.<name>`: over a
/// `conf.py` `html_context` that is no dict it crashes Sphinx 9.1.0 as a
/// dotted `-D` does, before any record, and after every `-D`, whatever the
/// command line's order. Probed (`t10a/a_over_list_context.out`).
#[test]
fn an_a_option_over_a_list_html_context_crashes_as_sphinx_does() {
    let list = "TypeError: list indices must be integers or slices, not str";
    let text = "TypeError: 'str' object does not support item assignment";
    let context = "project = 'Fixture'\nhtml_context = [1]\n";
    let with_copyright = format!("{context}copyright = 'x'\n");
    for (test, conf, extra, exception) in [
        ("t10a-a-list", context, &["-A", "a=b"][..], list),
        (
            "t10a-a-list-unknown-key",
            context,
            &["-D", "nope=1", "-A", "a=b"][..],
            list,
        ),
        (
            "t10a-a-list-after-d",
            with_copyright.as_str(),
            &["-A", "a=b", "-D", "copyright.x=1"][..],
            text,
        ),
    ] {
        assert_eq!(
            crash_stream(
                test,
                &[("conf.py", conf), ("index.rst", "Title\n=====\n")],
                &[],
                extra
            ),
            crash_report(None, exception, None),
            "{test}"
        );
    }
}

/// With no `conf.py` value, `-D source_suffix..md=markdown` makes the dict
/// that replaces the default, `{'.md': 'markdown'}` alone, so Sphinx 9.1.0
/// looks for the root document as `index.md` and stops
/// (`S/t19b8b/out/dotted.out`, `suffix-none`, `suffix-none-rst`).
#[test]
fn a_dotted_source_suffix_override_replaces_the_default() {
    for (test, define, root) in [
        (
            "t19b8b-d-source-suffix-unset",
            "source_suffix..md=markdown",
            "index.md",
        ),
        (
            "t19b8b-d-source-suffix-unset-rst",
            "source_suffix..txt=restructuredtext",
            "index.txt",
        ),
    ] {
        assert_eq!(
            crash_stream(
                test,
                &[
                    ("conf.py", "project = 'Fixture'\n"),
                    ("index.rst", "Title\n=====\n")
                ],
                &[],
                &["-D", define]
            ),
            root_document_error(&format!(
                "(<SRCDIR>/{root}). The master document must be within the source directory or \
                 a subdirectory of it."
            )),
            "{test}"
        );
    }
}

/// A dotted `-D` over a `conf.py` value that is no dict crashes Sphinx
/// 9.1.0's `Config.__init__` with a `TypeError` before anything else: no
/// override warning, no configuration record, and before `conf.py`'s
/// `setup()` and a `-D` bool Sphinx would reject (decision 13; the native
/// subcommand has no `-D`). Probed (`S/t19b8b/specs/dotted/`,
/// `out/dotted_*.out`, `out/dotted.out`).
#[test]
fn a_dotted_override_over_a_value_that_is_no_dict_exits_two() {
    let index = ("index.rst", "Title\n=====\n");
    let list = "TypeError: list indices must be integers or slices, not str";
    let item = |type_name: &str| {
        format!("TypeError: '{type_name}' object does not support item assignment")
    };
    for (test, conf, defines, exception) in [
        (
            "t19b8b-d-crash-suffix-list",
            "project = 'Fixture'\nsource_suffix = ['.rst']\nsource_encoding = 'latin-1'\n",
            &["nonexistent=1", "source_suffix..md=markdown"][..],
            list.to_string(),
        ),
        (
            "t19b8b-d-crash-suffix-str",
            "project = 'Fixture'\nsource_suffix = '.rst'\n",
            &["source_suffix..md=markdown"][..],
            item("str"),
        ),
        (
            "t19b8b-d-crash-exclude-list",
            "project = 'Fixture'\nexclude_patterns = ['_build']\n",
            &["exclude_patterns.x=1"][..],
            list.to_string(),
        ),
        (
            "t19b8b-d-crash-logo-none",
            "project = 'Fixture'\nhtml_logo = None\n",
            &["html_logo.x=1"][..],
            item("NoneType"),
        ),
        (
            "t19b8b-d-crash-unknown-float",
            "project = 'Fixture'\nfoo = 1.5\n",
            &["foo.x=1"][..],
            item("float"),
        ),
        (
            "t19b8b-d-crash-bad-bool-after",
            "project = 'Fixture'\nsource_suffix = ['.rst']\n",
            &["smartquotes=bogus", "source_suffix..md=markdown"][..],
            list.to_string(),
        ),
        (
            "t19b8b-d-crash-excludes-list",
            "project = 'Fixture'\nsmartquotes_excludes = ['html']\n",
            &["smartquotes_excludes.builders=x"][..],
            list.to_string(),
        ),
        (
            "t19b8b-d-crash-context-list",
            "project = 'Fixture'\nhtml_context = [1]\n",
            &["html_context.a=b"][..],
            list.to_string(),
        ),
    ] {
        let extra: Vec<&str> = defines.iter().flat_map(|define| ["-D", define]).collect();
        assert_eq!(
            crash_stream(test, &[("conf.py", conf), index], &[], &extra),
            crash_report(None, &exception, None),
            "{test}"
        );
    }
    assert_eq!(
        conf_crash_stream(
            "t19b8b-d-crash-before-setup",
            &[
                (
                    "conf.py",
                    "project = 'Fixture'\nsource_suffix = ['.rst']\ndef setup(app):\n    \
                     del app.config.rst_prolog\n"
                ),
                index
            ],
            &[],
            &["-D", "source_suffix..md=markdown"]
        ),
        crash_report(None, list, None)
    );
}

/// Sphinx's `Config.__init__` files every dotted `-D` into the raw
/// configuration before it reads a whole one, which it keeps apart
/// (`self._overrides`, `SP/sphinx/config.py:303-312`) and reads first: a
/// whole `-D` and a dotted `-D` of one name build with the whole value, in
/// either order, and the dotted one crashes on `conf.py`'s value alone.
/// Sphinx 9.1.0 prints nothing for the quiet rows and writes these hashes
/// (`S/t19b8b/fix1/cases.json`, `probe.fix.out`).
#[test]
fn a_whole_override_keeps_conf_py_apart_from_a_dotted_one() {
    let default = "bc9d5af5c9b6d45a25e31a5ff598283a";
    let title = "df7a1688b996f487bd7f77e74e779c5e";
    for (test, conf, defines, hash) in [
        (
            "t19b8b-d-whole-then-dotted",
            "project = 'Fixture'\n",
            &["html_title=T", "html_title.y=1"][..],
            title,
        ),
        (
            "t19b8b-d-dotted-then-whole",
            "project = 'Fixture'\n",
            &["html_title.y=1", "html_title=T"][..],
            title,
        ),
        (
            "t19b8b-d-whole-then-dotted-conf-dict",
            "project = 'Fixture'\nhtml_title = {'a': 1}\n",
            &["html_title=T", "html_title.y=1"][..],
            title,
        ),
        (
            "t19b8b-d-whole-then-dotted-master",
            "project = 'Fixture'\n",
            &["master_doc=index", "master_doc.x=1"][..],
            default,
        ),
        (
            "t19b8b-d-whole-then-dotted-theme",
            "project = 'Fixture'\n",
            &["html_theme=basic", "html_theme.x=1"][..],
            "95ad18c300fc9e671828c0164f18b02d",
        ),
    ] {
        let extra: Vec<&str> = defines.iter().flat_map(|define| ["-D", define]).collect();
        let out = quiet_build(test, conf, &extra);
        assert_eq!(buildinfo_config_hash(&out), hash, "{test}");
    }

    // The whole `source_suffix` wins: the root document is `index.txt`.
    for (test, defines) in [
        (
            "t19b8b-d-whole-then-dotted-suffix",
            ["source_suffix=.txt", "source_suffix..md=markdown"],
        ),
        (
            "t19b8b-d-dotted-then-whole-suffix",
            ["source_suffix..md=markdown", "source_suffix=.txt"],
        ),
    ] {
        let src = temp_source(
            test,
            &[
                ("conf.py", "project = 'Fixture'\n"),
                ("index.txt", "Title\n=====\n"),
            ],
        );
        let extra: Vec<&str> = defines.iter().flat_map(|define| ["-D", define]).collect();
        let (result, written, out) = sphinx_build_warnings(test, &src, &extra);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(written, "", "{test}");
        assert_eq!(buildinfo_config_hash(&out), default, "{test}");
    }

    let index = ("index.rst", "Title\n=====\n");
    for (test, conf, defines, exception) in [
        (
            "t19b8b-d-whole-then-dotted-conf-str",
            "project = 'Fixture'\nhtml_title = 'X'\n",
            &["html_title=T", "html_title.y=1"][..],
            "TypeError: 'str' object does not support item assignment",
        ),
        (
            "t19b8b-d-whole-then-dotted-suffix-conf-list",
            "project = 'Fixture'\nsource_suffix = ['.rst']\n",
            &["source_suffix=.txt", "source_suffix..md=markdown"][..],
            "TypeError: list indices must be integers or slices, not str",
        ),
    ] {
        let extra: Vec<&str> = defines.iter().flat_map(|define| ["-D", define]).collect();
        assert_eq!(
            crash_stream(test, &[("conf.py", conf), index], &[], &extra),
            crash_report(None, exception, None),
            "{test}"
        );
    }
}

/// Sphinx 9.1.0 refuses a whole `-D` value for a dict setting with
/// `cannot override dictionary config setting '<name>', ignoring (use
/// '<name>.key=value' to set individual elements)` for every setting whose
/// default is a dict, this crate's untyped `html_theme_options` too. It
/// logs it at the value's first read, which is the `repr(config)` of the
/// `config-inited` event: after the unknown-override warnings, in the
/// settings' registration order, before the first handler's record.
/// `-D output=x` names no setting Sphinx knows (`S/t19b8b/specs/pos2/`,
/// `out/pos2_*.out`).
#[test]
fn a_whole_dict_override_warns_where_sphinx_does() {
    let conf = "project = 'Fixture'\nsource_encoding = 'latin-1'\nhtml_logo = 'missing.png'\n\
                maximum_signature_line_length = 'x'\nprimary_domain = 'nope'\n";
    let src = temp_source(
        "t19b8b-d-whole-dict-order",
        &[
            ("conf.py", conf),
            ("index.rst", "Title\n=====\n\n.. nosuch::\n"),
        ],
    );
    let (result, written, _) = sphinx_build_warnings(
        "t19b8b-d-whole-dict-order",
        &src,
        &[
            "-D",
            "html_context=x",
            "-D",
            "nonexistent=1",
            "-D",
            "numfig_format=x",
            "-D",
            "smartquotes_excludes=y",
            "-D",
            "html_theme_options=z",
        ],
    );
    assert!(result.status.success(), "{}", stderr_of(&result));
    let refused = |name: &str| {
        format!(
            "WARNING: cannot override dictionary config setting '{name}', ignoring \
             (use '{name}.key=value' to set individual elements)\n"
        )
    };
    assert_eq!(
        srcdir_spelled(written.as_bytes(), &src),
        format!(
            "WARNING: unknown config value 'nonexistent' in override, ignoring\n{}{}{}{}\
             WARNING: Support for source encodings other than UTF-8 is deprecated and will be \
             removed in Sphinx 10. Please comment at \
             https://github.com/sphinx-doc/sphinx/issues/13665 if this causes a problem.\n\
             WARNING: logo file 'missing.png' does not exist\n\
             WARNING: The config value `maximum_signature_line_length' has type `str'; expected \
             `NoneType' or `int'.\n\
             WARNING: primary_domain 'nope' not found, ignored.\n\
             <SRCDIR>/index.rst:4: ERROR: Unknown directive type \"nosuch\".\n\n\
             .. nosuch:: [docutils]\n",
            refused("numfig_format"),
            refused("smartquotes_excludes"),
            refused("html_theme_options"),
            refused("html_context"),
        )
    );

    let plain = [
        ("conf.py", "project = 'Fixture'\n"),
        ("index.rst", "Title\n=====\n"),
    ];
    for (test, define, expected) in [
        (
            "t19b8b-d-whole-theme-options",
            "html_theme_options=x",
            refused("html_theme_options"),
        ),
        (
            "t19b8b-d-whole-output",
            "output=x",
            "WARNING: unknown config value 'output' in override, ignoring\n".to_string(),
        ),
    ] {
        let src = temp_source(test, &plain);
        let (result, written, _) = sphinx_build_warnings(test, &src, &["-D", define]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(written, expected, "{test}");
        assert_eq!(stderr_of(&result), expected, "{test}");
    }
}

/// A `-D` of any value Sphinx 9.1.0 registers, whether this crate reads it
/// or not, is taken, or refused with Sphinx's own record or error; only a
/// name no value and no extension has is unknown
/// (`S5b/plan5b2/probes/p01_confval_types.out`, D1, D2, D4 and D6; the
/// order of two errors and the override of `extensions`:
/// `S5b/t43/order.after.out`). Of a name given twice the last value counts,
/// at the first one's place (`S5b/t43/repeat.after.out`). Under an extension whose values this crate
/// does not know, a name it does not know is ignored with a NOTICE.
#[test]
fn a_registered_name_takes_an_override() {
    let run = |test: &str, conf: &str, defines: &[&str], extra: &[&str]| {
        let src = temp_source(test, &[("conf.py", conf), ("index.rst", "Title\n=====\n")]);
        let mut args: Vec<&str> = defines.iter().flat_map(|define| ["-D", define]).collect();
        args.extend_from_slice(extra);
        let (result, written) = warning_stream(&src, &out_dir(test), &args);
        (result.status.code(), written, stderr_of(&result))
    };
    let dict = |name: &str| {
        format!(
            "WARNING: cannot override dictionary config setting '{name}', ignoring \
             (use '{name}.key=value' to set individual elements)\n"
        )
    };
    let unsupported = |name: &str| {
        format!(
            "WARNING: cannot override config setting '{name}' with unsupported type, ignoring\n"
        )
    };
    for (test, defines, extra, status, expected) in [
        (
            "t43-d-registered",
            &["epub_copyright=E", "latex_engine=xelatex"][..],
            &["-W"][..],
            0,
            String::new(),
        ),
        (
            "t43-d-refused",
            &[
                "latex_elements=x",
                "epub_tocdepth=x",
                "epub_version=3",
                "epub_cover=a,b",
                "c_extra_keywords=x",
                "linkcheck_allowed_redirects=x",
                "nosuch=1",
            ],
            &[],
            0,
            [
                "WARNING: unknown config value 'nosuch' in override, ignoring\n",
                &unsupported("epub_version"),
                &unsupported("epub_cover"),
                "WARNING: invalid number 'x' for config value 'epub_tocdepth', ignoring\n",
                &dict("latex_elements"),
                &unsupported("linkcheck_allowed_redirects"),
                &unsupported("c_extra_keywords"),
            ]
            .concat(),
        ),
        (
            "t43-d-bool",
            &["man_show_urls=x"],
            &[],
            2,
            configuration_error("'man_show_urls' must be '0' or '1', got 'x'"),
        ),
        (
            "t43-d-two-bools",
            &["man_show_urls=x", "epub_tocdup=y"],
            &[],
            2,
            configuration_error("'epub_tocdup' must be '0' or '1', got 'y'"),
        ),
        (
            "t43-d-extensions-last",
            &[
                "autodoc_member_order=bysource",
                "intersphinx_mapping=x",
                "extensions=sphinx.ext.autodoc,sphinx.ext.intersphinx",
            ],
            &[],
            0,
            dict("intersphinx_mapping"),
        ),
        (
            "t43-d-bool-again",
            &["man_show_urls=x", "man_show_urls=1"],
            &["-W"],
            0,
            String::new(),
        ),
        (
            "t43-d-number-again",
            &["epub_tocdepth=x", "epub_tocdepth=5"],
            &["-W"],
            0,
            String::new(),
        ),
        (
            "t43-d-unknown-again",
            &["nosuch=1", "other=1", "nosuch=2"],
            &[],
            0,
            "WARNING: unknown config value 'nosuch' in override, ignoring\n\
             WARNING: unknown config value 'other' in override, ignoring\n"
                .to_string(),
        ),
    ] {
        let (code, written, stderr) = run(test, "", defines, extra);
        assert_eq!(code, Some(status), "{test}: {stderr}");
        assert_eq!(written, expected, "{test}");
        assert_eq!(stderr, expected, "{test}");
    }

    let conf = "extensions = ['sphinx_needs']\n";
    let (code, written, stderr) = run(
        "t43-d-unknown-extension",
        conf,
        &["needs_id_required=1"],
        &["-W"],
    );
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(written, "");
    assert_eq!(
        stderr,
        "NOTICE: -D needs_id_required: sphinx-ultra does not know the configuration values of \
         sphinx_needs; the override is ignored\n"
    );
}

/// `convert_overrides` gives a list setting `value.split(',')`
/// (`SP/sphinx/config.py:383-384`): an item keeps the space after a comma,
/// so `-D exclude_patterns=_build, drafts.rst` excludes `' drafts.rst'`,
/// which names no file, and `-D include_patterns=` is `['']`, which the
/// root-document check names. Sphinx 9.1.0's streams
/// (`S/t19b8b/specs/list/`, `out/list_*.out`).
#[test]
fn a_list_override_keeps_every_item_of_the_split() {
    let conf = ("conf.py", "project = 'Fixture'\n");
    let index = ("index.rst", "Title\n=====\n");
    let src = temp_source(
        "t19b8b-d-list-space",
        &[conf, index, ("drafts.rst", "Drafts\n======\n")],
    );
    let (result, written, _) = sphinx_build_warnings(
        "t19b8b-d-list-space",
        &src,
        &["-D", "exclude_patterns=_build, drafts.rst"],
    );
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(
        srcdir_spelled(written.as_bytes(), &src),
        "<SRCDIR>/drafts.rst: WARNING: document isn't included in any toctree [toc.not_included]\n"
    );

    let src = temp_source(
        "t19b8b-d-list-suppress-space",
        &[
            conf,
            ("index.rst", "Title\n=====\n\n.. toctree::\n\n   missing\n"),
        ],
    );
    let (result, written, _) = sphinx_build_warnings(
        "t19b8b-d-list-suppress-space",
        &src,
        &["-D", "suppress_warnings=ref.ref, toc.not_readable"],
    );
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(
        srcdir_spelled(written.as_bytes(), &src),
        "<SRCDIR>/index.rst:4: WARNING: toctree contains reference to nonexisting document \
         'missing' [toc.not_readable]\n"
    );

    assert_eq!(
        crash_stream(
            "t19b8b-d-list-empty",
            &[conf, index],
            &[],
            &["-D", "include_patterns="]
        ),
        root_document_error(
            "(<SRCDIR>/index.rst) because it is not included in the custom include_patterns = \
             ['']. Ensure that a pattern in include_patterns matches the master document."
        )
    );
}

/// Sphinx 9.1.0's `SphinxSmartQuotes.is_available` crashes on a
/// `smartquotes_excludes` it cannot read, as it reads the first document,
/// after the records Sphinx prints first (decision 13, both CLI modes):
/// `.get` raises `AttributeError` on a value that is no dict before any of
/// its tests, smart quotes on or off, and `check_confval_types` has warned
/// about its type; `in` raises `TypeError` on a key's value that is no
/// container where a test reaches it, and nowhere else. Probed
/// (`S/t19b8b/specs/sq/`, `out/sq_*.out`).
#[test]
fn a_smartquotes_excludes_sphinx_cannot_read_exits_two() {
    let index = (
        "index.rst",
        "Title\n=====\n\n\"Quoted\" -- text.\n\n.. nosuch::\n\nAfter |undefined|.\n",
    );
    let other = ("other.rst", "Other\n=====\n\n.. nosuch2::\n");
    let records = "<SRCDIR>/index.rst:6: ERROR: Unknown directive type \"nosuch\".\n\n\
                   .. nosuch:: [docutils]\n\
                   <SRCDIR>/index.rst:8: ERROR: Undefined substitution referenced: \
                   \"undefined\". [docutils]\n";
    let logo = "WARNING: logo file 'missing.png' does not exist\n";
    let conf =
        |value: &str, smartquotes: bool| {
            format!(
            "project = 'Fixture'\nhtml_logo = 'missing.png'\nsmartquotes_excludes = {value}\n{}",
            if smartquotes { "" } else { "smartquotes = False\n" }
        )
        };
    let mut rows = Vec::new();
    for (value, type_name) in [
        ("['html']", "list"),
        ("('html',)", "tuple"),
        ("'x'", "str"),
        ("None", "NoneType"),
        ("1", "int"),
    ] {
        for smartquotes in [true, false] {
            rows.push((
                conf(value, smartquotes),
                format!(
                    "{logo}WARNING: The config value `smartquotes_excludes' has type \
                     `{type_name}'; expected `dict'.\n{records}{}",
                    crash_report(
                        None,
                        &format!("AttributeError: '{type_name}' object has no attribute 'get'"),
                        Some("<SRCDIR>/index.rst")
                    )
                ),
            ));
        }
    }
    for (value, type_name) in [
        ("{'builders': None}", "NoneType"),
        ("{'builders': True}", "bool"),
        ("{'languages': 3}", "int"),
        ("{'languages': 1.5}", "float"),
    ] {
        rows.push((
            conf(value, true),
            format!(
                "{logo}{records}{}",
                crash_report(
                    None,
                    &format!("TypeError: argument of type '{type_name}' is not iterable"),
                    Some("<SRCDIR>/index.rst")
                )
            ),
        ));
    }
    for (number, (conf, expected)) in rows.iter().enumerate() {
        let test = format!("t19b8b-sq-crash-{number}");
        let files = [("conf.py", conf.as_str()), index, other];
        assert_eq!(&crash_stream(&test, &files, &[], &[]), expected, "{conf}");
        assert_eq!(
            &native_crash_stream(&format!("{test}-native"), &files, &[]),
            expected,
            "{conf} native"
        );
    }

    // Where no test reaches the value, Sphinx builds.
    let built = format!(
        "{logo}{records}<SRCDIR>/other.rst:4: ERROR: Unknown directive type \"nosuch2\".\n\n\
         .. nosuch2:: [docutils]\n\
         <SRCDIR>/other.rst: WARNING: document isn't included in any toctree [toc.not_included]\n"
    );
    for (number, conf) in [
        conf("{'builders': None}", false),
        conf("{'languages': 3}", false),
        conf("{'builders': ['html'], 'languages': 3}", true),
        conf("{'builders': 'dirhtml', 'languages': 3}", true),
    ]
    .iter()
    .enumerate()
    {
        let test = format!("t19b8b-sq-built-{number}");
        let src = temp_source(&test, &[("conf.py", conf.as_str()), index, other]);
        let (result, written, _) = sphinx_build_warnings(&test, &src, &[]);
        assert!(result.status.success(), "{conf}: {}", stderr_of(&result));
        assert_eq!(srcdir_spelled(written.as_bytes(), &src), built, "{conf}");
        // The native subcommand builds them too, with the same stream.
        let log = out_dir(&format!("{test}-native")).with_extension("w");
        let _ = std::fs::remove_file(&log);
        let native = build(
            &src,
            &out_dir(&format!("{test}-native")),
            &["-w", log.to_str().unwrap()],
        );
        assert_eq!(
            native.status.code(),
            Some(0),
            "{conf}: {}",
            stderr_of(&native)
        );
        assert_eq!(
            srcdir_spelled(&std::fs::read(&log).unwrap(), &src),
            built,
            "{conf} native"
        );
    }
}

// ---------------------------------------------------------------------------
// rst_prolog and rst_epilog (wave 5a T17b)
// ---------------------------------------------------------------------------

/// An `rst_prolog` this crate's `conf.py` reader cannot evaluate — here an
/// f-string, which Python formats and this reader, which runs no Python,
/// cannot — is a fatal configuration error naming the key, never dropped:
/// the prolog is read before every document, so a build without it would
/// read every document differently from Sphinx. The report is the one a
/// configuration that fails to load gets, on stderr and in the `-w`
/// file, exit 2; it names the `-D` override that builds all the same
/// ([`a_d_override_rescues_an_unevaluable_rst_epilog`]).
#[test]
fn unevaluable_rst_prolog_is_a_configuration_error() {
    let src = temp_source(
        "t17b-unevaluable-prolog",
        &[
            (
                "conf.py",
                "project = 'P'\nversion = '1.0'\n\
                 rst_prolog = f\"\"\"\n.. |version| replace:: {version}\n\"\"\"\n",
            ),
            ("index.rst", "Title\n=====\n\nVersion |version|.\n"),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir("t17b-unevaluable-prolog"), &[]);
    assert_eq!(
        result.status.code(),
        Some(2),
        "stderr: {}",
        stderr_of(&result)
    );
    assert_eq!(
        written,
        "\nConfiguration error!\n\n    sphinx.errors.ConfigError: cannot evaluate rst_prolog \
         (conf.py, line 3: unsupported expression): sphinx-ultra reads conf.py without \
         running it, so rst_prolog and rst_epilog must be string literals; set it with \
         -D rst_prolog=... to build without editing conf.py\n"
    );
    assert_eq!(String::from_utf8(result.stderr).unwrap(), written);
}

/// A UTF-8 byte order mark opens conf.py: Python's tokenizer drops it, so
/// the first statement binds `rst_prolog` or `source_suffix` and Sphinx
/// 9.1.0 builds both projects with an empty stream (scratch
/// tfinal/fix1/item3/bom_prolog.out, bom_suffix.out).
#[test]
fn a_byte_order_mark_opening_conf_py_is_dropped() {
    let rows = [
        (
            "tfinal-bom-prolog",
            "\u{feff}rst_prolog = \".. |a| replace:: A\\n\"\n",
            ("index.rst", "T\n=\n\n|a| text\n"),
        ),
        (
            "tfinal-bom-suffix",
            "\u{feff}source_suffix = \".txt\"\n",
            ("index.txt", "T\n=\n\ntext\n"),
        ),
    ];
    for (test, conf, document) in rows {
        let src = temp_source(test, &[("conf.py", conf), document]);
        let (result, written) = warning_stream(&src, &out_dir(test), &[]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "{test}: {}",
            stderr_of(&result)
        );
        assert_eq!(written, "", "{test}");
        assert_eq!(stderr_of(&result), "", "{test}");
    }
}

/// An item named `source_suffix` of a plain dict literal (`html_context`)
/// is neither Sphinx's configuration nor the module's namespace: Sphinx
/// 9.1.0 builds with exit 0 and an empty stream, and so does sphinx-ultra,
/// which drops the statement with its notice outside the stream (scratch
/// tfinal/fix1/item5/ctx_item_suffix.out).
#[test]
fn an_item_of_a_plain_dict_named_like_a_key_builds() {
    let test = "tfinal-ctx-item-suffix";
    let src = temp_source(
        test,
        &[
            (
                "conf.py",
                "source_suffix = \".rst\"\nhtml_context = {\"display_github\": True}\n\
                 html_context[\"source_suffix\"] = source_suffix\n",
            ),
            ("index.rst", "T\n=\n\ntext\n"),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(written, "");
}

/// The native subcommand takes no `-D`, so its configuration error for an
/// `rst_epilog` the reader cannot evaluate names the sphinx-build form of
/// the command, which takes it; the exit status stays 1, and the form it
/// names builds. Sphinx 9.1.0 builds the project with exit 0 (it runs
/// conf.py); sphinx-ultra's native message is its own (scratch
/// tfinal/fix1/item2/native_unevaluable_epilog.out).
#[test]
fn the_native_configuration_error_names_the_form_that_takes_d() {
    let test = "tfinal-native-d-hint";
    let src = temp_source(
        test,
        &[
            (
                "conf.py",
                "import os\nversion = os.environ.get(\"V\", \"1.0\")\n\
                 rst_epilog = \".. |v| replace:: \" + version\n",
            ),
            ("index.rst", "Title\n=====\n\nText |v|.\n"),
        ],
    );
    let result = build(&src, &out_dir(test), &[]);
    assert_eq!(result.status.code(), Some(1), "{}", stderr_of(&result));
    let message = "Error: cannot evaluate rst_epilog (conf.py, line 3: trailing expression): \
                   sphinx-ultra reads conf.py without running it, so rst_prolog and rst_epilog \
                   must be string literals; run `sphinx-ultra SOURCEDIR OUTPUTDIR -D \
                   rst_epilog=...` (`sphinx-ultra build` takes no -D) to build without editing \
                   conf.py";
    let stderr = stderr_of(&result);
    assert!(
        stderr.lines().any(|line| line == message),
        "stderr: {stderr}"
    );
    // The form the message names.
    let (rescued, written) = warning_stream(
        &src,
        &out_dir(&format!("{test}-rescued")),
        &["-D", "rst_epilog=.. |v| replace:: 2.0"],
    );
    assert_eq!(rescued.status.code(), Some(0), "{}", stderr_of(&rescued));
    assert_eq!(written, "");
}

/// Sphinx never reads a value a `-D` override replaces, so a `-D` for an
/// `rst_epilog` this crate could not evaluate builds as Sphinx 9.1.0 does
/// with the same override: the epilog's record and the document's, exit
/// 0 (scratch `t17b-fix1/specs/d_rescue.json`). Without it, or with an
/// override of `rst_prolog` only, the configuration error names
/// `rst_epilog`.
#[test]
fn a_d_override_rescues_an_unevaluable_rst_epilog() {
    let src = temp_source(
        "t17b-d-rescue",
        &[
            (
                "conf.py",
                "project = 'P'\nversion = '1.0'\n\
                 rst_epilog = f\"\"\"\n.. |a| replace:: {version}\n\"\"\"\n",
            ),
            ("index.rst", "Index\n=====\n\nUses |a| and |b|.\n"),
        ],
    );
    let out = out_dir("t17b-d-rescue");
    let epilog = "rst_epilog=.. |a| replace:: A\n\n*unclosed epilog emphasis\n";
    let (result, written) = warning_stream(&src, &out, &["-D", epilog]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(
        written,
        "\
<rst_epilogue>:3: WARNING: Inline emphasis start-string without end-string. [docutils]
<SRCDIR>/index.rst:4: ERROR: Undefined substitution referenced: \"b\". [docutils]
"
    );

    let error = "\nConfiguration error!\n\n    sphinx.errors.ConfigError: cannot evaluate \
                 rst_epilog (conf.py, line 3: unsupported expression): sphinx-ultra reads \
                 conf.py without running it, so rst_prolog and rst_epilog must be string \
                 literals; set it with -D rst_epilog=... to build without editing conf.py\n";
    for extra in [&[][..], &["-D", "rst_prolog=.. |b| replace:: B"][..]] {
        let (result, written) = warning_stream(&src, &out, extra);
        assert_eq!(result.status.code(), Some(2), "{extra:?}");
        assert_eq!(written, error, "{extra:?}");
    }
}

/// An assignment to an attribute of Sphinx's configuration goes through
/// `Config.__setattr__` into the instance's `__dict__`, which Python reads
/// before `Config.__getattr__` ever takes a `-D` override: Sphinx 9.1.0
/// reads `app.config.rst_prolog = ...` in `setup(app)` over `-D
/// rst_prolog=...`, and `config.rst_epilog += ...` in a `config-inited`
/// handler extends the override as it extends `conf.py`'s value, exit 0
/// with and without the override (scratch `t17b-fix2/specs/attr_setup*`,
/// `attr_inited_lit*`). So it does when the statement binds the name as
/// well, in a chained assignment or a one-line `for` body
/// (`t17b-fix3/specs/chain_local_attr*`, `chain_global_attr*`,
/// `for_body_attr*`), and for an item of the configuration, which
/// `Config.__setitem__` sets as an attribute, and a `setattr` call
/// (`item_setup*`, `setattr_setup*`); a `del` of the attribute in
/// `setup(app)` crashes Sphinx, which
/// [`a_config_value_deleted_in_setup_exits_two`] pins. This crate
/// evaluates none of them, so each is the configuration error with the
/// override as without it,
/// naming the line of the binding no override replaces, and the error
/// offers no `-D`. A function's `global` binding of the module's name, or
/// an item of `globals()`, is not such a binding: `Config.__getattr__`
/// takes the override before the namespace that binding changes, and the
/// override builds as Sphinx does (`t17b-fix2/specs/global_setup_D.json`,
/// `t17b-fix3/specs/globals_setup_D.json`). An item of `vars()` in a
/// function binds nothing, and the build reads no prolog, as Sphinx's
/// (`vars_setup.json`).
#[test]
fn an_attribute_binding_is_fatal_even_with_a_d_override() {
    let index = ("index.rst", "T\n=\n\nText |a| |b|.\n");
    let attribute = "an assignment to an attribute of that name";
    let cases = [
        (
            "t17b-attr-setup",
            "extensions = []\ndef setup(app):\n    \
             app.config.rst_prolog = '.. |a| replace:: A\\n'\n",
            "rst_prolog",
            3,
            attribute,
        ),
        (
            "t17b-attr-inited",
            "extensions = []\nrst_epilog = '.. |c| replace:: C\\n'\n\
             def f(app, config):\n    config.rst_epilog += '.. |a| replace:: A\\n'\n\
             def setup(app):\n    app.connect('config-inited', f)\n",
            "rst_epilog",
            4,
            attribute,
        ),
        // After a binding of the key an override replaces, which neither
        // hides the attribute's nor is reported before it
        // (`mixed_top_attr*.json`: Sphinx reads the attribute's, exit 0).
        (
            "t17b-attr-after-top",
            "extensions = []\nx = 'C'\nrst_prolog = f'.. |c| replace:: {x}\\n'\n\
             def setup(app):\n    app.config.rst_prolog = '.. |a| replace:: A\\n'\n",
            "rst_prolog",
            5,
            attribute,
        ),
        (
            "t17b-chain-local-attr",
            "extensions = []\ndef setup(app):\n    \
             rst_prolog = app.config.rst_prolog = '.. |a| replace:: A\\n'\n",
            "rst_prolog",
            3,
            attribute,
        ),
        // The `global` binding on the same line is one an override
        // replaces; the attribute's is reported.
        (
            "t17b-chain-global-attr",
            "extensions = []\ndef setup(app):\n    global rst_prolog\n    \
             rst_prolog = app.config.rst_prolog = '.. |a| replace:: A\\n'\n",
            "rst_prolog",
            4,
            attribute,
        ),
        (
            "t17b-for-body-attr",
            "extensions = []\ndef setup(app):\n    \
             for rst_prolog in ['.. |a| replace:: A\\n']: app.config.rst_prolog = rst_prolog\n",
            "rst_prolog",
            3,
            attribute,
        ),
        (
            "t17b-item-setup",
            "extensions = []\ndef setup(app):\n    \
             app.config['rst_prolog'] = '.. |a| replace:: A\\n'\n",
            "rst_prolog",
            3,
            "an assignment to an item of that name",
        ),
        (
            "t17b-setattr-setup",
            "extensions = []\ndef setup(app):\n    \
             setattr(app.config, 'rst_prolog', '.. |a| replace:: A\\n')\n",
            "rst_prolog",
            3,
            "a setattr call with that name",
        ),
    ];
    for (name, conf, key, line, reason) in cases {
        let src = temp_source(name, &[("conf.py", conf), index]);
        let out = out_dir(name);
        let error = format!(
            "\nConfiguration error!\n\n    sphinx.errors.ConfigError: cannot evaluate {key} \
             (conf.py, line {line}: {reason}): sphinx-ultra reads conf.py without running it, \
             so rst_prolog and rst_epilog must be string literals; conf.py changes an attribute \
             or item of that name, which a -D {key}=... override does not replace, so edit \
             conf.py\n"
        );
        let override_ = format!("{key}=.. |b| replace:: B\n");
        for extra in [&["-D", override_.as_str()][..], &[][..]] {
            let (result, written) = warning_stream(&src, &out, extra);
            assert_eq!(
                result.status.code(),
                Some(2),
                "{name} {extra:?}: {}",
                stderr_of(&result)
            );
            assert_eq!(written, error, "{name} {extra:?}");
            // After the reader's notices of the statements it dropped.
            assert!(
                srcdir_spelled(&result.stderr, &src).ends_with(&error),
                "{name} {extra:?}: {}",
                stderr_of(&result)
            );
        }
    }

    let undefined = |name: &str| {
        format!("<SRCDIR>/index.rst:4: ERROR: Undefined substitution referenced: \"{name}\". [docutils]\n")
    };
    let override_ = ["-D", "rst_prolog=.. |b| replace:: B\n"];
    let boundaries = [
        (
            "t17b-global-setup",
            "extensions = []\ndef setup(app):\n    global rst_prolog\n    \
             rst_prolog = '.. |a| replace:: A\\n'\n",
            &override_[..],
            undefined("a"),
        ),
        (
            "t17b-globals-setup",
            "extensions = []\ndef setup(app):\n    \
             globals()['rst_prolog'] = '.. |a| replace:: A\\n'\n",
            &override_[..],
            undefined("a"),
        ),
        (
            "t17b-vars-setup",
            "extensions = []\ndef setup(app):\n    \
             vars()['rst_prolog'] = '.. |a| replace:: A\\n'\n",
            &[][..],
            undefined("a") + &undefined("b"),
        ),
    ];
    for (name, conf, extra, expected) in boundaries {
        let src = temp_source(name, &[("conf.py", conf), index]);
        let (result, written) = warning_stream(&src, &out_dir(name), extra);
        assert!(result.status.success(), "{name}: {}", stderr_of(&result));
        assert_eq!(written, expected, "{name}");
    }
}

/// A statement that binds `rst_epilog` and another name is the
/// configuration error for the key, and the reader drops what else it
/// binds, as it drops any statement it cannot read: with a `-D` override
/// that lifts the error, the build reads the override as Sphinx 9.1.0
/// does, and the dropped `html_title` still gets its notice, as the next
/// line's `html_short_title` does (scratch `t17b-fix3/specs/chain_title*`).
/// Without the override, the notice comes before the error.
#[test]
fn a_statement_binding_rst_epilog_and_another_name_notices_the_other() {
    let src = temp_source(
        "t17b-chain-title",
        &[
            (
                "conf.py",
                "project = 'P'\nhtml_title = rst_epilog = f'{project} docs'\n\
                 html_short_title = f'{project}'\n",
            ),
            ("index.rst", "T\n=\n\nText |a| |b|.\n"),
        ],
    );
    let out = out_dir("t17b-chain-title");
    // The reader's notices name `conf.py` by the path the build was given.
    let notice = "conf.py:2: unsupported statement dropped: \
                  html_title = rst_epilog = f'{project} docs'\n";
    let short_title = "conf.py:3: sphinx-ultra cannot evaluate html_short_title; the build \
                       uses Sphinx's default for it; set the value with -D \
                       html_short_title=<value>\n";

    let (result, written) = warning_stream(&src, &out, &["-D", "rst_epilog=.. |b| replace:: B\n"]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(
        written,
        "<SRCDIR>/index.rst:4: ERROR: Undefined substitution referenced: \"a\". [docutils]\n"
    );
    let stderr = stderr_of(&result);
    let at = |text: &str| {
        stderr
            .find(text)
            .unwrap_or_else(|| panic!("{text}: {stderr}"))
    };
    assert!(at(notice) < at(short_title), "{stderr}");

    let (result, written) = warning_stream(&src, &out, &[]);
    assert_eq!(
        result.status.code(),
        Some(2),
        "stderr: {}",
        stderr_of(&result)
    );
    let error = "\nConfiguration error!\n\n    sphinx.errors.ConfigError: cannot evaluate \
                 rst_epilog (conf.py, line 2: an assignment it cannot evaluate): sphinx-ultra \
                 reads conf.py without running it, so rst_prolog and rst_epilog must be string \
                 literals; set it with -D rst_epilog=... to build without editing conf.py\n";
    assert_eq!(written, error);
    let stderr = stderr_of(&result);
    assert!(
        stderr.contains(notice) && stderr.ends_with(error),
        "{stderr}"
    );
}

/// A backslash that ends a line of a string literal removes the line
/// break, as Python reads it: the epilog opens with its substitution
/// definition, and Sphinx 9.1.0 prints nothing (scratch `t17b/esc`).
#[test]
fn an_escaped_line_break_in_rst_epilog_is_removed() {
    let src = temp_source(
        "t17b-esc",
        &[
            (
                "conf.py",
                "project = 'P'\nrst_epilog = \"\"\"\\\n.. |a| replace:: A\n\"\"\"\n",
            ),
            ("index.rst", "T\n=\n\nText |a|.\n"),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir("t17b-esc"), &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, "");
}

/// A true `rst_prolog` or `rst_epilog` that is no `str` crashes Sphinx
/// 9.1.0 (decision 13): `check_confval_types` warns about its type, and
/// the reader raises `AttributeError` on its `splitlines` as it decorates
/// the first document it reads (`a`, of `a`, `b` and `index`), before any
/// of its records: exit 2, nothing on stdout under `-q`, and the same
/// stream on stderr and in the `-w` file (scratch
/// `t17b-fix1/specs/crash_*.json`, `stdout/so.out`; Sphinx `-j 1`).
#[test]
fn a_true_mistyped_prolog_or_epilog_crashes_the_first_read() {
    let documents = [
        (
            "index.rst",
            "Index\n=====\n\n.. toctree::\n\n   a\n   b\n\nText :nope:`x`.\n",
        ),
        ("a.rst", "A\n=\n\nText :nope:`y`.\n"),
        ("b.rst", "B\n=\n\nText.\n"),
    ];
    for (test, conf, key, type_name) in [
        ("t17b-crash-int", "rst_prolog = 1\n", "rst_prolog", "int"),
        (
            "t17b-crash-bool",
            "rst_prolog = True\n",
            "rst_prolog",
            "bool",
        ),
        (
            "t17b-crash-list",
            "rst_epilog = ['x']\n",
            "rst_epilog",
            "list",
        ),
        (
            "t17b-crash-dict",
            "rst_epilog = {'a': 1}\n",
            "rst_epilog",
            "dict",
        ),
    ] {
        let conf = format!("project = 'P'\n{conf}");
        let mut files = vec![("conf.py", conf.as_str())];
        files.extend(documents);
        let src = temp_source(test, &files);
        let out = out_dir(test);
        let log = out.with_extension("w");
        let result = bin()
            .arg(&src)
            .arg(&out)
            .args(["-q", "-w"])
            .arg(&log)
            .output()
            .expect("binary should run");
        assert_eq!(
            result.status.code(),
            Some(2),
            "{test}: {}",
            stderr_of(&result)
        );
        assert_eq!(result.stdout, b"", "{test}");
        let written = srcdir_spelled(&std::fs::read(&log).unwrap(), &src);
        assert_eq!(srcdir_spelled(&result.stderr, &src), written, "{test}");
        assert_eq!(
            written,
            format!(
                "WARNING: The config value `{key}' has type `{type_name}'; expected `str'.\n{}",
                crash_report(
                    None,
                    &format!("AttributeError: '{type_name}' object has no attribute 'splitlines'"),
                    Some("<SRCDIR>/a.rst")
                )
            ),
            "{test}"
        );
    }

    // The records Sphinx logs before it, the configuration's and the
    // first document's default role's, print first (scratch
    // `t17b-fix1/specs/crash_default_role3.json`).
    let conf = "project = 'P'\nhtml_logo = 'missing.png'\ndefault_role = 'nope'\nrst_prolog = 1\n";
    let mut files = vec![("conf.py", conf)];
    files.extend(documents);
    assert_eq!(
        crash_stream("t17b-crash-after-records", &files, &[], &[]),
        format!(
            "WARNING: logo file 'missing.png' does not exist\n\
             WARNING: The config value `rst_prolog' has type `int'; expected `str'.\n\
             <SRCDIR>/a.rst: WARNING: default role nope not found\n{}",
            crash_report(
                None,
                "AttributeError: 'int' object has no attribute 'splitlines'",
                Some("<SRCDIR>/a.rst")
            )
        )
    );
}

/// A hyperlink target's location is docutils' `abs_line_number()`, its
/// line in the decorated input, so `rst_prolog`'s lines and the blank line
/// after them move it down: Sphinx 9.1.0 (`-q -w`, `-j 1`, scratch
/// `t17b/specs/a1_e2e.json`) prints the target on `index.rst` line 4 at
/// line 6, and the duplicate label on `z.rst` line 6 at line 8 (wave 5a
/// final review A1).
#[test]
fn explicit_target_lines_count_the_prolog() {
    let src = temp_source(
        "t17b-target-lines",
        &[
            (
                "conf.py",
                "project = 'P'\nrst_prolog = '.. |p| replace:: P\\n'\n",
            ),
            (
                "index.rst",
                "Title\n=====\n\n.. _x: y_\n\n.. toctree::\n\n   a\n   z\n",
            ),
            ("a.rst", ".. _dup:\n\nA\n=\n\nText.\n"),
            ("z.rst", "Z\n=\n\nText.\n\n.. _dup:\n"),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir("t17b-target-lines"), &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(
        written,
        "\
<SRCDIR>/index.rst:6: ERROR: Indirect hyperlink target \"x\" (id=\"x\") refers to target \"y\", which does not exist. [docutils]
<SRCDIR>/z.rst:8: WARNING: duplicate label dup, other instance in <SRCDIR>/a.rst
"
    );
}

/// Sphinx reads the first document of each read before any other has
/// registered a role, so only that document's leading field-marker lines,
/// which come before `rst_prolog`, miss the prolog's role: `a` on a cold
/// build, and `b`, the one document a warm build re-reads, once `b` is
/// touched (Sphinx 9.1.0, `-q`, cold then warm, scratch `t17b/incr`).
#[test]
fn the_first_document_read_misses_the_prolog_roles_in_its_field_lines() {
    let src = temp_source(
        "t17b-first-read",
        &[
            (
                "conf.py",
                "project = 'P'\nrst_prolog = '.. role:: red\\n'\n",
            ),
            ("index.rst", "Index\n=====\n\n.. toctree::\n\n   a\n   b\n"),
            ("a.rst", ":author: :red:`me`\n\nA\n=\n\nText.\n"),
            ("b.rst", ":author: :red:`me`\n\nB\n=\n\nText.\n"),
        ],
    );
    let records = |doc: &str| {
        format!(
            "<SRCDIR>/{doc}.rst:1: ERROR: Unknown interpreted text role \"red\". [docutils]\n\
             <SRCDIR>/{doc}.rst:1: WARNING: Bibliographic field \"author\"\n\
             must contain a single <paragraph>, not a <paragraph>. [docutils]\n"
        )
    };
    let out = out_dir("t17b-first-read");
    let (result, written) = warning_stream(&src, &out, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, records("a"), "cold");
    touch(&src.join("b.rst"));
    let (result, written) = warning_stream(&src, &out, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, records("b"), "warm, b touched");
}

// ---------------------------------------------------------------------------
// The conf.py reader's scopes and annotations (wave 5a T19b1)
// ---------------------------------------------------------------------------

/// A native `build` of `src`, canonicalized, into `out` with a `-w` file:
/// the run, and the file's text with the source directory spelled
/// `<SRCDIR>/`.
fn native_warning_stream(src: &Path, out: &Path) -> (Output, String) {
    let src = sphinx_ultra::utils::canonicalize_simplified(src).unwrap();
    let log = out.with_extension("w");
    let _ = std::fs::remove_file(&log);
    let result = build(&src, out, &["-w", log.to_str().unwrap()]);
    let written = std::fs::read(&log).unwrap();
    (result, srcdir_spelled(&written, &src))
}

/// A statement in a `def` or a `class` body binds a local variable or a
/// class attribute, not the module's name, for every key: Sphinx 9.1.0
/// reads no `html_logo` that only `setup(app)` or a class body assigns,
/// and keeps the module's value, and the `source_suffix` that makes
/// `other.txt` a document, over a later local one, so it prints no record
/// about them (scratch `t17b-rr1/specs/generic_local.json`;
/// `t19b1/specs/generic_class.json`, `generic_local_after_top.json`,
/// `generic_local_dict.json`). A name the innermost `def` or `class`
/// declares `global` is the module's, and Sphinx warns about the missing
/// logo (`generic_global.json`, `generic_class_global.json`). The native
/// subcommand reads conf.py the same way.
#[test]
fn a_def_or_class_body_binds_a_conf_value_only_where_it_declares_it_global() {
    let logo = "WARNING: logo file 'missing.png' does not exist\n";
    let index = ("index.rst", "T\n=\n\nText.\n");
    let cases = [
        (
            "t19b1-generic-local",
            "extensions = []\ndef setup(app):\n    html_logo = 'missing.png'\n",
            "",
        ),
        (
            "t19b1-generic-class",
            "extensions = []\nclass C:\n    html_logo = 'missing.png'\n",
            "",
        ),
        (
            "t19b1-generic-local-after-top",
            "extensions = []\nhtml_logo = 'missing.png'\ndef setup(app):\n    \
             html_logo = 'other.png'\n",
            logo,
        ),
        (
            "t19b1-generic-global",
            "extensions = []\ndef setup(app):\n    global html_logo\n    \
             html_logo = 'missing.png'\n",
            logo,
        ),
        (
            "t19b1-generic-class-global",
            "extensions = []\nclass C:\n    global html_logo\n    html_logo = 'missing.png'\n",
            logo,
        ),
    ];
    for (name, conf, expected) in cases {
        let src = temp_source(name, &[("conf.py", conf), index]);
        let (result, written) = warning_stream(&src, &out_dir(name), &[]);
        assert!(result.status.success(), "{name}: {}", stderr_of(&result));
        assert_eq!(written, expected, "{name}");
        let native = format!("{name}-native");
        let (result, written) = native_warning_stream(&src, &out_dir(&native));
        assert!(result.status.success(), "{native}: {}", stderr_of(&result));
        assert_eq!(written, expected, "{native}");
    }

    let src = temp_source(
        "t19b1-generic-local-dict",
        &[
            (
                "conf.py",
                "extensions = []\n\
                 source_suffix = {'.txt': 'restructuredtext', '.rst': 'restructuredtext'}\n\
                 def setup(app):\n    source_suffix = {'.rst': 'restructuredtext'}\n",
            ),
            ("index.rst", "T\n=\n\n.. toctree::\n\n   other\n"),
            ("other.txt", "Other\n=====\n\nText.\n"),
        ],
    );
    let out = out_dir("t19b1-generic-local-dict");
    let (result, written) = warning_stream(&src, &out, &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, "");
    assert!(out.join("other.html").is_file());
    let out = out_dir("t19b1-generic-local-dict-native");
    let (result, written) = native_warning_stream(&src, &out);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, "");
    assert!(out.join("other.html").is_file());
}

/// An annotated assignment binds its target as a plain one does, for
/// every key: Sphinx 9.1.0 reads `rst_prolog: str = <literal>`, and reads
/// a `-D` override of the key over it, and warns about the logo
/// `html_logo: str = <literal>` names (scratch `t17b-rr3/specs/ann.json`,
/// `ann_D.json`; `t19b1/specs/generic_ann.json`). Its annotation binds
/// nothing, so the reader drops nothing and notices nothing: stderr is
/// the warning stream. The native subcommand reads conf.py the same way.
#[test]
fn an_annotated_assignment_binds_as_a_plain_one_does() {
    let undefined = |name: &str| {
        format!("<SRCDIR>/index.rst:4: ERROR: Undefined substitution referenced: \"{name}\". [docutils]\n")
    };
    let src = temp_source(
        "t19b1-ann",
        &[
            (
                "conf.py",
                "extensions = []\nrst_prolog: str = '.. |a| replace:: A\\n'\n",
            ),
            ("index.rst", "T\n=\n\nText |a| |b|.\n"),
        ],
    );
    let out = out_dir("t19b1-ann");
    for (extra, expected) in [
        (&[][..], undefined("b")),
        (
            &["-D", "rst_prolog=.. |b| replace:: B\n"][..],
            undefined("a"),
        ),
    ] {
        let (result, written) = warning_stream(&src, &out, extra);
        assert!(result.status.success(), "{extra:?}: {}", stderr_of(&result));
        assert_eq!(written, expected, "{extra:?}");
        assert_eq!(srcdir_spelled(&result.stderr, &src), written, "{extra:?}");
    }
    let (result, written) = native_warning_stream(&src, &out_dir("t19b1-ann-native"));
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, undefined("b"));

    let src = temp_source(
        "t19b1-generic-ann",
        &[
            (
                "conf.py",
                "extensions = []\nhtml_logo: str = 'missing.png'\n",
            ),
            ("index.rst", "T\n=\n\nText.\n"),
        ],
    );
    let logo = "WARNING: logo file 'missing.png' does not exist\n";
    let (result, written) = warning_stream(&src, &out_dir("t19b1-generic-ann"), &[]);
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, logo);
    assert_eq!(srcdir_spelled(&result.stderr, &src), written);
    let (result, written) = native_warning_stream(&src, &out_dir("t19b1-generic-ann-native"));
    assert!(result.status.success(), "stderr: {}", stderr_of(&result));
    assert_eq!(written, logo);
}

// ---------------------------------------------------------------------------
// The conf.py reader's logical lines through PEP 701 f-strings (wave 5a T19b1b)
// ---------------------------------------------------------------------------

/// The statements after a PEP 701 f-string read as Sphinx 9.1.0 reads
/// them: a `#` in a string a replacement field nests starts no comment
/// (scratch `t19b1/fix5/specs/fstring_hash_prolog.json`); a field spreads
/// over lines with a comment on each, one holding the f-string's quote
/// (`t19b1b/specs/call_lines_semi_prolog.json`,
/// `t19b1-rereview-r5/specs/r5_field_comment_quote_prolog.json`); and a `;`
/// before a quote a field nests splits the line as on its own
/// (`t19b1-rereview-r5/specs/r5_guard_*`). Sphinx defines `|a|` from the
/// prolog, and warns about the logo the generic spelling names: exit 0
/// and the same `-w` stream each time.
///
/// In the last two cases the prolog is bound in the f-string's own
/// statement, by an assignment expression after it and by a chained
/// assignment after a subscript it is the key of, where Sphinx 9.1.0
/// builds with the prolog, exit 0 and `|b|` undefined
/// (`t19b1b/fix2/specs/oos_*`; outputs in `t19b1b/fix2/out/probes-*.out`).
/// The reader finds the binding past the f-string, but evaluates neither
/// spelling, with the nested quote or without (`t19b1b/fix2/specs/ctl_*`):
/// the configuration error, exit 2, where the build went on without the
/// prolog before.
#[test]
fn statements_after_a_pep_701_fstring_read_as_sphinx_reads_them() {
    let undefined = |name: &str| {
        format!("<SRCDIR>/index.rst:4: ERROR: Undefined substitution referenced: \"{name}\". [docutils]\n")
    };
    let read = undefined("b");
    let logo = format!(
        "WARNING: logo file 'missing.png' does not exist\n{}{}",
        undefined("a"),
        undefined("b")
    );
    let cannot = |line: usize, reason: &str| {
        format!(
            "\nConfiguration error!\n\n    sphinx.errors.ConfigError: cannot evaluate rst_prolog \
             (conf.py, line {line}: {reason}): sphinx-ultra reads conf.py without running it, \
             so rst_prolog and rst_epilog must be string literals; set it with \
             -D rst_prolog=... to build without editing conf.py\n"
        )
    };
    let walrus = cannot(2, "an assignment expression");
    let chained = cannot(3, "an assignment it cannot evaluate");
    let cases = [
        (
            "t19b1b-fstring-hash-prolog",
            "extensions = []\nx = f\"{\"#\"}\"; rst_prolog = '.. |a| replace:: A\\n'\n",
            0,
            &read,
        ),
        (
            "t19b1b-call-lines-semi-prolog",
            "extensions = []\nx = f\"{max(1,  # one \"\n        2,  # two }\n        \
             3)  # three {\n}\"; rst_prolog = '.. |a| replace:: A\\n'\ny = 'q'\n",
            0,
            &read,
        ),
        (
            "t19b1b-field-comment-quote-prolog",
            "extensions = []\nx = f\"{1 # \"\n}\"; rst_prolog = '.. |a| replace:: A\\n'\n",
            0,
            &read,
        ),
        (
            "t19b1b-guard-import-semi-prolog",
            "extensions = []\nimport os; rst_prolog = '.. |a| replace:: A\\n'; \
             x = f\"{\"'\"}\"\ny = 1\n",
            0,
            &read,
        ),
        (
            "t19b1b-guard-after-semi-prolog",
            "extensions = []\nrst_prolog = '.. |a| replace:: A\\n'; x = f\"{\"'\"}\"\ny = 1\n",
            0,
            &read,
        ),
        (
            "t19b1b-guard-import-semi-generic",
            "extensions = []\nimport os; html_logo = 'missing.png'; x = f\"{\"'\"}\"\ny = 1\n",
            0,
            &logo,
        ),
        (
            "t19b1b-oos-walrus-after-nested-quote-prolog",
            "extensions = []\nx = [f\"{\"'\"}\",\n     (rst_prolog := '.. |a| replace:: A\\n')]\n",
            2,
            &walrus,
        ),
        (
            "t19b1b-oos-subscript-nested-quote-prolog",
            "extensions = []\nx = {}\nx[f\"{\"'\"}\"] = rst_prolog = '.. |a| replace:: A\\n'\n",
            2,
            &chained,
        ),
    ];
    for (name, conf, status, expected) in cases {
        let src = temp_source(
            name,
            &[("conf.py", conf), ("index.rst", "T\n=\n\nText |a| |b|.\n")],
        );
        let (result, written) = warning_stream(&src, &out_dir(name), &[]);
        assert_eq!(
            result.status.code(),
            Some(status),
            "{name}: {}",
            stderr_of(&result)
        );
        assert_eq!(&written, expected, "{name}");
    }
}

/// The `multiple files found` record of the T19b6 discovery projects
/// (`page.rst` and `page.txt` under `source_suffix = ['.rst', '.txt']`), in
/// this crate's spelling (a sorted list and a plain repr, T17c-38).
const T19B6_COLLISION: &str = "WARNING: multiple files found for the document \"page\": page.rst, \
                               page.txt\nUse '<SRCDIR>/page.rst' for the build.\n";

/// The record `sphinx.ext.intersphinx` logs at `builder-inited` for the
/// T19b6 projects' local `bad.inv`.
const T19B6_INVENTORY: &str = "WARNING: failed to reach any of the inventories with the following \
                               issues:\nunknown or unsupported inventory version: \
                               ValueError('invalid inventory header: Not a Sphinx inventory \
                               header')\n";

/// The `conf.py` of the T19b6 discovery projects: an intersphinx mapping
/// whose one inventory is a local file that is no inventory (`bad.inv`;
/// the base URL is never fetched), and two suffixes.
fn t19b6_conf(project: &str, extra: &str) -> String {
    format!(
        "project = '{project}'\nextensions = ['sphinx.ext.intersphinx']\n\
         intersphinx_mapping = {{'x': ('https://example.invalid/', 'bad.inv')}}\n\
         source_suffix = ['.rst', '.txt']\n{extra}"
    )
}

/// The files of the T19b6 discovery projects but `conf.py`.
const T19B6_FILES: [(&str, &str); 4] = [
    (
        "bad.inv",
        "Not a Sphinx inventory header\nsome other content\n",
    ),
    ("index.rst", "Index\n=====\n\n.. toctree::\n\n   page\n"),
    ("page.rst", "Page\n====\n"),
    ("page.txt", "Page txt\n========\n"),
];

/// T17c-23, 5a1-14: Sphinx discovers while it sets its application up when
/// its environment is fresh (no pickle, `-E`), before `builder-inited`
/// loads the inventories, and again in `Builder.read()`, after them, on
/// every build. `multiple files found` is logged `once=True`, so it prints
/// at the first discovery: before the inventory record on a fresh build,
/// after it on a build that loads the environment, a configuration change
/// included (Sphinx loads its pickle and marks it `CONFIG_CHANGED`).
//
// oracle: Sphinx 9.1.0, the four builds of S/t19b6/specs/order.json
//   (S/t19b6/order.base.out).
#[test]
fn discovery_records_fall_where_sphinx_discovers() {
    let conf = t19b6_conf("p", "");
    let mut files = vec![("conf.py", conf.as_str())];
    files.extend(T19B6_FILES);
    let src = temp_source("t19b6-order", &files);
    let out = out_dir("t19b6-order");
    let fresh = format!("{T19B6_COLLISION}{T19B6_INVENTORY}");
    let loaded = format!("{T19B6_INVENTORY}{T19B6_COLLISION}");
    for (build, extra, expected) in [
        ("fresh", &[][..], &fresh),
        ("warm", &[][..], &loaded),
        ("-E", &["-E"][..], &fresh),
        ("warm after -E", &[][..], &loaded),
    ] {
        let (result, written) = warning_stream(&src, &out, extra);
        assert!(result.status.success(), "{build}: {}", stderr_of(&result));
        assert_eq!(&written, expected, "{build}");
    }
    std::fs::write(src.join("conf.py"), t19b6_conf("q", "")).unwrap();
    let (result, written) = warning_stream(&src, &out, &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(written, loaded, "configuration change");
}

/// The T19b6 discovery project with `extra` appended to its `conf.py`,
/// built into `out`: the build's exit status and its warning stream.
fn t19b6_build(src: &Path, out: &Path, extra_conf: &str, args: &[&str]) -> (Option<i32>, String) {
    std::fs::write(src.join("conf.py"), t19b6_conf("p", extra_conf)).unwrap();
    let (result, written) = warning_stream(src, out, args);
    (result.status.code(), written)
}

/// T17c-22, T17c-28 (D4): Sphinx's discovery crashes (decision 13) where
/// that discovery runs: a fresh environment's before `builder-inited`
/// loads the inventories, a loaded one's after it. `find_files` joins
/// `exclude_patterns + templates_path + get_asset_paths()` first, so its
/// `TypeError` comes before the `source_suffix` one; `get_matching_files`
/// then iterates `include_patterns`. A `templates_path` Python cannot take
/// `len()` of crashes the HTML builder's `init()` before `builder-inited`,
/// which only a loaded environment reaches (a fresh one's discovery
/// crashes first). Each crash follows the configuration's type warning.
//
// oracle: Sphinx 9.1.0, S/t19b6/specs/{excl_tuple,ss_crash,both,tmpl_None,
//   tmpl_str}.json and S/t19b6/specs/l_incl_{None,bytes}.json (the
//   `loaded` and `-E` builds; S/t19b6/out/base/, S/t19b6/out/loaded/).
#[test]
fn discovery_crashes_fall_where_sphinx_discovers() {
    let tuple_warning = "WARNING: The config value `exclude_patterns' has type `tuple'; expected \
                         `str'.\n";
    let concat = crash_report(
        None,
        "TypeError: can only concatenate tuple (not \"list\") to tuple",
        None,
    );
    let suffix = crash_report(
        None,
        "TypeError: endswith first arg must be str or a tuple of str, not int",
        None,
    );
    let none_warning =
        "WARNING: The config value `templates_path' has type `NoneType'; expected `list'.\n";
    let include_warning =
        "WARNING: The config value `include_patterns' has type `NoneType'; expected `str'.\n";
    let bytes_warning =
        "WARNING: The config value `include_patterns' has type `bytes'; expected `str'.\n";
    let cases = [
        (
            "t19b6-crash-exclude-tuple",
            "exclude_patterns = ('_build',)\n",
            format!("{tuple_warning}{concat}"),
            format!("{tuple_warning}{T19B6_INVENTORY}{concat}"),
        ),
        (
            "t19b6-crash-suffix",
            "source_suffix = ['.rst', 1]\n",
            suffix.clone(),
            format!("{T19B6_INVENTORY}{suffix}"),
        ),
        (
            "t19b6-crash-both",
            "source_suffix = ['.rst', 1]\nexclude_patterns = ('_build',)\n",
            format!("{tuple_warning}{concat}"),
            format!("{tuple_warning}{T19B6_INVENTORY}{concat}"),
        ),
        (
            "t19b6-crash-templates-none",
            "templates_path = None\n",
            format!(
                "{none_warning}{}",
                crash_report(
                    None,
                    "TypeError: can only concatenate list (not \"NoneType\") to list",
                    None
                )
            ),
            format!(
                "{none_warning}{}",
                crash_report(
                    None,
                    "TypeError: object of type 'NoneType' has no len()",
                    None
                )
            ),
        ),
        (
            "t19b6-crash-templates-str",
            "templates_path = '_x'\n",
            format!(
                "WARNING: The config value `templates_path' has type `str'; expected \
                 `list'.\n{}",
                crash_report(
                    None,
                    "TypeError: can only concatenate list (not \"str\") to list",
                    None
                )
            ),
            format!(
                "WARNING: The config value `templates_path' has type `str'; expected \
                 `list'.\n{T19B6_INVENTORY}{}",
                crash_report(
                    None,
                    "TypeError: can only concatenate list (not \"str\") to list",
                    None
                )
            ),
        ),
        (
            "t19b6-crash-include-none",
            "include_patterns = None\n",
            format!(
                "{include_warning}{}",
                crash_report(None, "TypeError: 'NoneType' object is not iterable", None)
            ),
            format!(
                "{include_warning}{T19B6_INVENTORY}{}",
                crash_report(None, "TypeError: 'NoneType' object is not iterable", None)
            ),
        ),
        (
            "t19b6-crash-include-bytes",
            "include_patterns = b'ab'\n",
            format!(
                "{bytes_warning}{}",
                crash_report(None, "TypeError: object of type 'int' has no len()", None)
            ),
            format!(
                "{bytes_warning}{T19B6_INVENTORY}{}",
                crash_report(None, "TypeError: object of type 'int' has no len()", None)
            ),
        ),
    ];
    for (test, extra, fresh, loaded) in cases {
        let mut files = vec![];
        files.extend(T19B6_FILES);
        let src = temp_source(test, &files);
        let out = out_dir(test);
        let (status, written) = t19b6_build(&src, &out, extra, &[]);
        assert_eq!((status, written), (Some(2), fresh.clone()), "{test}: fresh");

        let out = out_dir(&format!("{test}-loaded"));
        let (status, _) = t19b6_build(&src, &out, "", &[]);
        assert_eq!(status, Some(0), "{test}: the build before");
        let (status, written) = t19b6_build(&src, &out, extra, &[]);
        assert_eq!((status, written), (Some(2), loaded), "{test}: loaded");
        let (status, written) = t19b6_build(&src, &out, extra, &["-E"]);
        assert_eq!((status, written), (Some(2), fresh), "{test}: -E");
    }

    // The native subcommand crashes alike.
    let conf = t19b6_conf("p", "exclude_patterns = ('_build',)\n");
    let mut files = vec![("conf.py", conf.as_str())];
    files.extend(T19B6_FILES);
    assert_eq!(
        native_crash_stream("t19b6-crash-native", &files, &[]),
        format!("{tuple_warning}{concat}")
    );
}

/// Sets the Unix mode of `path`.
#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Paths whose Unix mode a test took away, given back when it ends, a
/// failing assertion included, so that its temporary tree can be removed.
#[cfg(unix)]
struct Locked(Vec<(PathBuf, u32)>);

#[cfg(unix)]
impl Locked {
    /// Sets each path's mode to its first, and its second back on drop.
    fn new(paths: &[(PathBuf, u32, u32)]) -> Self {
        for (path, mode, _) in paths {
            set_mode(path, *mode);
        }
        Locked(
            paths
                .iter()
                .map(|(path, _, back)| (path.clone(), *back))
                .collect(),
        )
    }
}

#[cfg(unix)]
impl Drop for Locked {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        for (path, mode) in &self.0 {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(*mode));
        }
    }
}

/// Whether the test can read `path` despite its mode: it runs as root.
#[cfg(unix)]
fn reads_anyway(path: &Path) -> bool {
    std::fs::File::open(path).is_ok()
}

/// T17c-12: Sphinx skips a discovered file it cannot read (`os.access(R_OK)`
/// fails, a broken symbolic link included) and warns `Ignored unreadable
/// document %r.` at `location=docname`, the file's posix path relative to
/// the source directory in Python's repr (`SP/sphinx/project.py:80-91`).
/// The record has no `once`, so a fresh environment's two discoveries
/// print it twice. The location is `doc2path(docname)`: at the first
/// discovery the docname has no file yet, so it is
/// `<docname><source_suffix[0]>`; the second's records are held until the
/// read is done (`pending_warnings`), when an unreadable `page.rst` left
/// `page.txt` the document's file. Only an admitted file collides: an
/// unreadable `page.rst` leaves `page.txt` no collision.
//
// oracle: Sphinx 9.1.0, the four builds of S/t19b6/specs/unreadable_e2e.json
//   (S/t19b6/out/base/unreadable_e2e.out); the double record is the triage's
//   doubt on T17c-12 (plan.md section 8).
#[cfg(unix)]
#[test]
fn unreadable_documents_are_ignored_as_sphinx_ignores_them() {
    let sep = std::path::MAIN_SEPARATOR;
    let cafe = format!("zz{sep}café it's.rst");
    let deep = format!("sub{sep}deep.rst");
    let mut files = vec![
        ("conf.py", t19b6_conf("p", "")),
        (
            "bad.inv",
            "Not a Sphinx inventory header\nsome other content\n".to_string(),
        ),
        (
            "index.rst",
            "Index\n=====\n\n.. toctree::\n\n   page\n   b\n".to_string(),
        ),
        ("page.rst", "Page\n====\n".to_string()),
        ("page.txt", "Page txt\n========\n".to_string()),
        ("b.rst", "B\n=\n".to_string()),
        ("b.txt", "B\n=\n".to_string()),
        ("secret.rst", "S\n=\n".to_string()),
        ("alt.txt", "A\n=\n".to_string()),
    ];
    files.push((deep.as_str(), "D\n=\n".to_string()));
    files.push((cafe.as_str(), "C\n=\n".to_string()));
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
    let src = temp_source("t19b6-unreadable", &files);
    let locked: Vec<(PathBuf, u32, u32)> = [
        "secret.rst",
        "alt.txt",
        "page.rst",
        deep.as_str(),
        cafe.as_str(),
    ]
    .iter()
    .map(|name| (src.join(name), 0o000, 0o644))
    .collect();
    let _locked = Locked::new(&locked);
    std::os::unix::fs::symlink("nowhere.rst", src.join("broken.rst")).unwrap();
    if reads_anyway(&src.join("secret.rst")) {
        eprintln!("skipped: the test runs as root");
        return;
    }

    let unreadable = |page: &str| {
        format!(
            "<SRCDIR>/alt.rst: WARNING: Ignored unreadable document 'alt.txt'.\n\
             <SRCDIR>/broken.rst: WARNING: Ignored unreadable document 'broken.rst'.\n\
             <SRCDIR>/{page}: WARNING: Ignored unreadable document 'page.rst'.\n\
             <SRCDIR>/secret.rst: WARNING: Ignored unreadable document 'secret.rst'.\n\
             <SRCDIR>/sub{sep}deep.rst: WARNING: Ignored unreadable document 'sub/deep.rst'.\n\
             <SRCDIR>/zz{sep}café it's.rst: WARNING: Ignored unreadable document \"zz/café \
             it's.rst\".\n"
        )
    };
    let collision = "WARNING: multiple files found for the document \"b\": b.rst, b.txt\n\
                     Use '<SRCDIR>/b.rst' for the build.\n";
    // The first discovery's records, the collision among them in walk
    // order.
    let first = unreadable("page.rst").replacen(
        "<SRCDIR>/broken.rst",
        &format!("{collision}<SRCDIR>/broken.rst"),
        1,
    );
    let fresh = format!("{first}{T19B6_INVENTORY}{}", unreadable("page.txt"));
    let loaded = format!(
        "{T19B6_INVENTORY}{}",
        unreadable("page.txt").replacen(
            "<SRCDIR>/broken.rst",
            &format!("{collision}<SRCDIR>/broken.rst"),
            1,
        )
    );

    let out = out_dir("t19b6-unreadable");
    let mut outcomes = vec![];
    for extra in [&[][..], &[][..], &["-E"][..]] {
        let (result, written) = warning_stream(&src, &out, extra);
        outcomes.push((result.status.code(), written));
    }
    std::fs::write(src.join("conf.py"), t19b6_conf("q", "")).unwrap();
    let (result, written) = warning_stream(&src, &out, &[]);
    outcomes.push((result.status.code(), written));
    let expected = [&fresh, &loaded, &fresh, &loaded];
    for ((status, written), (build, expected)) in outcomes.into_iter().zip(
        ["fresh", "warm", "-E", "config change"]
            .iter()
            .zip(expected),
    ) {
        assert_eq!(status, Some(0), "{build}");
        assert_eq!(&written, expected, "{build}");
    }
    assert!(out.join("page.html").is_file(), "page.txt is the page");
}

/// T17c-31: `os.walk` skips a directory it cannot list, silently; one it
/// can list but not search yields its entries as files, which
/// `os.access` then cannot read: `Ignored unreadable document`, twice on a
/// fresh build and once on a warm one.
//
// oracle: Sphinx 9.1.0, S/t19b6/specs/udir_e2e.json
//   (S/t19b6/out/base/udir_e2e.out).
#[cfg(unix)]
#[test]
fn an_unreadable_directory_is_skipped_as_os_walk_skips_it() {
    let sep = std::path::MAIN_SEPARATOR;
    let locked_page = format!("locked{sep}a.rst");
    let noexec_page = format!("noexec{sep}b.rst");
    let noexec_file = format!("noexec{sep}c.txt");
    let src = temp_source(
        "t19b6-unreadable-dir",
        &[
            ("conf.py", "project = 'p'\n"),
            ("index.rst", "Index\n=====\n\n.. toctree::\n\n   z\n"),
            (locked_page.as_str(), "A\n=\n"),
            (noexec_page.as_str(), "B\n=\n"),
            (noexec_file.as_str(), "c\n"),
            ("z.rst", "Z\n=\n"),
        ],
    );
    let _locked = Locked::new(&[
        (src.join("locked"), 0o000, 0o755),
        (src.join("noexec"), 0o644, 0o755),
    ]);
    if std::fs::read_dir(src.join("locked")).is_ok() {
        eprintln!("skipped: the test runs as root");
        return;
    }
    let out = out_dir("t19b6-unreadable-dir");
    let record = format!(
        "<SRCDIR>/noexec{sep}b.rst: WARNING: Ignored unreadable document 'noexec/b.rst'.\n"
    );
    let mut outcomes = vec![];
    for _ in ["fresh", "warm"] {
        let (result, written) = warning_stream(&src, &out, &[]);
        outcomes.push((result.status.code(), written));
    }
    assert_eq!(
        outcomes,
        [(Some(0), record.repeat(2)), (Some(0), record.clone())]
    );
}

/// T17c-26: on any exception in `build()`, Sphinx unlinks
/// `environment.pickle` (`SP/sphinx/application.py:445-451`), so the build
/// after a failed one is fresh: it discovers before the inventories load
/// and reads every document again, repeating their records. A crash in a
/// document's read (decision 13), the root-document error, a loaded
/// environment's discovery crash and an input this crate cannot read
/// (`check_source_filetypes`' configuration error, where Sphinx reads the
/// documents before it and raises) fail the build that way. `-W` does not
/// (Sphinx 9.1.0 counts the warnings and exits 1 after a whole build), nor
/// a failure while Sphinx sets its application up, before `build()`: a
/// fresh environment's discovery crash under `-E`, or the HTML builder's
/// `init()` crash, leaves the environment the build before saved, which
/// the next build loads.
//
// oracle: Sphinx 9.1.0, S/t19b6/specs/failed.json, failed_E.json and
//   l_tmpl_None_again.json (S/t19b6/out/base/failed.out, failed_E.out,
//   S/t19b6/out/loaded/l_tmpl_None_again.out); the build after the
//   builder init crash: S/t19b6/fix1/init_crash_reread.json (.out, step 5);
//   the -E crash undone: S/t19b6/fix1/E_crash_undone.json (.out, steps 1-5).
#[test]
fn a_failed_build_leaves_the_next_one_fresh() {
    let b_record = "<SRCDIR>/b.rst:4: WARNING: Inline emphasis start-string without end-string. \
                    [docutils]\n";
    let fresh = format!("{T19B6_COLLISION}{T19B6_INVENTORY}{b_record}");
    let warm = format!("{T19B6_INVENTORY}{T19B6_COLLISION}");
    let src = temp_source(
        "t19b6-failed",
        &[
            ("conf.py", &t19b6_conf("p", "")),
            (
                "bad.inv",
                "Not a Sphinx inventory header\nsome other content\n",
            ),
            (
                "index.rst",
                "Index\n=====\n\n.. toctree::\n\n   page\n   b\n",
            ),
            ("page.rst", "Page\n====\n"),
            ("page.txt", "Page txt\n========\n"),
            ("b.rst", "B\n=\n\n*oops\n"),
        ],
    );
    let out = out_dir("t19b6-failed");
    let build = |extra_conf: &str, args: &[&str]| t19b6_build(&src, &out, extra_conf, args);

    assert_eq!(build("", &[]), (Some(0), fresh.clone()), "fresh");
    // A crash in a document's read.
    std::fs::write(src.join("crash.rst"), "C\n=\n\nPress :guilabel:`a&`.\n").unwrap();
    assert_eq!(
        build("", &[]),
        (
            Some(2),
            format!(
                "{warm}{}",
                crash_report(
                    None,
                    "IndexError: string index out of range",
                    Some("<SRCDIR>/crash.rst:4")
                )
            )
        ),
        "read crash"
    );
    std::fs::remove_file(src.join("crash.rst")).unwrap();
    assert_eq!(build("", &[]), (Some(0), fresh.clone()), "after the crash");
    assert_eq!(build("", &[]), (Some(0), warm.clone()), "warm");
    // The root-document error.
    assert_eq!(
        build("root_doc = 'nope'\n", &[]),
        (
            Some(2),
            format!(
                "{warm}{b_record}{}",
                root_document_error(
                    "(<SRCDIR>/nope.rst). The master document must be within the source \
                     directory or a subdirectory of it."
                )
            )
        ),
        "root error"
    );
    assert_eq!(
        build("", &[]),
        (Some(0), fresh.clone()),
        "after the root error"
    );
    // `-W` fails the build after the whole of it.
    std::fs::write(src.join("b.rst"), "B\n=\n\n*oops again\n").unwrap();
    assert_eq!(
        build("", &["-W"]),
        (Some(1), format!("{warm}{b_record}")),
        "-W"
    );
    assert_eq!(build("", &[]), (Some(0), warm.clone()), "after -W");
    // A loaded environment's discovery crash.
    let tuple_warning = "WARNING: The config value `exclude_patterns' has type `tuple'; expected \
                         `str'.\n";
    let concat = crash_report(
        None,
        "TypeError: can only concatenate tuple (not \"list\") to tuple",
        None,
    );
    assert_eq!(
        build("exclude_patterns = ('_build',)\n", &[]),
        (Some(2), format!("{tuple_warning}{T19B6_INVENTORY}{concat}")),
        "loaded discovery crash"
    );
    assert_eq!(
        build("exclude_patterns = ('_build',)\n", &[]),
        (Some(2), format!("{tuple_warning}{concat}")),
        "after the loaded discovery crash"
    );
    assert_eq!(build("", &[]), (Some(0), fresh.clone()), "fixed");
    // A fresh environment's discovery crash under `-E`.
    assert_eq!(
        build("exclude_patterns = ('_build',)\n", &["-E"]),
        (Some(2), format!("{tuple_warning}{concat}")),
        "-E discovery crash"
    );
    // The documents and doctrees stay too: with the configuration put
    // back, nothing is re-read.
    assert_eq!(
        build("", &[]),
        (Some(0), warm.clone()),
        "-E discovery crash undone"
    );
    assert_eq!(
        build("exclude_patterns = ('_build',)\n", &[]),
        (Some(2), format!("{tuple_warning}{T19B6_INVENTORY}{concat}")),
        "after the -E discovery crash"
    );
    assert_eq!(build("", &[]), (Some(0), fresh.clone()), "fixed again");
    // The HTML builder's `init()` crash, before `builder-inited`: the
    // environment and the doctrees stay, and so does the configuration
    // they were built under, so the next builds load them and find the
    // configuration changed; the build with that configuration put back
    // finds nothing to re-read.
    let none_warning =
        "WARNING: The config value `templates_path' has type `NoneType'; expected `list'.\n";
    let init_crash = format!(
        "{none_warning}{}",
        crash_report(
            None,
            "TypeError: object of type 'NoneType' has no len()",
            None
        )
    );
    for build_name in ["builder init crash", "the same again"] {
        assert_eq!(
            build("templates_path = None\n", &[]),
            (Some(2), init_crash.clone()),
            "{build_name}"
        );
    }
    assert_eq!(
        build("", &[]),
        (Some(0), warm.clone()),
        "after the builder init crash"
    );
    // A document of a file type this crate cannot read.
    std::fs::write(src.join("z.md"), "# z\n").unwrap();
    let (status, _) = build(
        "source_suffix = {'.rst': 'restructuredtext', '.txt': 'restructuredtext', '.md': \
         'markdown'}\n",
        &[],
    );
    assert_eq!(status, Some(2), "markdown");
    std::fs::remove_file(src.join("z.md")).unwrap();
    assert_eq!(build("", &[]), (Some(0), fresh), "after markdown");
}

/// T17c-32: discovery has no pattern-less fallback. A pattern whose
/// translation Python's `re` rejects crashes Sphinx's discovery as
/// `compile_matchers` meets it, the exclude patterns before the include
/// ones (decision 13): `re.error`, its position counted in the
/// translated expression.
//
// oracle: Sphinx 9.1.0, S/t19b6/specs/{excl_badrange,incl_badrange,
//   excl_dash,star_bad,esc_bad,cls_caret_range,excl_first}.json
//   (S/t19b6/out/base/).
#[test]
fn a_pattern_python_rejects_crashes_discovery() {
    for (test, conf, error) in [
        (
            "t19b6-pattern-exclude-range",
            "exclude_patterns = ['[z-a]']\n",
            "bad character range z-a at position 1",
        ),
        (
            "t19b6-pattern-include-range",
            "include_patterns = ['**', '[z-a]']\n",
            "bad character range z-a at position 1",
        ),
        (
            "t19b6-pattern-dash",
            "exclude_patterns = ['[a--b]x']\n",
            "bad character range a-- at position 1",
        ),
        (
            "t19b6-pattern-after-star",
            "exclude_patterns = ['*[z-a]']\n",
            "bad character range z-a at position 6",
        ),
        (
            "t19b6-pattern-after-escape",
            "exclude_patterns = ['a.b[z-a]']\n",
            "bad character range z-a at position 5",
        ),
        (
            "t19b6-pattern-escaped-caret",
            "exclude_patterns = ['[^-!]x']\n",
            "bad character range \\^-! at position 1",
        ),
        (
            "t19b6-pattern-exclude-first",
            "exclude_patterns = ['[z-a]']\ninclude_patterns = None\n",
            "bad character range z-a at position 1",
        ),
    ] {
        let conf = format!("project = 'p'\n{conf}");
        let files = [("conf.py", conf.as_str()), ("index.rst", "Index\n=====\n")];
        let warning = if conf.contains("None") {
            "WARNING: The config value `include_patterns' has type `NoneType'; expected `str'.\n"
        } else {
            ""
        };
        assert_eq!(
            crash_stream(test, &files, &[], &[]),
            format!(
                "{warning}{}",
                crash_report(None, &format!("re.error: {error}"), None)
            ),
            "{test}"
        );
    }
}

/// T17c-32: a pattern Python's `re` accepts matches as Python reads its
/// translation, where a character class's `[`, `&&`, `~~` and a `]` in
/// first place are literal characters, and `[!]` closes at once.
//
// oracle: Sphinx 9.1.0, S/t19b6/specs/cls_*.json (S/t19b6/out/base/cls_*.out).
#[test]
fn patterns_match_as_python_reads_them() {
    let documents = ["&x", "-x", "[x", "]x", "^x", "ax", "~x"];
    for (pattern, excluded) in [
        ("[[]x.rst", &["[x"][..]),
        ("[a&&b]x.rst", &["&x", "ax"][..]),
        ("[a~~b]x.rst", &["~x", "ax"][..]),
        ("[^q]x.rst", &["^x"][..]),
        ("[]a]x.rst", &["]x", "ax"][..]),
        ("[a-]x.rst", &["-x", "ax"][..]),
        ("[!-a]x.rst", &["&x", "-x", "~x"][..]),
        ("[!]x]x.rst", &[][..]),
    ] {
        let test = format!(
            "t19b6-class-{}",
            pattern
                .bytes()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        let conf = format!("project = 'p'\nexclude_patterns = [{pattern:?}]\n");
        let names: Vec<String> = documents
            .iter()
            .map(|document| format!("{document}.rst"))
            .collect();
        let mut files = vec![("conf.py", conf.as_str()), ("index.rst", "Index\n=====\n")];
        files.extend(names.iter().map(|name| (name.as_str(), "T\n=\n")));
        let src = temp_source(&test, &files);
        let (result, written) = warning_stream(&src, &out_dir(&test), &[]);
        assert!(result.status.success(), "{pattern}: {}", stderr_of(&result));
        let expected: String = documents
            .iter()
            .filter(|document| !excluded.contains(document))
            .map(|document| {
                format!(
                    "<SRCDIR>/{document}.rst: WARNING: document isn't included in any toctree \
                     [toc.not_included]\n"
                )
            })
            .collect();
        assert_eq!(written, expected, "{pattern}");
    }
}

/// T17c-30: the root check formats `include_patterns = {...}` with the
/// value's repr, so a `conf.py` tuple prints as one (`()`, `('a.rst',)`),
/// a `str` and an empty `bytes` as theirs; a `-D` override is a list.
/// Sphinx's discovery iterates a `str` `include_patterns`, its characters
/// each a pattern: `'**'` is two `*`, which match the files at the top of
/// the source directory only.
//
// oracle: Sphinx 9.1.0, S/t19b6/specs/root_e2e_*.json
//   (S/t19b6/out/base/root_e2e_*.out).
#[test]
fn the_root_check_names_include_patterns_as_python_prints_them() {
    let sep = std::path::MAIN_SEPARATOR;
    let sub_page = format!("sub{sep}b.rst");
    let warning = |type_name: &str| {
        format!(
            "WARNING: The config value `include_patterns' has type `{type_name}'; expected \
             `str'.\n"
        )
    };
    let error = |repr: &str| {
        root_document_error(&format!(
            "(<SRCDIR>/index.rst) because it is not included in the custom include_patterns = \
             {repr}. Ensure that a pattern in include_patterns matches the master document."
        ))
    };
    for (test, conf, args, expected) in [
        (
            "t19b6-root-tuple-empty",
            "include_patterns = ()\n",
            &[][..],
            format!("{}{}", warning("tuple"), error("()")),
        ),
        (
            "t19b6-root-tuple-one",
            "include_patterns = ('a.rst',)\n",
            &[][..],
            format!("{}{}", warning("tuple"), error("('a.rst',)")),
        ),
        (
            "t19b6-root-tuple-two",
            "include_patterns = ('a.rst', 'sub/**')\n",
            &[][..],
            format!("{}{}", warning("tuple"), error("('a.rst', 'sub/**')")),
        ),
        (
            "t19b6-root-str",
            "include_patterns = 'a.rst'\n",
            &[][..],
            error("'a.rst'"),
        ),
        (
            "t19b6-root-empty-bytes",
            "include_patterns = b''\n",
            &[][..],
            format!("{}{}", warning("bytes"), error("b''")),
        ),
        (
            "t19b6-root-override",
            "include_patterns = ('a.rst',)\n",
            &["-D", "include_patterns=a.rst"][..],
            error("['a.rst']"),
        ),
    ] {
        let conf = format!("project = 'p'\n{conf}");
        let files = [
            ("conf.py", conf.as_str()),
            ("index.rst", "Index\n=====\n"),
            ("a.rst", "A\n=\n"),
            (sub_page.as_str(), "B\n=\n"),
        ];
        assert_eq!(crash_stream(test, &files, &[], args), expected, "{test}");
    }

    let src = temp_source(
        "t19b6-root-str-stars",
        &[
            ("conf.py", "project = 'p'\ninclude_patterns = '**'\n"),
            ("index.rst", "Index\n=====\n"),
            ("a.rst", "A\n=\n"),
            (sub_page.as_str(), "B\n=\n"),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir("t19b6-root-str-stars"), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(
        written,
        "<SRCDIR>/a.rst: WARNING: document isn't included in any toctree [toc.not_included]\n"
    );
}

// ---------------------------------------------------------------------------
// Toctree resolution and record order pins (wave 5a T19b10)
// ---------------------------------------------------------------------------

/// The `only` nodes of a document's toc are evaluated when a toctree that
/// lists the document is resolved (`_only_node_keep_children`,
/// `SP/sphinx/util/nodes.py:732-742`): an expression that does not
/// evaluate warns once at the `.. only::` line, from the body's
/// `OnlyNodeTransform`, and once more with no location, from the toc's
/// copy, which `TocTreeCollector` builds without a source or a line. Both
/// keep their content, which this test does not see: the unit tests
/// `transforms::post::tests::only_nodes_pass_on_their_ids_and_warn_on_bad_expressions`
/// (the body's) and
/// `env::toctree::tests::toc_only_children_follow_the_tags_and_keep_on_a_missing_expr`
/// (the toc's, `keep_only_children`) prove it. The location-less record is
/// printed for each render of the toc: here for the local toc of `a`'s page,
/// for the sidebar's toctree of the same page, the only one that expands `a`,
/// and for the toctree in the root's body
/// (`S5b/plan5b2/probes/p08_localtoc.out`, C).
#[test]
fn toc_only_expression_that_does_not_evaluate_warns_per_render() {
    let src = temp_source(
        "t19b10-toc-only",
        &[
            ("conf.py", ""),
            ("index.rst", "Index\n=====\n\n.. toctree::\n\n   a\n"),
            (
                "a.rst",
                "A\n=\n\n.. only:: html and\n\n   Sub\n   ---\n\n   Text.\n\n\
                 .. only:: latex\n\n   Gone\n   ----\n\n   Text.\n",
            ),
        ],
    );
    let warning = "WARNING: exception while evaluating only directive expression: \
                   unexpected token 'end of template'\n  line 1\n";
    let expected = format!("<SRCDIR>/a.rst:4: {}", warning.repeat(4));
    let (result, written) = warning_stream(&src, &out_dir("t19b10-toc-only"), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(written, expected, "sphinx-build mode");
    let (result, written) = native_warning_stream(&src, &out_dir("t19b10-toc-only-native"));
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(written, expected, "native");
}

/// A toctree in an included file is located at that file and the
/// toctree's line in it, spelled as an absolute path
/// (`TocTree.parse_content` logs with `location=toctree`, the node, whose
/// source is the included file): Sphinx 9.1.0 prints this stream
/// (`S/t19b10/item3-include-toctree.out`).
#[test]
fn toctree_in_an_included_file_is_located_at_its_absolute_path() {
    let part = Path::new("sub").join("part.inc");
    let src = temp_source(
        "t19b10-include-toctree",
        &[
            ("conf.py", ""),
            ("index.rst", "Index\n=====\n\n.. include:: sub/part.inc\n"),
            (
                part.to_str().unwrap(),
                "Shared fragment.\n\n.. toctree::\n\n   nosuchdoc\n",
            ),
        ],
    );
    let expected = format!(
        "<SRCDIR>/sub{}part.inc:3: WARNING: toctree contains reference to nonexisting \
         document 'nosuchdoc' [toc.not_readable]\n",
        std::path::MAIN_SEPARATOR
    );
    let (result, written) = warning_stream(&src, &out_dir("t19b10-include-toctree"), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(written, expected, "sphinx-build mode");
    let (result, written) = native_warning_stream(&src, &out_dir("t19b10-include-toctree-native"));
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(written, expected, "native");
}

/// A document's post-transform records print before its toctree's,
/// whatever their lines: Sphinx 9.1.0 runs `ReferencesResolver` in
/// `apply_post_transforms`, then resolves the document's toctrees
/// (`get_and_resolve_doctree`), so the `undefined label` at line 8 comes
/// before the toctree's `doesn't have a title` at line 4. The toctree record
/// is printed four more times, from the sidebars of the pages `index`,
/// `notitle`, `genindex` and `search` (`S5b/plan5b2/probes/p08_e2e_t28.out`,
/// 3).
#[test]
fn post_transform_records_print_before_toctree_records() {
    let src = temp_source(
        "t19b10-record-order",
        &[
            ("conf.py", ""),
            (
                "index.rst",
                "Index\n=====\n\n.. toctree::\n\n   notitle\n\nSee :ref:`missing`.\n",
            ),
            ("notitle.rst", "Just text.\n"),
        ],
    );
    let expected = format!(
        "<SRCDIR>/index.rst:8: WARNING: undefined label: 'missing' [ref.ref]\n{}",
        no_title("index.rst:4", "notitle").repeat(5)
    );
    let (result, written) = warning_stream(&src, &out_dir("t19b10-record-order"), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(written, expected, "sphinx-build mode");
    let (result, written) = native_warning_stream(&src, &out_dir("t19b10-record-order-native"));
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(written, expected, "native");
}

/// An `index.rst` whose read logs one record ([`IMAGE_RECORD`]).
const IMAGE: &str = "T\n=\n\n.. image:: missing.png\n\ntext\n";
const IMAGE_RECORD: &str = "<SRCDIR>/index.rst:4: WARNING: image file not readable: missing.png \
                            [image.not_readable]\n";

/// The errors of the HTML builder's `init`, the first in Sphinx 9.1.0's
/// order ending the build (`S5b/plan5b1/probes/ws_init_probe.out`): after
/// the records of the configuration, before a document is read and before
/// anything is written. The template bridge is this crate's own error. An
/// empty theme name is the one that ends a build, with Sphinx's error and no
/// NOTICE (`S5b/t12d/empty_order.out`, `S5b/t12d/sphinx.out`); any other name is
/// [`a_theme_that_is_not_built_in_is_rendered_with_alabaster`].
#[test]
fn html_init_errors_exit_two_after_the_configuration_records() {
    const LINES: [&str; 4] = [
        "html_theme = ''\n",
        "template_bridge = 'a.B'\n",
        "pygments_style = 'nosuchstyle'\n",
        "html_math_renderer = 'nosuch'\n",
    ];
    let no_theme = "\nTheme error!\n\n    sphinx.errors.ThemeError: no theme named '' found \
                    (missing theme.toml?)\n";
    for (test, conf, extra, report) in [
        (
            "t12b-init-theme",
            LINES.concat(),
            &[][..],
            no_theme.to_string(),
        ),
        (
            "t12b-init-bridge",
            LINES[1..].concat(),
            &[],
            configuration_error(
                "template_bridge is set to 'a.B': sphinx-ultra renders pages with its built-in \
                 template loader and cannot load a template bridge",
            ),
        ),
        (
            "t12b-init-style",
            LINES[2..].concat(),
            &[],
            crash_report(
                None,
                "pygments.util.ClassNotFound: Could not find style module \
                 'pygments.styles.nosuchstyle'.",
                None,
            ),
        ),
        (
            "t12b-init-renderer",
            LINES[3].to_string(),
            &[],
            configuration_error("Unknown math_renderer 'nosuch' is given."),
        ),
        (
            "t12b-init-theme-d",
            String::new(),
            &["-D", "html_theme="],
            no_theme.to_string(),
        ),
    ] {
        let conf = format!("html_logo = 'missing.png'\n{conf}");
        let files = [("conf.py", conf.as_str()), ("index.rst", IMAGE)];
        let src = temp_source(test, &files);
        let (result, written, out) = sphinx_build_warnings(test, &src, extra);
        let stderr = stderr_of(&result);
        assert_eq!(result.status.code(), Some(2), "{test}: {stderr}");
        let record = "WARNING: logo file 'missing.png' does not exist\n";
        assert_eq!(written, format!("{record}{report}"), "{test}");
        assert_eq!(stderr, written, "{test}");
        assert!(html_pages(&out).is_empty(), "{test}");
        for name in ["_static", "_sources", ".buildinfo"] {
            assert!(!out.join(name).exists(), "{test}: {name}");
        }
    }
}

/// `html_last_updated_fmt` with a date Python has no year for or a token
/// Babel cannot print crashes Sphinx 9.1.0 once the documents are read, the
/// year first, before the theme's record and before anything is written
/// (`S5b/design/revision_probe.out`, `revision_probe2.out`). The
/// environment is not saved: the next build reads the documents again.
#[test]
fn last_updated_crashes_exit_two_in_prepare() {
    const YEAR_10000: &str = "253402300800";
    let year = |year: i64| {
        crash_report(
            None,
            &format!("ValueError: year {year} is out of range"),
            None,
        )
    };
    let conf = |lines: &str| format!("html_theme = 'basic'\n{lines}");
    for (test, lines, epoch, expected) in [
        (
            "t12b-date-year",
            "html_last_updated_fmt = '%b %d, %Y'\n",
            YEAR_10000,
            year(10000),
        ),
        (
            "t12b-date-default-format",
            "html_last_updated_fmt = ''\n",
            "-62135596801",
            year(0),
        ),
        (
            "t12b-date-year-first",
            "html_last_updated_fmt = '%W'\n",
            YEAR_10000,
            year(10000),
        ),
        (
            "t12b-date-week",
            "html_last_updated_fmt = '%W'\nhtml_theme_options = {'nosuch': 1}\n",
            "1700000000",
            format!(
                "WARNING: Invalid Babel locale: 'en'. [i18n.babel]\n{}",
                crash_report(None, "ValueError: Invalid length for field: 'WW'", None)
            ),
        ),
    ] {
        let doctrees = out_dir(&format!("{test}-doctrees"));
        let conf = conf(lines);
        let files = [("conf.py", conf.as_str()), ("index.rst", IMAGE)];
        let env = [("SOURCE_DATE_EPOCH", epoch)];
        let extra = ["-d", doctrees.to_str().unwrap()];
        let written = crash_stream(test, &files, &env, &extra);
        assert_eq!(written, format!("{IMAGE_RECORD}{expected}"), "{test}");
        let out = std::env::temp_dir().join(format!("sphinx-ultra-e2e-{test}"));
        let entries = || std::fs::read_dir(&out).unwrap().count();
        assert_eq!(entries(), 0, "{test}: nothing is written");
        if test != "t12b-date-year" {
            continue;
        }

        // Again, over the same files.
        let src = std::env::temp_dir().join(format!("sphinx-ultra-e2e-{test}-src"));
        let again = bin()
            .arg(&src)
            .arg(&out)
            .arg("-q")
            .args(extra)
            .env("SOURCE_DATE_EPOCH", epoch)
            .output()
            .expect("binary should run");
        assert_eq!(again.status.code(), Some(2));
        assert_eq!(srcdir_spelled(&again.stderr, &src), written);
        assert_eq!(entries(), 0, "{test}: nothing is written again");
    }

    // The last second of the year 9999.
    let test = "t12b-date-last-second";
    let conf = conf("html_last_updated_fmt = '%b'\n");
    let src = temp_source(test, &[("conf.py", &conf), ("index.rst", IMAGE)]);
    let result = bin()
        .arg(&src)
        .arg(out_dir(test))
        .arg("-q")
        .env("SOURCE_DATE_EPOCH", "253402300799")
        .output()
        .expect("binary should run");
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(srcdir_spelled(&result.stderr, &src), IMAGE_RECORD);
}

/// A document with a toctree of `entries`.
fn toctree_doc(title: &str, entries: &[&str]) -> String {
    let underline = "=".repeat(title.len());
    let entries: String = (entries.iter())
        .map(|entry| format!("   {entry}\n"))
        .collect();
    format!("{title}\n{underline}\n\n.. toctree::\n\n{entries}")
}

/// The report of a toctree cycle the root document reaches.
fn recursion_report() -> String {
    crash_report(
        Some("Recursion error"),
        "RecursionError: maximum recursion depth exceeded",
        None,
    )
}

/// Sphinx 9.1.0 never returns from the walk that collects the relations of
/// the documents when the root document reaches a toctree cycle, and ends
/// with Python's `RecursionError`: after the records of the read, the
/// numbering and the consistency check, and after the two date crashes,
/// before the theme's record and before a document is resolved.
//
// oracle: Sphinx 9.1.0, `S5b/plan5b2/probes/p04_cycles.out`; each row names
//   its number there.
#[test]
fn a_toctree_cycle_the_root_reaches_exits_two() {
    const CONF: &str = "project = 'P'\n";
    const GLOB: &str = ".. toctree::\n   :glob:\n\n   *\n";
    let index = toctree_doc("Index", &["a"]);
    let a_lists_b = toctree_doc("A", &["b"]);
    let b_lists_a = toctree_doc("B", &["a"]);
    let report = recursion_report();

    let glob_index = format!("Index\n=====\n\n{GLOB}");
    let glob_a = format!("A\n=\n\n{GLOB}");
    let a_lists_index = toctree_doc("A", &["index"]);
    let b_lists_c = toctree_doc("B", &["c"]);
    let b_lists_index = toctree_doc("B", &["index"]);
    let c_lists_a = toctree_doc("C", &["a"]);
    let c_lists_b = toctree_doc("C", &["b"]);
    let contents = toctree_doc("Contents", &["a"]);
    let a_lists_contents = toctree_doc("A", &["contents"]);
    // Rows 8 to 10: a record of the read in `a`, and one `index` would have
    // when it is resolved.
    let index_with_label = format!("{index}\n:ref:`nolabel-index`\n");
    let a_with_image = format!("{a_lists_b}\n.. image:: missing.png\n");
    let image =
        "<SRCDIR>/a.rst:8: WARNING: image file not readable: missing.png [image.not_readable]\n";
    let recorded = |conf: &'static str| {
        vec![
            ("conf.py", conf),
            ("index.rst", index_with_label.as_str()),
            ("a.rst", a_with_image.as_str()),
            ("b.rst", b_lists_a.as_str()),
        ]
    };

    type Row<'a> = (
        &'a str,
        Vec<(&'a str, &'a str)>,
        &'a [(&'a str, &'a str)],
        String,
    );
    let rows: Vec<Row> = vec![
        (
            "1",
            vec![
                ("conf.py", CONF),
                ("index.rst", &index),
                ("a.rst", &a_lists_b),
                ("b.rst", &b_lists_a),
            ],
            &[],
            report.clone(),
        ),
        (
            "2",
            vec![
                ("conf.py", CONF),
                ("index.rst", &index),
                ("a.rst", &a_lists_index),
            ],
            &[],
            report.clone(),
        ),
        (
            "3",
            vec![
                ("conf.py", CONF),
                ("index.rst", &index),
                ("a.rst", &a_lists_b),
                ("b.rst", &b_lists_c),
                ("c.rst", &c_lists_a),
            ],
            &[],
            report.clone(),
        ),
        (
            "4",
            vec![
                ("conf.py", CONF),
                ("index.rst", &glob_index),
                ("a.rst", &glob_a),
            ],
            &[],
            report.clone(),
        ),
        (
            "5",
            vec![
                ("conf.py", CONF),
                (
                    "index.rst",
                    "Index\n=====\n\n.. toctree::\n   :numbered:\n\n   a\n",
                ),
                ("a.rst", &a_lists_b),
                ("b.rst", &b_lists_a),
            ],
            &[],
            format!(
                "<SRCDIR>/b.rst:4: WARNING: a is already assigned section numbers (nested \
                 numbered toctree?) [toc.secnum]\n{report}"
            ),
        ),
        (
            "12",
            vec![
                ("conf.py", CONF),
                ("index.rst", &index),
                ("a.rst", "A\n=\n\n.. toctree::\n   :hidden:\n\n   b\n"),
                ("b.rst", &b_lists_index),
                ("o.rst", ":orphan:\n\nO\n=\n"),
            ],
            &[],
            report.clone(),
        ),
        (
            "13",
            vec![
                ("conf.py", CONF),
                ("index.rst", &index),
                ("a.rst", &a_lists_b),
                ("b.rst", &b_lists_c),
                ("c.rst", &c_lists_b),
            ],
            &[],
            report.clone(),
        ),
        (
            "14",
            vec![
                ("conf.py", "project = 'P'\nroot_doc = 'contents'\n"),
                ("contents.rst", &contents),
                ("a.rst", &a_lists_contents),
            ],
            &[],
            report.clone(),
        ),
        (
            "8",
            recorded("project = 'P'\nhtml_theme_options = {'no_such_option': 1}\n"),
            &[],
            format!("{image}{report}"),
        ),
        (
            "9",
            recorded("project = 'P'\nhtml_last_updated_fmt = '%W'\n"),
            &[],
            format!(
                "{image}WARNING: Invalid Babel locale: 'en'. [i18n.babel]\n{}",
                crash_report(None, "ValueError: Invalid length for field: 'WW'", None)
            ),
        ),
        (
            "10",
            recorded("project = 'P'\nhtml_last_updated_fmt = ''\n"),
            &[("SOURCE_DATE_EPOCH", "253402300800")],
            format!(
                "{image}{}",
                crash_report(None, "ValueError: year 10000 is out of range", None)
            ),
        ),
    ];
    for (row, files, env, expected) in &rows {
        let test = format!("t18a-cycle-{row}");
        let written = crash_stream(&test, files, env, &[]);
        assert_eq!(written, *expected, "row {row}");
    }
}

/// The toctree cycles Sphinx 9.1.0 builds: a document that lists itself,
/// which the directive reports, and a cycle the root document does not
/// reach.
//
// oracle: Sphinx 9.1.0, `S5b/plan5b2/probes/p04_cycles.out`, 6 and 7.
#[test]
fn toctree_cycles_sphinx_survives_build() {
    let rows = [
        (
            "6",
            [
                ("index.rst", toctree_doc("Index", &["index", "a"])),
                ("a.rst", toctree_doc("A", &["a"])),
            ]
            .to_vec(),
            "<SRCDIR>/a.rst:4: WARNING: toctree contains reference to nonexisting document 'a' \
             [toc.not_readable]\n\
             <SRCDIR>/index.rst:4: WARNING: toctree contains reference to nonexisting document \
             'index' [toc.not_readable]\n",
        ),
        (
            "7",
            [
                ("index.rst", "Index\n=====\n".to_string()),
                ("a.rst", toctree_doc("A", &["b"])),
                ("b.rst", toctree_doc("B", &["a"])),
            ]
            .to_vec(),
            "<SRCDIR>/b.rst: WARNING: circular toctree references detected, ignoring: \
             b <- a <- b [toc.circular]\n\
             <SRCDIR>/a.rst: WARNING: circular toctree references detected, ignoring: \
             a <- b <- a [toc.circular]\n",
        ),
    ];
    for (row, files, expected) in &rows {
        let test = format!("t18a-survives-{row}");
        let mut sources = vec![("conf.py", "project = 'P'\n")];
        sources.extend(files.iter().map(|(name, text)| (*name, text.as_str())));
        let (result, written) = warning_stream(&temp_source(&test, &sources), &out_dir(&test), &[]);
        assert_eq!(
            result.status.code(),
            Some(0),
            "row {row}: {}",
            stderr_of(&result)
        );
        assert_eq!(written, *expected, "row {row}");
    }
}

/// The crash of a toctree cycle saves no environment, so the next build
/// reads every document again.
//
// oracle: Sphinx 9.1.0, `S5b/plan5b2/probes/p04_cycles.out`, 16.
#[test]
fn a_toctree_cycle_leaves_no_saved_environment() {
    let test = "t18a-saved";
    let index = toctree_doc("Index", &["a", "c"]);
    let a = toctree_doc("A", &["b"]);
    let src = temp_source(
        test,
        &[
            ("conf.py", "project = 'P'\n"),
            ("index.rst", &index),
            ("a.rst", &a),
            ("b.rst", "B\n=\n"),
            ("c.rst", "C\n=\n\n*oops\n"),
        ],
    );
    let out = out_dir(test);
    let env_bin = out.join(".sphinx-ultra-cache").join("env.bin");
    let build = || {
        let (result, written) = warning_stream(&src, &out, &[]);
        (result.status.code(), written, env_bin.is_file())
    };
    let c_record = "<SRCDIR>/c.rst:4: WARNING: Inline emphasis start-string without end-string. \
                    [docutils]\n";

    let fresh = (Some(0), c_record.to_string(), true);
    assert_eq!(build(), fresh, "no cycle");
    std::fs::write(src.join("b.rst"), toctree_doc("B", &["a"])).unwrap();
    assert_eq!(build(), (Some(2), recursion_report(), false), "a cycle");
    std::fs::write(src.join("b.rst"), "B\n=\n").unwrap();
    assert_eq!(build(), fresh, "after the crash");
}

/// What `init` cannot follow is a NOTICE on stderr, outside the warning
/// stream: Sphinx 9.1.0 builds the same projects without a record
/// (`S5b/plan5b1/probes/ws_init_probe.out`; the dotted style, which is no
/// module there, crashes it, a documented divergence).
#[test]
fn html_init_notices_stay_outside_the_stream() {
    let style = |name: &str| {
        format!(
            "pygments_style '{name}' is not supported by sphinx-ultra: the style \
             'alabaster.support.Alabaster' is used"
        )
    };
    for (test, conf, notice) in [
        (
            "t12b-notice-theme-path",
            "html_theme_path = ['_themes']\n",
            Some(
                "html_theme_path is not read by sphinx-ultra: the theme 'alabaster' is built in"
                    .to_string(),
            ),
        ),
        (
            "t12b-notice-imgmath",
            "extensions = ['sphinx.ext.imgmath']\n",
            Some(
                "html_math_renderer 'imgmath' is not supported by sphinx-ultra: math is written \
                 for MathJax"
                    .to_string(),
            ),
        ),
        (
            "t12b-notice-style",
            "pygments_style = 'monokai'\n",
            Some(style("monokai")),
        ),
        (
            "t12b-notice-dotted-style",
            "pygments_style = 'no.such.Style'\n",
            Some(style("no.such.Style")),
        ),
        (
            "t16b-notice-encoding",
            "html_output_encoding = 'latin-1'\n",
            Some(
                "html_output_encoding 'latin-1' is not supported by sphinx-ultra: pages are \
                 written as UTF-8"
                    .to_string(),
            ),
        ),
        // Values that use none of the features.
        ("t12b-notice-basic", "html_theme = 'basic'\n", None),
        (
            "t12b-notice-none",
            "html_theme_path = []\ntemplate_bridge = ''\npygments_style = 'none'\n\
             extensions = ['sphinx.ext.imgmath']\nhtml_math_renderer = 'mathjax'\n\
             html_output_encoding = 'UTF-8'\n",
            None,
        ),
    ] {
        let notice = notice.map_or_else(String::new, |notice| format!("NOTICE: {notice}\n"));
        let src = temp_source(test, &[("conf.py", conf), ("index.rst", IMAGE)]);
        let (result, written, _) = sphinx_build_warnings(test, &src, &[]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(srcdir_spelled(written.as_bytes(), &src), IMAGE_RECORD);
        assert_eq!(stderr_of(&result), format!("{notice}{written}"), "{test}");

        std::fs::write(src.join("index.rst"), "T\n=\n\ntext\n").unwrap();
        let (result, written, _) = sphinx_build_warnings(test, &src, &["-W"]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(written, "", "{test}");
        assert_eq!(stderr_of(&result), notice, "{test}");
    }
}

/// The record of a theme option the theme does not have stands between the
/// read and the resolve of the documents, as in Sphinx 9.1.0
/// (`S5b/t12b/theme_option_order.out`).
#[test]
fn the_theme_option_record_follows_the_read_records() {
    let test = "t12b-theme-option-order";
    let src = temp_source(
        test,
        &[
            ("conf.py", "html_theme_options = {'no_such_option': 'x'}\n"),
            ("index.rst", "Index\n=====\n\n.. toctree::\n\n   a\n"),
            (
                "a.rst",
                "A\n=\n\n.. image:: missing.png\n\nSee :ref:`nowhere`.\n",
            ),
            ("orphan.rst", "Orphan\n======\n\ntext\n"),
        ],
    );
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(
        written,
        "<SRCDIR>/a.rst:4: WARNING: image file not readable: missing.png [image.not_readable]\n\
         <SRCDIR>/orphan.rst: WARNING: document isn't included in any toctree \
         [toc.not_included]\n\
         WARNING: unsupported theme option 'no_such_option' given\n\
         <SRCDIR>/a.rst:6: WARNING: undefined label: 'nowhere' [ref.ref]\n"
    );
}

/// The names in `dir`, sorted.
fn sorted_names(dir: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir).unwrap();
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// `_static/` holds the style sheet of the Pygments style, the stemmer files
/// and the static files of the theme, rendered with its options. The names
/// and the sizes are Sphinx 9.1.0's
/// (`S5b/plan5b1/probes/ws_docopts_probe.out`), but `monokai`'s: the style
/// falls back to the theme's.
#[test]
fn theme_static_files_follow_the_style_and_the_theme() {
    const BASIC: [&str; 12] = [
        "base-stemmer.js",
        "basic.css",
        "doctools.js",
        "documentation_options.js",
        "english-stemmer.js",
        "file.png",
        "language_data.js",
        "minus.png",
        "plus.png",
        "pygments.css",
        "searchtools.js",
        "sphinx_highlight.js",
    ];
    let mut alabaster = [
        &BASIC[..],
        &["alabaster.css", "custom.css", "github-banner.svg"],
    ]
    .concat();
    alabaster.sort_unstable();
    let check = |test: &str, out: &Path, names: &[&str], style_len: u64| {
        let statics = out.join("_static");
        assert_eq!(sorted_names(&statics), names, "{test}");
        let style = std::fs::metadata(statics.join("pygments.css")).unwrap();
        assert_eq!(style.len(), style_len, "{test}");
        let sources = sorted_names(&out.join("_sources"));
        assert_eq!(sources, ["index.rst.txt"], "{test}");
    };
    for (test, conf, names, style_len) in [
        ("t12b2-default", "", &alabaster[..], 5_263),
        (
            "t12b2-empty-style",
            "pygments_style = ''\n",
            &alabaster,
            4_908,
        ),
        (
            "t12b2-none-style",
            "pygments_style = 'none'\n",
            &alabaster,
            533,
        ),
        ("t12b2-basic", "html_theme = 'basic'\n", &BASIC, 533),
    ] {
        check(test, &quiet_build(test, conf, &[]), names, style_len);
    }

    // This one has a NOTICE, which `quiet_build` does not allow.
    let test = "t12b2-monokai";
    let files = [
        ("conf.py", "pygments_style = 'monokai'\n"),
        ("index.rst", "Title\n=====\n"),
    ];
    let (result, written, out) = sphinx_build_warnings(test, &temp_source(test, &files), &[]);
    assert!(result.status.success(), "{test}: {}", stderr_of(&result));
    assert_eq!(written, "", "{test}");
    check(test, &out, &alabaster, 5_263);

    // `S5b/plan5b1/probes/write_step_probe.out`.
    let test = "t12b2-d-theme-option";
    let conf = "html_theme_options = {'page_width': '940px'}\n";
    let out = quiet_build(test, conf, &["-D", "html_theme_options.page_width=1200px"]);
    let css = std::fs::read_to_string(out.join("_static").join("alabaster.css")).unwrap();
    assert!(css.contains("1200px") && !css.contains("940px"), "{css}");
    let hash = "1b388fea98a202d0b79e4bd27b7b56fb";
    assert_eq!(buildinfo_config_hash(&out), hash);
}

/// The NOTICE of a theme that is not built in, `ignored` when the project
/// sets options of it.
fn fallback_notice(name: &str, ignored: bool) -> String {
    let options = if ignored {
        " and ignores html_theme_options"
    } else {
        ""
    };
    format!(
        "NOTICE: html_theme '{name}' is not built into sphinx-ultra, which has alabaster and \
         basic: the build uses alabaster{options}\n"
    )
}

/// The files of `_static/`, which has no directory here: name and content,
/// sorted.
fn static_files(out: &Path) -> Vec<(String, Vec<u8>)> {
    let statics = out.join("_static");
    let names = sorted_names(&statics).into_iter();
    names
        .map(|name| {
            let bytes = std::fs::read(statics.join(&name)).unwrap();
            (name, bytes)
        })
        .collect()
}

/// A theme this crate does not have, be it one that Sphinx ships
/// (`classic`), one of a package (`furo`) or one nobody has, is rendered
/// with alabaster and its default options, in both CLI modes. One NOTICE
/// says so, on stderr only: `-w` does not hold it and `-W` does not count
/// it. The options written for that theme are ignored, those alabaster has
/// too (`page_width`), without a record.
#[test]
fn a_theme_that_is_not_built_in_is_rendered_with_alabaster() {
    const OPTIONS: &str = "html_theme_options = {'nosuch': 1, 'page_width': '1px'}\n";
    let expected = static_files(&quiet_build("t12d-default", "", &[]));
    assert!(expected.iter().any(|(name, _)| name == "alabaster.css"));
    let path = "NOTICE: html_theme_path is not read by sphinx-ultra\n";
    for (test, conf, extra, notices) in [
        (
            "t12d-package",
            "html_theme = 'furo'\n".to_string(),
            &[][..],
            fallback_notice("furo", false),
        ),
        (
            "t12d-sphinx",
            "html_theme = 'classic'\n".to_string(),
            &[],
            fallback_notice("classic", false),
        ),
        (
            "t12d-unknown",
            "html_theme = 'nosuchtheme'\n".to_string(),
            &[],
            fallback_notice("nosuchtheme", false),
        ),
        (
            "t12d-quote",
            "html_theme = \"it's\"\n".to_string(),
            &[],
            fallback_notice("it's", false),
        ),
        (
            "t12d-options",
            format!("html_theme = 'furo'\n{OPTIONS}"),
            &[],
            fallback_notice("furo", true),
        ),
        (
            "t12d-sphinx-options",
            format!("html_theme = 'classic'\n{OPTIONS}"),
            &[],
            fallback_notice("classic", true),
        ),
        (
            "t12d-theme-path",
            "html_theme_path = ['_themes']\nhtml_theme = 'furo'\n".to_string(),
            &[],
            format!("{path}{}", fallback_notice("furo", false)),
        ),
        (
            "t12d-d-theme",
            "html_theme = 'alabaster'\n".to_string(),
            &["-D", "html_theme=furo"],
            fallback_notice("furo", false),
        ),
        (
            "t12d-d-option",
            "html_theme = 'furo'\n".to_string(),
            &["-D", "html_theme_options.page_width=1px"],
            fallback_notice("furo", true),
        ),
    ] {
        let files = [("conf.py", conf.as_str()), ("index.rst", "Title\n=====\n")];
        let src = temp_source(test, &files);
        for strict in [&[][..], &["-W"]] {
            let extra = [extra, strict].concat();
            let (result, written, out) = sphinx_build_warnings(test, &src, &extra);
            let stderr = stderr_of(&result);
            assert_eq!(result.status.code(), Some(0), "{test} {strict:?}: {stderr}");
            assert_eq!(stderr, notices, "{test} {strict:?}");
            assert_eq!(written, "", "{test} {strict:?}");
            assert!(out.join("index.html").is_file(), "{test}");
            assert!(static_files(&out) == expected, "{test}: _static differs");
        }
        if !extra.is_empty() {
            // The native subcommand takes no `-D`.
            continue;
        }
        let out = out_dir(&format!("{test}-native"));
        let log = out.with_extension("w");
        let result = build(&src, &out, &["-W", "-w", log.to_str().unwrap()]);
        let stderr = stderr_of(&result);
        assert_eq!(result.status.code(), Some(0), "{test}: {stderr}");
        assert_eq!(stderr.matches(&notices).count(), 1, "{test}: {stderr}");
        let lines = notices.lines().count();
        assert_eq!(stderr.matches("NOTICE").count(), lines, "{test}: {stderr}");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "", "{test}");
        assert!(static_files(&out) == expected, "{test}: _static differs");
    }

    // Options this crate cannot evaluate are set too, and ignored.
    let test = "t12d-computed-options";
    let conf = "import os\nhtml_theme = 'furo'\n\
                html_theme_options = {'source_branch': os.environ.get('B')}\n";
    let src = temp_source(test, &[("conf.py", conf), ("index.rst", "Title\n=====\n")]);
    let (result, written, _) = sphinx_build_warnings(test, &src, &["-W"]);
    let native = build(&src, &out_dir(&format!("{test}-native")), &["-W"]);
    for result in [result, native] {
        let stderr = stderr_of(&result);
        assert_eq!(result.status.code(), Some(0), "{stderr}");
        let lines = stderr.lines().filter(|line| line.starts_with("NOTICE: "));
        let [computed, fallback] = lines.collect::<Vec<_>>()[..] else {
            panic!("two notices: {stderr}");
        };
        assert!(computed.contains("sphinx-ultra cannot evaluate html_theme_options; "));
        assert_eq!(format!("{fallback}\n"), fallback_notice("furo", true));
    }
    assert_eq!(written, "");

    // A built-in theme on the command line has no NOTICE.
    let conf = "html_theme = 'furo'\n";
    quiet_build("t12d-d-basic", conf, &["-D", "html_theme=basic"]);

    // The same options under alabaster itself.
    let test = "t12d-alabaster-options";
    let conf = format!("html_theme = 'alabaster'\n{OPTIONS}");
    let src = temp_source(test, &[("conf.py", &conf), ("index.rst", "Title\n=====\n")]);
    let record = "WARNING: unsupported theme option 'nosuch' given\n";
    let (result, written, out) = sphinx_build_warnings(test, &src, &["-W"]);
    assert_eq!(result.status.code(), Some(1), "{}", stderr_of(&result));
    assert_eq!(written, record);
    assert!(static_files(&out) != expected);
    let out = out_dir(&format!("{test}-native"));
    let log = out.with_extension("w");
    let result = build(&src, &out, &["-W", "-w", log.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(1), "{}", stderr_of(&result));
    assert_eq!(std::fs::read_to_string(&log).unwrap(), record);
}

/// The configuration stays the project's under the fallback: `.buildinfo`
/// hashes the theme and the options `conf.py` sets, as Sphinx 9.1.0, which
/// has the theme, does (`S5b/t12d/sphinx.out`).
#[test]
fn buildinfo_hashes_the_configured_theme_under_the_fallback() {
    for (test, options, ignored, hash) in [
        (
            "t12d-hash-classic",
            "",
            false,
            "d502a4e5f330797aa01d5d9f5a81be09",
        ),
        (
            "t12d-hash-classic-options",
            "html_theme_options = {'rightsidebar': True}\n",
            true,
            "9f11c0b01e56afcff2e91cee9c373fd2",
        ),
    ] {
        let conf = format!("html_theme = 'classic'\n{options}");
        let files = [("conf.py", conf.as_str()), ("index.rst", "Title\n=====\n")];
        let src = temp_source(test, &files);
        let (result, _, out) = sphinx_build_warnings(test, &src, &[]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        let notice = fallback_notice("classic", ignored);
        assert_eq!(stderr_of(&result), notice, "{test}");
        assert_eq!(buildinfo_config_hash(&out), hash, "{test}");
        let info = std::fs::read_to_string(out.join(".buildinfo")).unwrap();
        let tags = "tags: 645f666f9bcd5a90fca523b33c5a78b7";
        assert!(info.lines().any(|line| line == tags), "{test}: {info}");

        let native = out_dir(&format!("{test}-native"));
        let result = build(&src, &native, &[]);
        assert!(result.status.success(), "{test}: {}", stderr_of(&result));
        assert_eq!(buildinfo_config_hash(&native), hash, "{test}");
    }
}

/// `html_extra_path`, then `html_static_path` are checked after the asset
/// lists and before the logo: the records of the entries they drop, and the
/// crash on a value that is no list of paths, after the records before it
/// (`S5b/plan5b1/probes/ws_static_probe.out`, `S5b/t12c/validators.out`).
#[test]
fn html_path_validators_keep_their_place_in_the_stream() {
    let index = ("index.rst", "Title\n=====\n");
    let css = "WARNING: invalid css_file: 5, ignored\n".repeat(2);

    let conf = "html_css_files = [5]\nhtml_static_path = ['missing_static']\n\
                html_extra_path = ['missing_extra']\nhtml_logo = 'missing.png'\n";
    let test = "t12c-validators-records";
    let src = temp_source(test, &[("conf.py", conf), index]);
    let (result, written, _) = sphinx_build_warnings(test, &src, &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(
        written,
        format!(
            "{css}WARNING: html_extra_path entry 'missing_extra' does not exist\n\
             WARNING: html_static_path entry 'missing_static' does not exist\n\
             WARNING: logo file 'missing.png' does not exist\n"
        )
    );

    // Built into a directory of the source directory.
    let test = "t12c-validators-inside";
    let conf = "html_static_path = ['_build/keep']\nhtml_extra_path = ['_build/keep']\n";
    let src = temp_source(
        test,
        &[("conf.py", conf), index, ("_build/keep/k.txt", "k\n")],
    );
    let (result, written) = warning_stream(&src, &src.join("_build"), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(
        written,
        "WARNING: html_extra_path entry '_build/keep' is placed inside outdir\n\
         WARNING: html_static_path entry '_build/keep' is placed inside outdir\n"
    );

    // Into one that does not exist yet (`S5b/t12c/fix1/validators.before.out`).
    let test = "t12c-validators-fresh";
    let conf = "html_static_path = ['_build']\nhtml_extra_path = ['_build']\n";
    let src = temp_source(test, &[("conf.py", conf), index]);
    let (result, written) = warning_stream(&src, &src.join("_build"), &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(
        written,
        "WARNING: html_extra_path entry '_build' is placed inside outdir\n\
         WARNING: html_static_path entry '_build' is placed inside outdir\n"
    );

    let report = |key: &str, cause: &str| {
        crash_report(
            Some("Extension error (sphinx.builders.html)"),
            &format!(
                "sphinx.errors.ExtensionError: Handler <function validate_{key} at 0x...> for \
                 event 'config-inited' threw an exception (exception: {cause})"
            ),
            None,
        )
    };
    let no_path = "unsupported operand type(s) for /: '_StrPath' and 'int'";
    for (test, conf, records, key, cause) in [
        (
            "t12c-validators-extra-none",
            "html_css_files = [5]\nhtml_extra_path = None\nhtml_logo = 'missing.png'\n",
            css.as_str(),
            "html_extra_path",
            "'NoneType' object is not iterable",
        ),
        (
            "t12c-validators-static-int",
            "html_static_path = 5\n",
            "",
            "html_static_path",
            "'int' object is not iterable",
        ),
        (
            "t12c-validators-static-bytes",
            "html_static_path = b'_s'\n",
            "",
            "html_static_path",
            no_path,
        ),
        (
            "t12c-validators-static-item",
            "html_static_path = ['missing', 5]\n",
            "WARNING: html_static_path entry 'missing' does not exist\n",
            "html_static_path",
            no_path,
        ),
        (
            "t12c-validators-both-none",
            "html_extra_path = None\nhtml_static_path = None\n",
            "",
            "html_extra_path",
            "'NoneType' object is not iterable",
        ),
    ] {
        let stream = crash_stream(test, &[("conf.py", conf), index], &[], &[]);
        assert_eq!(stream, format!("{records}{}", report(key, cause)), "{test}");
        let out = std::env::temp_dir().join(format!("sphinx-ultra-e2e-{test}"));
        assert!(!out.join("_static").exists(), "{test}");
    }
}

/// A `str` is read one character at a time, so `'/x'` names the root of the
/// file system. Sphinx copies the whole of it; here the copy leaves it out
/// with a NOTICE, and the rest is Sphinx's (`S5b/t12c/fix1/root_sphinx.out`).
/// The pattern excludes everything below an entry, and no document: if the
/// root is ever walked, no disk is copied.
#[test]
fn a_file_system_root_is_not_copied() {
    let theme = quiet_build("t12c-root-theme", "html_theme = 'basic'\n", &[]);
    for key in ["html_static_path", "html_extra_path"] {
        let test = format!("t12c-root-{key}");
        let conf = format!("html_theme = 'basic'\n{key} = '/x'\nexclude_patterns = ['./**']\n");
        let index = ("index.rst", "Title\n=====\n");
        let src = temp_source(&test, &[("conf.py", &conf), index]);
        let (result, written, out) = sphinx_build_warnings(&test, &src, &[]);
        assert!(result.status.success(), "{}", stderr_of(&result));
        let record = format!("WARNING: {key} entry 'x' does not exist\n");
        assert_eq!(written, record);
        let notice = format!("NOTICE: {key} entry '/' is a file-system root and is not copied\n");
        assert_eq!(stderr_of(&result), format!("{record}{notice}"));
        assert!(out.join("index.html").is_file(), "{key}");
        assert_eq!(sorted_names(&out), sorted_names(&theme), "{key}");
        assert_eq!(
            sorted_names(&out.join("_static")),
            sorted_names(&theme.join("_static")),
            "{key}"
        );
    }
}

/// A link to the root below an entry, and a chain of links that ends there,
/// are left out with a NOTICE each; the files beside them are copied. Sphinx
/// follows both (`S5b/t12c/fix2/probe_links.out`). The patterns exclude what is
/// below the links, not the links: if one is ever followed, its directory in
/// the output fails the test, and no disk is copied.
#[cfg(unix)]
#[test]
fn a_link_to_a_file_system_root_is_not_followed() {
    use std::os::unix::fs::symlink;

    for (key, target) in [("html_static_path", "_static"), ("html_extra_path", "")] {
        let test = format!("t12c-root-link-{target}");
        let conf = format!(
            "html_theme = 'basic'\n{key} = ['assets']\n\
             exclude_patterns = ['assets', 'hop', 'disk/**', 'sub/deep/**']\n"
        );
        let src = temp_source(
            &test,
            &[
                ("conf.py", &conf),
                ("index.rst", "Title\n=====\n"),
                ("assets/a.txt", "a\n"),
                ("assets/sub/z.txt", "z\n"),
            ],
        );
        symlink("/", src.join("hop")).unwrap();
        symlink("/", src.join("assets").join("disk")).unwrap();
        symlink("../../hop", src.join("assets").join("sub").join("deep")).unwrap();

        let (result, written, out) = sphinx_build_warnings(&test, &src, &["-W"]);
        assert!(result.status.success(), "{}", stderr_of(&result));
        assert_eq!(written, "", "{key}");
        let notice = |name: &str| {
            format!(
                "NOTICE: {key} entry 'assets': '{name}' is a link to a file-system root and is \
                 not copied\n"
            )
        };
        let notices = [notice("disk"), notice("sub/deep")].concat();
        assert_eq!(stderr_of(&result), notices);
        let copied = out.join(target);
        assert!(copied.join("a.txt").is_file(), "{key}");
        assert!(!copied.join("disk").exists(), "{key}");
        assert_eq!(sorted_names(&copied.join("sub")), ["z.txt"], "{key}");
    }
}

/// An entry that holds the output directory is copied without it, with a
/// NOTICE, and a second build adds nothing. Sphinx copies the directory into
/// itself until a path is too long. The patterns exclude what is below the
/// output directory, not the directory: if a walk ever enters it, an empty
/// `_build/html` in the output fails the test and nothing is copied twice.
#[test]
fn the_output_directory_is_not_copied_into_itself() {
    for (key, target) in [("html_static_path", "_static"), ("html_extra_path", "")] {
        let test = format!("5b1-self-copy-{key}");
        let conf = format!(
            "html_theme = 'basic'\n{key} = ['.']\n\
             exclude_patterns = ['_build', '_build/html/**']\n"
        );
        let index = ("index.rst", "Title\n=====\n");
        let src = temp_source(&test, &[("conf.py", &conf), index]);
        let out = src.join("_build").join("html");
        let build = || {
            let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-qW"]);
            assert!(result.status.success(), "{}", stderr_of(&result));
            assert_eq!(
                stderr_of(&result),
                format!(
                    "NOTICE: {key} entry '.': '_build/html' is the output directory and is not \
                     copied\n"
                )
            );
            let copied = out.join(target);
            assert!(copied.join("index.rst").is_file(), "{key}");
            assert_eq!(sorted_names(&copied.join("_build")), [""; 0], "{key}");
            sorted_names(&copied)
        };
        assert_eq!(build(), build(), "{key}");
    }
}

/// One NOTICE text is printed once in a build, whatever repeats it: an entry
/// listed twice, or two templates with the same import. The patterns are
/// those of [`the_output_directory_is_not_copied_into_itself`].
#[test]
fn a_notice_of_the_copy_is_printed_once() {
    for key in ["html_static_path", "html_extra_path"] {
        let test = format!("5b1-notice-once-{key}");
        let conf = format!(
            "html_theme = 'basic'\n{key} = ['.', '.']\n\
             exclude_patterns = ['_build', '_build/html/**']\n"
        );
        let index = ("index.rst", "Title\n=====\n");
        let src = temp_source(&test, &[("conf.py", &conf), index]);
        let out = src.join("_build").join("html");
        let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-qW"]);
        assert!(result.status.success(), "{}", stderr_of(&result));
        assert_eq!(
            stderr_of(&result),
            format!(
                "NOTICE: {key} entry '.': '_build/html' is the output directory and is not copied\n"
            )
        );
    }

    let test = "5b1-notice-once-template";
    let import = "{% import \"m\" as m %}{{ m.a() }}";
    let src = temp_source(
        test,
        &[
            (
                "conf.py",
                "html_static_path = ['st', 'st']\ntemplates_path = ['tpl']\n",
            ),
            ("index.rst", "Title\n=====\n"),
            ("tpl/m", "{% macro a() %}1{% endmacro %}"),
            ("st/a.css_t", import),
            ("st/b.css_t", import),
        ],
    );
    let (result, written, out) = sphinx_build_warnings(test, &src, &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(written, "");
    let stderr = stderr_of(&result);
    assert_eq!(stderr.matches("NOTICE: ").count(), 1, "{stderr}");
    for name in ["a.css", "b.css"] {
        let css = std::fs::read_to_string(out.join("_static").join(name)).unwrap();
        assert_eq!(css, "1", "{name}");
    }
}

/// A directory the files of a setting go to, through a link the user made
/// in the output, is left out with a NOTICE, and what is beside it is copied.
/// A divergence: Sphinx copies the directory into itself until a path is too
/// long. The pattern excludes what is below the directory, not the directory:
/// if a walk ever enters it, an empty `zz/zz` fails the test and nothing is
/// copied into itself. An output directory that is a link itself is the
/// output directory by its resolved path, for both settings.
#[cfg(unix)]
#[test]
fn the_destination_of_a_copy_is_not_copied_into_itself() {
    use std::os::unix::fs::symlink;

    let project = |test: &str, key: &str| {
        let conf = format!(
            "html_theme = 'basic'\n{key} = ['.']\nexclude_patterns = ['_build', 'zz/**']\n"
        );
        let src = temp_source(
            test,
            &[
                ("conf.py", &conf),
                ("index.rst", "Title\n=====\n"),
                ("a/a.txt", "a\n"),
                ("zz/z.txt", "z\n"),
            ],
        );
        std::fs::create_dir(src.join("_build")).unwrap();
        src
    };
    let build = |src: &Path| {
        let out = src.join("_build").join("html");
        let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-qW"]);
        assert!(result.status.success(), "{}", stderr_of(&result));
        assert!(!src.join("zz").join("zz").exists(), "{}", src.display());
        stderr_of(&result)
    };

    let key = "html_static_path";
    let output = "'_build/html' is the output directory and is not copied";
    let src = project("5b1-destination-static", key);
    std::fs::create_dir(src.join("_build").join("html")).unwrap();
    symlink("../../zz", src.join("_build").join("html").join("_static")).unwrap();
    for _ in 0..2 {
        assert_eq!(
            build(&src),
            format!(
                "NOTICE: {key} entry '.': 'zz' is where its files are copied to and is not copied\n\
                 NOTICE: {key} entry '.': {output}\n"
            )
        );
        assert!(src.join("zz").join("a").join("a.txt").is_file());
    }

    for (key, target) in [("html_static_path", "_static"), ("html_extra_path", "")] {
        let src = project(&format!("5b1-destination-link-{key}"), key);
        symlink("../zz", src.join("_build").join("html")).unwrap();
        for _ in 0..2 {
            assert_eq!(
                build(&src),
                format!(
                    "NOTICE: {key} entry '.': 'zz' is the output directory and is not copied\n\
                     NOTICE: {key} entry '.': {output}\n"
                )
            );
            let copied = src.join("zz").join(target);
            assert!(copied.join("a").join("a.txt").is_file(), "{key}");
            assert!(!copied.join("zz").exists(), "{key}");
        }
    }
}

/// The number of paths below `dir`, links not followed.
#[cfg(unix)]
fn paths_below(dir: &Path) -> usize {
    let entries = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap());
    entries
        .map(|entry| match entry.file_type().unwrap().is_dir() {
            true => 1 + paths_below(&entry.path()),
            false => 1,
        })
        .sum()
}

/// A project whose setting `key` is `['st']`, with `st` and the output
/// directory joined by `links`, each a path and its target. `exclude` is a
/// pattern that bounds a walk that goes where it must not.
#[cfg(unix)]
fn linked_output(
    test: &str,
    key: &str,
    exclude: &str,
    files: &[(&str, &str)],
    links: &[(&str, &str)],
) -> PathBuf {
    let conf = format!(
        "html_theme = 'basic'\n{key} = ['st']\nexclude_patterns = ['_build', 'st', '{exclude}']\n"
    );
    let project = [("conf.py", conf.as_str()), ("index.rst", "Title\n=====\n")];
    let src = temp_source(test, &[&project, files].concat());
    for (link, target) in links {
        let link = src.join(link);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(target, link).unwrap();
    }
    src
}

/// Builds a [`linked_output`] with `-qW`: what it prints to stderr.
#[cfg(unix)]
fn build_linked_output(src: &Path) -> String {
    let out = src.join("_build").join("html");
    let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-qW"]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    stderr_of(&result)
}

/// A directory whose place in the output is, through a link the user made,
/// the directory itself is copied onto itself, as Sphinx does: its templates
/// are rendered and nothing is nested. The path counts are Sphinx 9.1.0's
/// (`scratch/final/fix-followup/second.after.out`). A link in it to a
/// directory the walk is inside is still not followed.
#[cfg(unix)]
#[test]
fn a_directory_is_copied_onto_itself() {
    let files = [("st/css/b.css", "b{}\n"), ("st/css/a.css_t", "{{ 1 + 1 }}")];
    for (key, link, rendered, paths) in [
        (
            "html_static_path",
            ("_build/html/_static", "../../st"),
            true,
            16,
        ),
        (
            "html_extra_path",
            ("_build/html/css", "../../st/css"),
            false,
            3,
        ),
    ] {
        let test = format!("5b1-onto-itself-{key}");
        let src = linked_output(&test, key, "css/css/**", &files, &[link]);
        let css = src.join("st").join("css");
        for _ in 0..2 {
            assert_eq!(build_linked_output(&src), "", "{key}");
            assert_eq!(paths_below(&src.join("st")), paths, "{key}");
            let text = std::fs::read_to_string(css.join("a.css")).ok();
            assert_eq!(text.as_deref(), rendered.then_some("2"), "{key}");
        }

        let test = format!("5b1-onto-itself-cycle-{key}");
        let links = [link, ("st/css/loop", ".")];
        let src = linked_output(&test, key, "css/loop/**", &files, &links);
        let out = src.join("_build").join("html");
        let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-q"]);
        let stderr = stderr_of(&result);
        assert!(result.status.success(), "{stderr}");
        let notice = format!(
            "NOTICE: {key} entry 'st': 'css/loop' is a link to a directory that is being \
             copied and is not followed\n"
        );
        assert_eq!(stderr, notice);
        assert_eq!(paths_below(&src.join("st")), paths + 1, "{key}");
    }
}

/// A directory below the entry that files go to, through a link the user
/// made in the output, is left out with a NOTICE; the files around it are
/// copied into it once. A divergence: Sphinx copies the directory into itself
/// until a path is too long. The pattern bounds a walk that enters it to one
/// empty directory. In the last project neither entry writes into itself
/// alone, but each into a directory the other reads.
#[cfg(unix)]
#[test]
fn no_place_a_copy_writes_to_is_copied() {
    let files = [("st/a/z.txt", "z\n"), ("st/a/deep/d.txt", "d\n")];
    for (key, target, link) in [
        (
            "html_static_path",
            "_static",
            ("_build/html/_static/a", "../../../st/a/deep"),
        ),
        ("html_extra_path", "", ("_build/html/a", "../../st/a/deep")),
    ] {
        let test = format!("5b1-written-{key}");
        let src = linked_output(&test, key, "a/deep/**", &files, &[link]);
        for _ in 0..2 {
            assert_eq!(
                build_linked_output(&src),
                format!(
                    "NOTICE: {key} entry 'st': 'a/deep' is where its files are copied to and is \
                     not copied\n"
                )
            );
            let deep = src.join("st").join("a").join("deep");
            assert_eq!(sorted_names(&deep), ["d.txt", "z.txt"], "{key}");
            assert_eq!(paths_below(&src.join("st")), 5, "{key}");
        }

        let test = format!("5b1-written-entries-{key}");
        let up = if target.is_empty() {
            "../.."
        } else {
            "../../.."
        };
        let place = |name: &str| Path::new("_build/html").join(target).join(name);
        let (p, q) = (place("p"), place("q"));
        let src = linked_output(
            &test,
            key,
            "q/in/**",
            &[("one/p/in/p.txt", "p\n"), ("two/q/in/q.txt", "q\n")],
            &[
                (p.to_str().unwrap(), &format!("{up}/two/q/in")),
                (q.to_str().unwrap(), &format!("{up}/one/p/in")),
            ],
        );
        let conf = std::fs::read_to_string(src.join("conf.py")).unwrap();
        std::fs::write(
            src.join("conf.py"),
            conf.replace("['st']", "['one', 'two']"),
        )
        .unwrap();
        for _ in 0..2 {
            assert_eq!(
                build_linked_output(&src),
                format!(
                    "NOTICE: {key} entry 'two': 'q/in' is where its files are copied to and is \
                     not copied\n"
                )
            );
            let paths = ["one", "two"].map(|entry| paths_below(&src.join(entry)));
            assert_eq!(paths, [3, 5], "{key}");
        }
    }
}

/// A link to a directory the walk is inside, and one into the output
/// directory, are left out with a NOTICE each; the files beside them are
/// copied. Sphinx follows them: with two links to their own directory its
/// walk has no practical end. The patterns exclude what is below the links,
/// not the links: if one is ever followed, its directory in the output fails
/// the test, and the walk goes no deeper.
#[cfg(unix)]
#[test]
fn a_link_to_a_directory_being_copied_is_not_followed() {
    use std::os::unix::fs::symlink;

    for (key, target) in [("html_static_path", "_static"), ("html_extra_path", "")] {
        let test = format!("5b1-link-cycle-{key}");
        let conf = format!(
            "html_theme = 'basic'\n{key} = ['assets']\n\
             exclude_patterns = ['assets', '_build', 'one/**', 'two/**', 'out/**', 'sub/up/**']\n"
        );
        let src = temp_source(
            &test,
            &[
                ("conf.py", &conf),
                ("index.rst", "Title\n=====\n"),
                ("assets/a.txt", "a\n"),
                ("assets/sub/z.txt", "z\n"),
            ],
        );
        let assets = src.join("assets");
        symlink(".", assets.join("one")).unwrap();
        symlink(".", assets.join("two")).unwrap();
        symlink("../_build/html/_sources", assets.join("out")).unwrap();
        symlink("..", assets.join("sub").join("up")).unwrap();

        let out = src.join("_build").join("html");
        let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-qW"]);
        assert!(result.status.success(), "{}", stderr_of(&result));
        let notices = [
            (
                "one",
                "is a link to a directory that is being copied and is not followed",
            ),
            ("out", "is the output directory and is not copied"),
            (
                "two",
                "is a link to a directory that is being copied and is not followed",
            ),
            (
                "sub/up",
                "is a link to a directory that is being copied and is not followed",
            ),
        ]
        .map(|(name, reason)| format!("NOTICE: {key} entry 'assets': '{name}' {reason}\n"));
        assert_eq!(stderr_of(&result), notices.concat());
        let copied = out.join(target);
        assert!(copied.join("a.txt").is_file(), "{key}");
        for name in ["one", "two", "out"] {
            assert!(!copied.join(name).exists(), "{key}: {name}");
        }
        assert_eq!(sorted_names(&copied.join("sub")), ["z.txt"], "{key}");
    }
}

/// The files of `html_static_path` and the logo reach `_static/`, those of
/// `html_extra_path` the output directory, in every build; under `-c` each
/// path is relative to the configuration directory
/// (`S5b/plan5b1/probes/ws_static_probe.out`, `write_step_probe2.out`). A
/// static template Jinja2 rejects too is Sphinx's record
/// (`review_coverage_static_do_probe.out`), whose end is this crate's text.
#[test]
fn project_static_and_extra_files_reach_the_output() {
    let index = ("index.rst", "Title\n=====\n");
    let test = "t12c-copies";
    let src = temp_source(
        test,
        &[
            (
                "conf.py",
                "html_static_path = ['_static']\nhtml_extra_path = ['_extra']\n\
                 html_logo = 'logo.png'\n",
            ),
            index,
            ("_static/site.css", "first{}\n"),
            ("_extra/robots.txt", "robots\n"),
            ("logo.png", "png"),
        ],
    );
    let out = out_dir(test);
    for css in ["first{}\n", "second{}\n"] {
        std::fs::write(src.join("_static").join("site.css"), css).unwrap();
        let (src, out) = (src.to_str().unwrap(), out.to_str().unwrap());
        let result = sphinx_build(&[src, out, "-b", "html", "-q"]);
        assert!(result.status.success(), "{}", stderr_of(&result));
        assert_eq!(stderr_of(&result), "");
        let out = Path::new(out);
        let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
        assert_eq!(read(out.join("_static").join("site.css")), css);
        assert_eq!(read(out.join("_static").join("logo.png")), "png");
        assert_eq!(read(out.join("robots.txt")), "robots\n");
    }

    let test = "t12c-copies-confdir";
    let root = temp_source(
        test,
        &[
            (
                "conf/conf.py",
                "html_static_path = ['st']\nhtml_extra_path = ['ex']\n\
                 html_logo = 'img/logo.png'\nhtml_favicon = 'img/fav.ico'\n\
                 templates_path = ['tpl']\n",
            ),
            ("conf/st/c.css", "c\n"),
            ("conf/st/inc.css_t", "{% include \"frag.txt\" %}"),
            ("conf/tpl/frag.txt", "from conf\n"),
            ("conf/ex/robots.txt", "r\n"),
            ("conf/img/logo.png", "png"),
            ("conf/img/fav.ico", "ico"),
            ("src/index.rst", "Title\n=====\n"),
            ("src/st/wrong.css", "w\n"),
            ("src/ex/wrong.txt", "w\n"),
            ("src/tpl/frag.txt", "from src\n"),
        ],
    );
    let conf = root.join("conf");
    let (result, written, out) =
        sphinx_build_warnings(test, &root.join("src"), &["-c", conf.to_str().unwrap()]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert_eq!(written, "");
    let statics = out.join("_static");
    for path in ["c.css", "logo.png", "fav.ico"].map(|name| statics.join(name)) {
        assert!(path.is_file(), "{}", path.display());
    }
    let inc = std::fs::read_to_string(statics.join("inc.css")).unwrap();
    assert_eq!(inc, "from conf");
    assert!(out.join("robots.txt").is_file());
    for path in [statics.join("wrong.css"), out.join("wrong.txt")] {
        assert!(!path.exists(), "{}", path.display());
    }

    let test = "t12c-copies-do";
    let src = temp_source(
        test,
        &[
            ("conf.py", "html_static_path = ['_static']\n"),
            index,
            ("_static/do.css_t", "{% do x %}"),
        ],
    );
    let out = out_dir(test);
    let (result, written) = warning_stream(&src, &out, &[]);
    assert!(result.status.success(), "{}", stderr_of(&result));
    assert!(!out.join("_static").join("do.css").exists());
    // The second `/` too on Windows: `posixpath.join(root, filename)`
    // (`SP/sphinx/util/fileutil.py`).
    let record = "WARNING: Failed to copy a file in html_static_file: <SRCDIR>/_static/do.css_t: ";
    assert!(written.starts_with(record), "{written}");
    assert_eq!(written.lines().count(), 1, "{written}");
}

/// A static template that Jinja2 renders and this crate's template layer
/// cannot ends the build with an error of this crate's own (C20; Sphinx
/// 9.1.0 writes `2.0`, `review_coverage_static_do_probe.out`), worded by
/// `TemplateError::message` (I-5).
#[test]
fn a_static_template_the_layer_cannot_render_exits_two() {
    let test = "t12c-static-template";
    let files = [
        ("conf.py", "html_static_path = ['_static']\n"),
        ("index.rst", "Title\n=====\n"),
        ("_static/round.css_t", "{{ 1.5|round }}"),
    ];
    let stream = crash_stream(test, &files, &[], &[]);
    assert_eq!(
        stream,
        configuration_error(
            "sphinx-ultra cannot render template '_static/round.css_t' (line 1): \
             round or pprint filter: round"
        )
    );
    let out = std::env::temp_dir().join(format!("sphinx-ultra-e2e-{test}"));
    assert!(!out.join("_static").join("round.css").exists());
}

/// A configuration error that ends a native build once it has started comes
/// after the records so far, which reach stderr and the `-w` file, and the
/// exit status is 1. A template bridge ends the build before a document is
/// read, so only the configuration has a record then.
#[test]
fn a_native_build_that_ends_in_a_configuration_error_keeps_its_records() {
    let logo = "WARNING: logo file 'missing.png' does not exist\n";
    for (test, line, records, last, error) in [
        (
            "5b1-native-error-template",
            "html_static_path = ['_static']\n",
            format!("{logo}{IMAGE_RECORD}"),
            "image file not readable: missing.png",
            "Error: sphinx-ultra cannot render template '_static/round.css_t'",
        ),
        (
            "5b1-native-error-bridge",
            "template_bridge = 'a.B'\n",
            logo.to_string(),
            "logo file 'missing.png' does not exist",
            "Error: template_bridge is set to 'a.B': sphinx-ultra renders pages with its built-in \
             template loader and cannot load a template bridge\n",
        ),
    ] {
        let conf = format!("html_logo = 'missing.png'\n{line}");
        let src = temp_source(
            test,
            &[
                ("conf.py", &conf),
                ("index.rst", IMAGE),
                ("_static/round.css_t", "{{ 1.5|round }}"),
            ],
        );
        let (result, written) = native_warning_stream(&src, &out_dir(test));
        let stderr = stderr_of(&result);
        assert_eq!(result.status.code(), Some(1), "{test}: {stderr}");
        assert_eq!(written, records, "{test}");
        assert_eq!(stderr.matches(last).count(), 1, "{test}: {stderr}");
        let (before, after) = stderr.split_once(error).expect(&stderr);
        assert!(before.contains(last), "{test}: {stderr}");
        assert!(!after.contains("WARN"), "{test}: {stderr}");
    }
}

/// A configuration error that ends a native build before it starts leaves a
/// `-w` file with the records so far, empty when there are none, as one that
/// ends it later does and as sphinx-build mode always does. The error itself
/// goes to stderr only, and the exit status is 1.
#[test]
fn a_native_configuration_error_leaves_a_warning_file() {
    let logo = "WARNING: logo file 'missing.png' does not exist\n";
    let mapping = "ERROR: Invalid value `5` in intersphinx_mapping['a']. Expected a two-element \
                   tuple or list.\n";
    let sidebars = "Error: Values in 'html_sidebars' must be a list of strings.";
    for (test, file, text, records, error) in [
        (
            "5b1-native-config-file",
            "sphinx-ultra.yaml",
            "html_static_path: 5\n",
            String::new(),
            "Error: invalid config file ",
        ),
        (
            "5b1-native-config-yaml-value",
            "sphinx-ultra.yaml",
            "html_logo: missing.png\nhtml_sidebars:\n  '**': x.html\n",
            logo.to_string(),
            sidebars,
        ),
        (
            "5b1-native-config-value",
            "conf.py",
            "html_logo = 'missing.png'\nhtml_sidebars = {'**': 'x.html'}\n",
            logo.to_string(),
            sidebars,
        ),
        (
            "5b1-native-config-intersphinx",
            "conf.py",
            "extensions = ['sphinx.ext.intersphinx']\nhtml_logo = 'missing.png'\n\
             intersphinx_mapping = {'a': 5}\n",
            format!("{logo}{mapping}"),
            "Error: Invalid `intersphinx_mapping` configuration (1 error).",
        ),
    ] {
        let src = temp_source(test, &[(file, text), ("index.rst", "Title\n=====\n")]);
        if file != "conf.py" {
            std::fs::remove_file(src.join("conf.py")).unwrap();
        }
        let out = out_dir(test);
        let log = out.with_extension("w");
        // Of an earlier build.
        std::fs::write(&log, "stale\n").unwrap();
        let result = build(&src, &out, &["-w", log.to_str().unwrap()]);
        let stderr = stderr_of(&result);
        assert_eq!(result.status.code(), Some(1), "{test}: {stderr}");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), records, "{test}");
        assert_eq!(stderr.matches(error).count(), 1, "{test}: {stderr}");
    }
}

/// A `-w` path that cannot be opened, here a directory, does not hide the
/// configuration error that ends a native build before it starts.
#[test]
fn a_native_configuration_error_outlives_a_failed_warning_file() {
    for (test, file, text, error) in [
        (
            "5b1-native-w-dir-file",
            "sphinx-ultra.yaml",
            "html_static_path: 5\n",
            "Error: invalid config file ",
        ),
        (
            "5b1-native-w-dir-value",
            "conf.py",
            "html_sidebars = {'**': 'x.html'}\n",
            "Error: Values in 'html_sidebars' must be a list of strings.",
        ),
        (
            "5b1-native-w-dir-intersphinx",
            "conf.py",
            "extensions = ['sphinx.ext.intersphinx']\nintersphinx_mapping = {'a': 5}\n",
            "Error: Invalid `intersphinx_mapping` configuration (1 error).",
        ),
    ] {
        let src = temp_source(test, &[(file, text), ("index.rst", "Title\n=====\n")]);
        if file != "conf.py" {
            std::fs::remove_file(src.join("conf.py")).unwrap();
        }
        let log = src.join("log");
        std::fs::create_dir(&log).unwrap();
        let result = build(&src, &out_dir(test), &["-w", log.to_str().unwrap()]);
        let stderr = stderr_of(&result);
        assert_eq!(result.status.code(), Some(1), "{test}: {stderr}");
        assert_eq!(stderr.matches("Error: ").count(), 1, "{test}: {stderr}");
        assert!(stderr.contains(error), "{test}: {stderr}");
        // Its records are still told.
        let record = "Invalid value `5` in intersphinx_mapping['a']";
        let told = test.ends_with("intersphinx");
        assert_eq!(stderr.contains(record), told, "{test}: {stderr}");
    }
}

/// A native configuration file that names a theme this crate does not have
/// prints the NOTICE of a `conf.py`, with nothing about `-D`, which the
/// subcommand does not take. An empty name ends the build with Sphinx's
/// theme error and no NOTICE.
#[test]
fn a_native_configuration_file_names_a_theme_that_is_not_built_in() {
    let native = |test: &str, text: &str, notices: usize| {
        let files = [("sphinx-ultra.yaml", text), ("index.rst", "Title\n=====\n")];
        let src = temp_source(test, &files);
        // `conf.py` would be read in the file's place.
        std::fs::remove_file(src.join("conf.py")).unwrap();
        let out = out_dir(test);
        let (result, written) = native_warning_stream(&src, &out);
        let stderr = stderr_of(&result);
        assert_eq!(
            stderr.matches("NOTICE").count(),
            notices,
            "{test}: {stderr}"
        );
        assert!(!stderr.contains("-D "), "{test}: {stderr}");
        (result.status.code(), stderr, written, out)
    };
    for (test, options, ignored) in [
        ("5b1-native-theme-notice", "", false),
        (
            "t12d-native-yaml-options",
            "html_theme_options:\n  nosuch: 1\n",
            true,
        ),
    ] {
        let (code, stderr, written, out) = native(test, &format!("html_theme: furo\n{options}"), 1);
        assert_eq!(code, Some(0), "{test}: {stderr}");
        assert!(
            stderr.contains(&fallback_notice("furo", ignored)),
            "{test}: {stderr}"
        );
        assert_eq!(written, "", "{test}");
        assert!(out.join("_static").join("alabaster.css").is_file());
    }

    let (code, stderr, written, _) = native("t12d-native-empty-name", "html_theme: ''\n", 0);
    assert_eq!(code, Some(2), "{stderr}");
    let report = "\nTheme error!\n\n    sphinx.errors.ThemeError: no theme named '' found \
                  (missing theme.toml?)\n";
    assert_eq!(written, report);
    assert!(stderr.ends_with(report), "{stderr}");
}

/// A `conf.py` whose text shows that Sphinx cannot load it gets one NOTICE,
/// before those of what the reader drops from it; the build goes on, and
/// neither `-w` nor `-W` sees it. One that is not UTF-8 ends the build.
/// Sphinx 9.1.0 ends each of them with exit status 2 but the one whose
/// `raise` does not run (scratch `plan5b2/probes/p01_conf_load.out`).
#[test]
fn a_conf_py_sphinx_cannot_load_gets_one_notice() {
    let project = |test: &str, conf: &[u8]| {
        let src = temp_source(test, &[("index.rst", "Title\n=====\n")]);
        std::fs::write(src.join("conf.py"), conf).unwrap();
        src
    };
    let bracket = "project = 'p'\nextensions = [\n    'a',\n";
    let raise = "project = 'p'\nraise ValueError('boom')\n";
    let raised = "a raise statement at the top level";
    let dropped = "unsupported statement dropped: raise ValueError('boom')";
    for (test, conf, extra, reason, second) in [
        (
            "t45-bracket",
            bracket,
            &[][..],
            "a bracket that is never closed",
            "unsupported value for 'extensions' dropped",
        ),
        ("t45-raise", raise, &[], raised, dropped),
        ("t45-raise-w", raise, &["-W"], raised, dropped),
    ] {
        let src = project(test, conf.as_bytes());
        let (result, written) = warning_stream(&src, &out_dir(test), extra);
        let stderr = stderr_of(&result);
        assert_eq!(result.status.code(), Some(0), "{test}: {stderr}");
        assert_eq!(written, "", "{test}");
        let place = format!("NOTICE: {}:2: ", src.join("conf.py").display());
        let mut lines = stderr.lines();
        let notice = format!(
            "{place}Sphinx cannot load this conf.py ({reason}) and stops with a configuration \
             error; sphinx-ultra builds with the values it can read"
        );
        assert_eq!(lines.next(), Some(notice.as_str()), "{test}: {stderr}");
        let line = lines.next().unwrap_or_default();
        assert!(
            line.starts_with(&format!("{place}{second}")),
            "{test}: {stderr}"
        );
        assert_eq!(stderr.matches("cannot load").count(), 1, "{test}: {stderr}");
    }

    // The build ends here too: the NOTICE does not say that it goes on.
    let test = "t45-unevaluable";
    let src = project(test, b"source_suffix = {f(): 1\n");
    let out = out_dir(test);
    let log = out.with_extension("w");
    let _ = std::fs::remove_file(&log);
    let args = [&src, &out].map(|path| path.to_str().unwrap());
    let result = sphinx_build(&[args[0], args[1], "-q", "-w", log.to_str().unwrap()]);
    let stderr = stderr_of(&result);
    assert_eq!(result.status.code(), Some(2), "{stderr}");
    let report = configuration_error(
        "cannot evaluate source_suffix (conf.py, line 1: unsupported expression): sphinx-ultra \
         reads conf.py without running it, so source_suffix must be a string, list, tuple or dict \
         literal; set it with -D source_suffix=... to build without editing conf.py (the override \
         is one suffix, read as reStructuredText)",
    );
    assert_eq!(std::fs::read_to_string(&log).unwrap(), report);
    let notice = format!(
        "NOTICE: {}:1: Sphinx cannot load this conf.py (a bracket that is never closed) and stops \
         with a configuration error\n",
        src.join("conf.py").display()
    );
    assert_eq!(stderr, format!("{notice}{report}"));

    let test = "t45-raise-in-a-block";
    let conf = b"if False:\n    raise ValueError('no')\nproject = 'p'\n";
    let src = project(test, conf);
    let (result, written) = warning_stream(&src, &out_dir(test), &[]);
    let stderr = stderr_of(&result);
    assert_eq!(result.status.code(), Some(0), "{stderr}");
    assert_eq!(written, "");
    assert!(!stderr.contains("cannot load"), "{stderr}");

    let test = "t45-latin-1";
    let src = project(test, b"project = 'caf\xe9'\n");
    let out = out_dir(test);
    let log = out.with_extension("w");
    let _ = std::fs::remove_file(&log);
    let args = [&src, &out].map(|path| path.to_str().unwrap());
    let result = sphinx_build(&[args[0], args[1], "-q", "-w", log.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(2), "{}", stderr_of(&result));
    let report = configuration_error(&format!(
        "cannot read {}: sphinx-ultra reads conf.py as UTF-8, and this file is not (Sphinx reads \
         it by its coding line)",
        src.join("conf.py").display()
    ));
    assert_eq!(std::fs::read_to_string(&log).unwrap(), report);
    assert_eq!(stderr_of(&result), report);
}

/// A link in the sources to a directory around it is not followed, with a
/// NOTICE for each: Sphinx reads the documents of every level again, and does
/// not end where a directory holds two such links (`p01_links.out` A1, A2).
#[cfg(unix)]
#[test]
fn a_link_cycle_in_the_sources_is_not_followed() {
    let test = "t44-source-links";
    let index = "Title\n=====\n\n.. toctree::\n\n   a\n";
    let files = [("conf.py", ""), ("index.rst", index), ("a.rst", "A\n=\n")];
    let src = temp_source(test, &files);
    for link in ["l2", "l1"] {
        std::os::unix::fs::symlink(".", src.join(link)).unwrap();
    }
    let out = out_dir(test);
    let (result, written) = warning_stream(&src, &out, &[]);
    let stderr = stderr_of(&result);
    assert_eq!(result.status.code(), Some(0), "{stderr}");
    assert_eq!(written, "");
    let notice = |link: &str| {
        format!(
            "NOTICE: document discovery: '{link}' is a link to a directory that is being read \
             and is not followed\n"
        )
    };
    assert_eq!(stderr, notice("l1") + &notice("l2"));
    assert!(out.join("index.html").is_file());
    assert!(out.join("a.html").is_file());
    assert!(!out.join("l1").exists());
    assert!(!out.join("l2").exists());
}

/// The sum of the output's sizes follows no link and never ends a build: a
/// link cycle, a broken link and a link to a large directory in the output
/// change neither the exit status nor the size (`p01_size_sum.out` S0 to S3).
#[cfg(unix)]
#[test]
fn a_link_in_the_output_does_not_end_the_build() {
    use std::os::unix::fs::symlink;

    let index = ("index.rst", "Title\n=====\n");
    let output_with_links = |test: &str| {
        let out = out_dir(test);
        std::fs::create_dir_all(out.join("keep")).unwrap();
        symlink(".", out.join("keep").join("loop")).unwrap();
        symlink("nowhere", out.join("gone")).unwrap();
        out
    };

    let test = "t44-output-links";
    let src = temp_source(test, &[("conf.py", ""), index]);
    let out = output_with_links(test);
    let (result, written) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(written, "");
    assert_eq!(stderr_of(&result), "");

    let size = |out: &Path| -> f64 {
        let result = build(&src, out, &[]);
        let stderr = stderr_of(&result);
        assert_eq!(result.status.code(), Some(0), "{stderr}");
        let sizes: Vec<&str> = stderr
            .lines()
            .filter_map(|line| line.split_once("Output size: ")?.1.strip_suffix(" MB"))
            .collect();
        assert_eq!(sizes.len(), 1, "{stderr}");
        sizes[0].parse().unwrap()
    };
    let test = "t44-output-size";
    let out = out_dir(test);
    std::fs::create_dir_all(&out).unwrap();
    let without_links = size(&out);
    let big = out_dir("t44-output-size-big");
    std::fs::create_dir_all(&big).unwrap();
    std::fs::write(big.join("f.bin"), vec![b'x'; 3_000_000]).unwrap();
    let out = output_with_links(test);
    symlink(&big, out.join("big")).unwrap();
    let with_links = size(&out);
    assert!(
        (with_links - without_links).abs() < 0.5,
        "{without_links} MB, with links {with_links} MB"
    );

    // Sphinx builds this too, with one record: `cannot copy static file
    // FileExistsError(17, 'File exists')` (`p01_links.out` B1).
    let conf = "html_static_path = ['st']\nexclude_patterns = ['_build']\n";
    let files = [("conf.py", conf), index, ("st/css/a.css", "a{}\n")];
    let src = temp_source("t44-static-link", &files);
    symlink(".", src.join("st").join("css").join("loop")).unwrap();
    let out = src.join("_build").join("html");
    std::fs::create_dir_all(&out).unwrap();
    symlink("../../st", out.join("_static")).unwrap();
    let (result, written) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(written, "");
    assert_eq!(
        stderr_of(&result),
        "NOTICE: html_static_path entry 'st': 'css/loop' is a link to a directory that is being \
         copied and is not followed\n"
    );
}

/// Sphinx 9.1.0 writes these files with these lines
/// (`S5b/plan5b2/probes/p03_index_pages.out`, 1 and 2; `S5b/t17/real_build.out`).
#[test]
fn index_pages_are_written_beside_the_documents() {
    let test = "t17-index-pages";
    let document = "Root\n====\n\n.. py:module:: m\n\n.. index:: single: entry\n\ntext\n";
    let src = temp_source(test, &[("conf.py", ""), ("index.rst", document)]);
    let (result, written, out) = sphinx_build_warnings(test, &src, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(written, "");
    assert_eq!(stderr_of(&result), "");
    for (name, texts) in [
        (
            "genindex.html",
            &[
                "<h1 id=\"index\">Index</h1>",
                "<a href=\"index.html#index-0\">entry</a>",
            ][..],
        ),
        ("py-modindex.html", &["<h1>Python Module Index</h1>"]),
        (
            "search.html",
            &["<h1 id=\"search-documentation\">Search</h1>"],
        ),
    ] {
        let page = std::fs::read_to_string(out.join(name)).unwrap();
        for text in texts {
            assert!(page.contains(text), "{name}: {text}\n{page}");
        }
    }

    let test = "t17-no-genindex";
    let (result, _, out) = sphinx_build_warnings(test, &src, &["-D", "html_use_index=0"]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert!(!out.join("genindex.html").exists());
    assert!(out.join("search.html").is_file());
}

/// `searchindex.js` holds Sphinx's `env.version`: the versions of its own
/// domains and those of the loaded extensions that declare one, whatever
/// their order in `extensions` (`S5b/plan5b2/probes/p04_envversion.out`;
/// `S5b/t18b/a/envversion_vs_sphinx.out`).
#[test]
fn the_search_index_names_the_env_versions_of_loaded_extensions() {
    let base = r#""sphinx":66,"sphinx.domains.c":3,"sphinx.domains.changeset":1,"sphinx.domains.citation":1,"sphinx.domains.cpp":9,"sphinx.domains.index":1,"sphinx.domains.javascript":3,"sphinx.domains.math":2,"sphinx.domains.python":4,"sphinx.domains.rst":2,"sphinx.domains.std":2"#;
    let rows: [(&str, &str, &[&str], &str); 5] = [
        ("none", "project = 'P'\n", &[], ""),
        (
            "intersphinx",
            "extensions = ['sphinx.ext.intersphinx']\n",
            &[],
            r#","sphinx.ext.intersphinx":1"#,
        ),
        (
            "all-three",
            "extensions = ['sphinx.ext.viewcode', 'sphinx.ext.todo', 'sphinx.ext.intersphinx']\n",
            &[],
            r#","sphinx.ext.intersphinx":1,"sphinx.ext.todo":2,"sphinx.ext.viewcode":1"#,
        ),
        (
            "without-a-version",
            "extensions = ['sphinx.ext.autodoc', 'sphinx.ext.mathjax']\n",
            &[],
            "",
        ),
        (
            "override",
            "extensions = ['sphinx.ext.todo']\n",
            &[
                "-D",
                "extensions=sphinx.ext.intersphinx,sphinx.ext.viewcode",
            ],
            r#","sphinx.ext.intersphinx":1,"sphinx.ext.viewcode":1"#,
        ),
    ];
    for (row, conf, extra, extras) in rows {
        let test = format!("t18b-envversion-{row}");
        let src = temp_source(&test, &[("conf.py", conf), ("index.rst", "Index\n=====\n")]);
        let (result, written, out) = sphinx_build_warnings(&test, &src, extra);
        assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
        assert_eq!(written, "", "{row}");
        assert_eq!(stderr_of(&result), "", "{row}");
        let index = std::fs::read_to_string(out.join("searchindex.js")).unwrap();
        let expected = format!("\"envversion\":{{{base}{extras}}}");
        assert!(index.contains(&expected), "{row}: {expected}\n{index}");
    }
}

/// Sphinx writes `.buildinfo`, then `searchindex.js`, then `objects.inv`
/// (`SP/sphinx/builders/html/__init__.py:680-683`, `:1264-1266`). A
/// `.buildinfo` it cannot write is a record; one of the other two ends the
/// build (`S5b/plan5b2/probes/p04_finish_order.out`, 3).
#[test]
fn the_final_writers_run_in_sphinx_order() {
    let test = "t18b-final-writers";
    let document = "Index\n=====\n\n.. py:function:: f()\n";
    let src = temp_source(
        test,
        &[("conf.py", "project = 'P'\n"), ("index.rst", document)],
    );
    let build_beside = |directory: &str, extra: &[&str]| {
        let out = out_dir(test);
        std::fs::create_dir_all(out.join(directory)).unwrap();
        let (result, written) = warning_stream(&src, &out, extra);
        (result, written, out)
    };

    let (result, _, out) = build_beside("searchindex.js", &[]);
    assert_eq!(result.status.code(), Some(2), "{}", stderr_of(&result));
    assert!(out.join(".buildinfo").is_file());
    assert!(!out.join("objects.inv").exists());

    let (result, _, out) = build_beside("objects.inv", &[]);
    assert_eq!(result.status.code(), Some(2), "{}", stderr_of(&result));
    assert!(out.join(".buildinfo").is_file());
    assert!(out.join("searchindex.js").is_file());

    for (extra, code) in [(&[][..], 0), (&["-W"][..], 1)] {
        let (result, written, out) = build_beside(".buildinfo", extra);
        assert_eq!(result.status.code(), Some(code), "{}", stderr_of(&result));
        assert_eq!(written.lines().count(), 1, "{written}");
        // The rest of the line is the platform's text of the error.
        let record = "WARNING: Failed to write build info file: ";
        assert!(written.starts_with(record), "{written}");
        assert!(out.join("searchindex.js").is_file());
        assert!(out.join("objects.inv").is_file());
    }
}

/// The documents of the page pins: each has one resolve record, and `a`,
/// an orphan, is the first page written.
const PAGE_DOCUMENTS: [(&str, &str); 3] = [
    (
        "index.rst",
        "Index\n=====\n\n.. toctree::\n\n   b\n\n:ref:`nolabel-index`\n",
    ),
    ("a.rst", ":orphan:\n\nA\n=\n\n:ref:`nolabel-a`\n"),
    ("b.rst", "B\n=\n\n:ref:`nolabel-b`\n"),
];

/// The resolve record of each of [`PAGE_DOCUMENTS`].
const RECORD_A: &str = "<SRCDIR>/a.rst:6: WARNING: undefined label: 'nolabel-a' [ref.ref]\n";
const RECORD_B: &str = "<SRCDIR>/b.rst:4: WARNING: undefined label: 'nolabel-b' [ref.ref]\n";
const RECORD_INDEX: &str =
    "<SRCDIR>/index.rst:8: WARNING: undefined label: 'nolabel-index' [ref.ref]\n";

/// The five pages of [`PAGE_DOCUMENTS`].
const ALL_PAGES: [&str; 5] = [
    "a.html",
    "b.html",
    "genindex.html",
    "index.html",
    "search.html",
];

/// [`PAGE_DOCUMENTS`] with `conf` and `files`.
fn page_project<'a>(conf: &'a str, files: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    [&[("conf.py", conf)], &PAGE_DOCUMENTS[..], files].concat()
}

/// A project's `layout.html`: the theme's with `footer` as the block of
/// that name, after `head`.
fn footer_layout(head: &str, footer: &str) -> String {
    format!("{{% extends \"!layout.html\" %}}{head}{{% block footer %}}{footer}{{% endblock %}}")
}

/// The report of the `ThemeError` Sphinx 9.1.0 raises for page `a` when a
/// template function raises `reason`.
fn page_a_theme_error(reason: &str) -> String {
    crash_report(
        Some("Theme error"),
        &format!(
            "sphinx.errors.ThemeError: An error happened in rendering the page a.\n    \
             Reason: {reason}"
        ),
        Some("<SRCDIR>/a.rst"),
    )
}

/// The `-w` stream of a build that a page ends with exit status 2, after
/// it wrote `pages`: stderr holds `notices`, then the same stream.
fn page_failure_stream(
    test: &str,
    files: &[(&str, &str)],
    extra: &[&str],
    notices: &str,
    pages: &[&str],
) -> String {
    let (stderr, written) = exit_two_streams(test, files, &[], extra, pages);
    assert_eq!(stderr, format!("{notices}{written}"), "{test}");
    written
}

/// The message of the one [`configuration_error`] that `stream` holds after
/// `before`.
fn configuration_message<'a>(stream: &'a str, before: &str) -> &'a str {
    let head = format!("{before}{}", configuration_error(""));
    stream
        .strip_prefix(head.trim_end_matches('\n'))
        .and_then(|message| message.strip_suffix('\n'))
        .unwrap_or_else(|| panic!("{head}\n{stream}"))
}

/// The files below `dir` with their bytes, by path relative to it, spelled
/// with `/`.
fn files_below(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, prefix: &str, files: &mut BTreeMap<String, Vec<u8>>) {
        for name in sorted_names(dir) {
            let path = dir.join(&name);
            let relative = format!("{prefix}{name}");
            if path.is_dir() {
                walk(&path, &format!("{relative}/"), files);
            } else {
                files.insert(relative, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut files = BTreeMap::new();
    walk(dir, "", &mut files);
    files
}

/// The [`files_below`] an output directory that are not the build's cache.
fn output_files(out: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = files_below(out);
    files.retain(|name, _| !name.starts_with(".sphinx-ultra-cache/"));
    files
}

/// A build of `src` into `out`, as it is, that succeeds and prints nothing:
/// the files it leaves outside its cache.
fn silent_build(src: &Path, out: &Path) -> BTreeMap<String, Vec<u8>> {
    let (result, written) = warning_stream(src, out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(written, "", "{}", out.display());
    assert_eq!(stderr_of(&result), "", "{}", out.display());
    output_files(out)
}

/// A page that cannot be rendered ends the build with exit status 2 at that
/// page: its records are in the stream, those of later pages are not, and
/// the pages before it are on disk. A file a page links and cannot check is
/// Sphinx 9.1.0's `ThemeError`; a template this crate's layer cannot render
/// is an error of this crate's own, which says when Sphinx fails too, but
/// for the block that prints itself: Sphinx fails there with a
/// `RecursionError`, and the error does not say so. Sphinx builds the
/// projects of `import` and `method` (a divergence, C20).
//
// oracle: S5b/t18b/c/probe_c.out, 22.1 to 22.8.
#[test]
fn page_failures_end_the_build_where_sphinx_ends_it() {
    const PROJECT: &str = "project = 'P'\n";
    const TEMPLATES: &str = "project = 'P'\ntemplates_path = ['_templates']\n";
    let directory = page_a_theme_error("IsADirectoryError(21, 'Is a directory')");

    let css = |entry: &str| format!("{PROJECT}html_css_files = ['{entry}']\n");
    let query = page_a_theme_error(
        "ThemeError(\"Local asset file paths must not contain query strings: \
         '_static/a?b.css'\")",
    );
    for (row, conf, extra, report) in [
        ("css", css(""), &[][..], &directory),
        (
            "style",
            PROJECT.to_string(),
            &["-D", "html_style="],
            &directory,
        ),
        ("query", css("a?b.css"), &[], &query),
    ] {
        let test = format!("t18b-page-failure-{row}");
        let files = page_project(&conf, &[]);
        assert_eq!(
            page_failure_stream(&test, &files, extra, "", &[]),
            format!("{RECORD_A}{report}"),
            "{row}"
        );
    }

    let conf = format!("{PROJECT}html_sidebars = {{'b': ['nosuch.html']}}\n");
    let files = page_project(&conf, &[]);
    let test = "t18b-page-failure-sidebar";
    let stream = page_failure_stream(test, &files, &[], "", &["a.html"]);
    let message = configuration_message(&stream, &format!("{RECORD_A}{RECORD_B}"));
    assert!(
        message.starts_with("sphinx-ultra cannot render template "),
        "{message}"
    );
    for part in ["missing template", "nosuch.html", " for the page 'b'"] {
        assert!(message.contains(part), "{part}: {message}");
    }
    assert!(
        message.ends_with("; Sphinx 9.1.0 fails on this template too"),
        "{message}"
    );

    let import = "{% from \"m.html\" import box %}";
    let macros = "{% macro box() %}[{% block i %}base{% endblock %}]{% endmacro %}\
                  {% macro plain() %}P{% endmacro %}";
    let import_notice = "NOTICE: template 'layout.html', line 1: import without context: macros \
                         of the imported template see the caller's context in sphinx-ultra and \
                         not in Sphinx\n";
    for (row, layout, notices, message) in [
        (
            "import",
            footer_layout(import, "{{ box() }}"),
            import_notice,
            "import of a block-holding macro: macro box of 'm.html' for the page 'a'",
        ),
        (
            "method",
            footer_layout("", "[{{ project.startswith('P') }}]"),
            "",
            "Python method or operator: string has no method named startswith for the page 'a'",
        ),
        (
            "do",
            footer_layout("", "{% do 1 %}"),
            "",
            "do statement for the page 'a'; Sphinx 9.1.0 fails on this template too",
        ),
    ] {
        let test = format!("t18b-page-failure-{row}");
        let templates = [
            ("_templates/layout.html", layout.as_str()),
            ("_templates/m.html", macros),
        ];
        let files = page_project(TEMPLATES, &templates);
        let error = configuration_error(&format!(
            "sphinx-ultra cannot render template 'layout.html' (line 1): {message}"
        ));
        assert_eq!(
            page_failure_stream(&test, &files, &[], notices, &[]),
            format!("{RECORD_A}{error}"),
            "{row}"
        );
    }

    // The recursion ends in this error and not in an overflow of the stack.
    let layout = footer_layout("", "{{ self.footer() }}");
    let files = page_project(TEMPLATES, &[("_templates/layout.html", &layout)]);
    let stream = page_failure_stream("t18b-page-failure-recursion", &files, &[], "", &[]);
    let message = configuration_message(&stream, RECORD_A);
    assert!(
        message.starts_with("sphinx-ultra cannot render template "),
        "{message}"
    );
    assert!(
        message.ends_with("render failure: recursion limit exceeded for the page 'a'"),
        "{message}"
    );
}

/// A project written for a theme that is not built in renders on alabaster
/// with its own templates (D1). A sidebar no template directory has is left
/// out with one NOTICE per build, which `-W` does not count; a project
/// template that extends one of the theme's ends the build with an error
/// that names the theme.
//
// This crate's own behaviour: Sphinx 9.1.0 has the theme or stops
// (`S5b/t18b/c/probe_c.out`, 23.1 to 23.3).
#[test]
fn a_theme_that_is_not_built_in_meets_the_projects_own_templates() {
    let theme = fallback_notice("furo", false);
    let sidebar = "NOTICE: html_sidebars names the template 'sidebar/brand.html', which \
                   sphinx-ultra does not have: html_theme 'furo' is not built in and the build \
                   uses alabaster; the sidebar is left out\n";
    let conf = "project = 'P'\nhtml_theme = 'furo'\n\
                html_sidebars = {'**': ['sidebar/brand.html', 'searchbox.html']}\n";

    let test = "t18b-furo-sidebar";
    let src = temp_source(test, &page_project(conf, &[]));
    let out = out_dir(test);
    let (result, written) = warning_stream(&src, &out, &[]);
    let stderr = srcdir_spelled(&result.stderr, &src);
    assert_eq!(result.status.code(), Some(0), "{stderr}");
    assert_eq!(written, format!("{RECORD_A}{RECORD_B}{RECORD_INDEX}"));
    assert!(stderr.starts_with(&theme), "{stderr}");
    assert_eq!(stderr.matches(sidebar).count(), 1, "{stderr}");
    assert_eq!(
        stderr.replacen(&theme, "", 1).replacen(sidebar, "", 1),
        written
    );
    assert_eq!(html_pages(&out), ALL_PAGES.map(PathBuf::from));
    let index = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(index.contains("id=\"searchbox\""), "{index}");

    let test = "t18b-furo-strict";
    let files = [
        ("conf.py", conf),
        ("index.rst", "Index\n=====\n\n.. toctree::\n\n   b\n"),
        ("a.rst", ":orphan:\n\nA\n=\n"),
        ("b.rst", "B\n=\n"),
    ];
    let src = temp_source(test, &files);
    let (result, written) = warning_stream(&src, &out_dir(test), &["-W"]);
    let stderr = stderr_of(&result);
    assert_eq!(result.status.code(), Some(0), "{stderr}");
    assert_eq!(stderr, format!("{theme}{sidebar}"));
    assert_eq!(written, "");

    let conf = "project = 'P'\nhtml_theme = 'furo'\ntemplates_path = ['_templates']\n";
    let page = [("_templates/page.html", "{% extends \"furo/page.html\" %}")];
    let files = page_project(conf, &page);
    let stream = page_failure_stream("t18b-furo-template", &files, &[], &theme, &[]);
    let message = configuration_message(&stream, RECORD_A);
    for part in ["missing template", "furo/page.html", " for the page 'a'"] {
        assert!(message.contains(part), "{part}: {message}");
    }
    assert!(
        message.ends_with(
            "; html_theme 'furo' is not built into sphinx-ultra, which renders the project with \
             alabaster and has no template of that theme"
        ),
        "{message}"
    );
}

/// A crash of the writer on the second of four pages: every resolve record
/// of that page stands before the report, no later page has one, and the
/// first page and its source stay on disk. Nothing of the crashing page, no
/// final file and no environment is written.
//
// oracle: Sphinx 9.1.0 writes the same files and records
// (S5b/plan5b2/probes/p04_crash_pages.out, 2; S5b/t18b/c/probe_c.out, 24).
#[test]
fn a_crash_on_a_page_leaves_the_pages_before_it() {
    let files = [
        ("conf.py", "project = 'P'\n"),
        (
            "index.rst",
            "Index\n=====\n\n.. toctree::\n\n   a\n   b\n   c\n\n:ref:`nolabel-index`\n",
        ),
        ("a.rst", "A\n=\n\n:ref:`nolabel-a`\n"),
        (
            "b.rst",
            "B\n=\n\n:ref:`nolabel-b1`\n\n.. confval:: answer\n   \
             :type: https://example.org/int\n\n:ref:`nolabel-b2`\n",
        ),
        ("c.rst", "C\n=\n\n:ref:`nolabel-c`\n"),
    ];
    let test = "t18b-crash-on-a-page";
    assert_eq!(
        resolve_crash_stream(test, &files, &[], &[], &["a.html"]),
        format!(
            "\
<SRCDIR>/a.rst:4: WARNING: undefined label: 'nolabel-a' [ref.ref]
<SRCDIR>/b.rst:4: WARNING: undefined label: 'nolabel-b1' [ref.ref]
<SRCDIR>/b.rst:9: WARNING: undefined label: 'nolabel-b2' [ref.ref]
{}",
            crash_report(None, "AssertionError", Some("<SRCDIR>/b.rst:6"))
        )
    );
    // `out_dir` would empty it.
    let out = std::env::temp_dir().join(format!("sphinx-ultra-e2e-{test}"));
    assert_eq!(sorted_names(&out.join("_sources")), ["a.rst.txt"]);
    assert!(out.join("_static").is_dir());
    for name in ["b.html", ".buildinfo", "searchindex.js", "objects.inv"] {
        assert!(!out.join(name).exists(), "{name}");
    }
    assert!(!out.join(".sphinx-ultra-cache").join("env.bin").exists());
}

/// A table that writes its column widths and has a column of width zero
/// crashes the writer of its page: under `:widths: grid` or the class
/// `colwidths-given` for a grid with a column of no characters, and under
/// that class for a `list-table` of more than 100 columns, whose default
/// width is `100 // columns`. The report follows the read records of every
/// page and the resolve records up to and with the crashing page's own; the
/// page before it stays on disk, and nothing of the page or after it does.
//
// oracle: Sphinx 9.1.0 writes the same files and records, and ends with the
// same exception (S5b/t22/probe_zero.out).
#[test]
fn a_table_column_of_width_zero_ends_the_build_as_sphinx_does() {
    let columns = format!(
        ".. list-table::\n   :class: colwidths-given\n\n   * - x\n{}",
        "     - x\n".repeat(100)
    );
    // The table, its line in the report and the line of the label after it.
    for (name, table, line, label_line) in [
        (
            "grid",
            ".. table::\n   :widths: grid\n\n   +-++-+\n   |a||b|\n   +-++-+\n",
            9,
            13,
        ),
        (
            "class",
            ".. rst-class:: colwidths-given\n\n+-++-+\n|a||b|\n+-++-+\n",
            8,
            12,
        ),
        ("columns", columns.as_str(), 6, 111),
    ] {
        let page = format!("B\n=\n\n:ref:`nolabel-b1`\n\n{table}\n:ref:`nolabel-b2`\n");
        let files = [
            ("conf.py", "project = 'P'\n"),
            (
                "index.rst",
                "Index\n=====\n\n.. toctree::\n\n   a\n   b\n   c\n\n:ref:`nolabel-index`\n",
            ),
            ("a.rst", "A\n=\n\n:ref:`nolabel-a`\n"),
            ("b.rst", page.as_str()),
            ("c.rst", "C\n=\n\n*open\n\n:ref:`nolabel-c`\n"),
        ];
        let test = format!("t22-width-zero-{name}");
        let report = crash_report(
            None,
            "ValueError: \"0\" is no proportional measure.",
            Some(&format!("<SRCDIR>/b.rst:{line}")),
        );
        assert_eq!(
            resolve_crash_stream(&test, &files, &[], &[], &["a.html"]),
            format!(
                "\
<SRCDIR>/c.rst:4: WARNING: Inline emphasis start-string without end-string. [docutils]
<SRCDIR>/a.rst:4: WARNING: undefined label: 'nolabel-a' [ref.ref]
<SRCDIR>/b.rst:4: WARNING: undefined label: 'nolabel-b1' [ref.ref]
<SRCDIR>/b.rst:{label_line}: WARNING: undefined label: 'nolabel-b2' [ref.ref]
{report}"
            ),
            "{name}"
        );
        // `out_dir` would empty it.
        let out = std::env::temp_dir().join(format!("sphinx-ultra-e2e-{test}"));
        assert_eq!(sorted_names(&out.join("_sources")), ["a.rst.txt"], "{name}");
        for file in [".buildinfo", "searchindex.js", "objects.inv"] {
            assert!(!out.join(file).exists(), "{name}: {file}");
        }
        let cache = out.join(".sphinx-ultra-cache");
        assert!(!cache.join("env.bin").exists(), "{name}");
    }
}

/// The records of a page stand together, whatever `-j` is: those of its
/// resolve, then the sidebar patterns', then its templates'. The pages come
/// in docname order, then `genindex` and `search`. This is Sphinx 9.1.0's
/// stream under its default `-j 1`. Its `-j 4` prints the same records in
/// another order: for the documents its workers render, the resolve records
/// come earlier, together, and the sidebar and template records after them.
//
// oracle: S5b/plan5b2/probes/p04_pins.out, 5; S5b/t18b/c/probe_c.out, 25;
// S5b/t18b/c/probe_c2.out.
#[test]
fn every_j_prints_one_stream() {
    let conf = "project = 'P'\ntemplates_path = ['_templates']\n\
                html_sidebars = {'**': ['searchbox.html'], '*': ['localtoc.html']}\n";
    let layout = footer_layout("", "{{ warning(\"tpl \" + pagename) }}{{ super() }}");
    let files = page_project(conf, &[("_templates/layout.html", &layout)]);
    let mut expected = String::new();
    for (page, record) in [
        ("a", RECORD_A),
        ("b", RECORD_B),
        ("index", RECORD_INDEX),
        ("genindex", ""),
        ("search", ""),
    ] {
        expected += &format!(
            "{record}WARNING: page {page} matches two patterns in html_sidebars: '**' and '*'\n\
             WARNING: in rendering {page}.html: tpl {page}\n"
        );
    }
    assert_eq!(expected.lines().count(), 13);
    for jobs in ["1", "4"] {
        let test = format!("t18b-one-stream-{jobs}");
        let src = temp_source(&test, &files);
        let (result, written) = warning_stream(&src, &out_dir(&test), &["-j", jobs]);
        assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
        assert_eq!(written, expected, "-j {jobs}");
    }
}

/// A page links its style sheets and scripts with their checksums, so a
/// linked file that cannot be read back ends the build at the first page, as
/// Sphinx 9.1.0 ends it. A stemmer, which no page links with a checksum, is
/// only a record. The rest of the copy's record is the platform's text.
/// One state is a divergence and is not pinned: a `doctools.js` with other
/// content that can be written and not read ends Sphinx's build, while this
/// crate writes it, keeps the checksum of what it wrote and exits 0.
//
// oracle: S5b/plan5b2/probes/p04_checksum_states.out.
#[test]
fn a_page_that_cannot_read_a_checksum_ends_the_build_as_sphinx_does() {
    const COPY: &str = "WARNING: Failed to copy a file in the theme's 'static' directory: \
                        sphinx-9.1.0/themes/basic/static/";
    const STATIC: &str = "WARNING: cannot copy static file ";
    let files = [
        ("conf.py", "project = 'P'\n"),
        ("index.rst", "T\n=\n\n:ref:`nolabel-index`\n"),
        PAGE_DOCUMENTS[1],
    ];
    let src = temp_source("t18b-checksum", &files);
    // Builds into `out`: its first record starts with `first`, and `rest`
    // follows that line.
    let check = |out: &Path, first: &str, code: i32, rest: &str, pages: &[&str]| {
        let (result, written) = warning_stream(&src, out, &[]);
        let stderr = srcdir_spelled(&result.stderr, &src);
        assert_eq!(result.status.code(), Some(code), "{first}: {stderr}");
        assert_eq!(stderr, written, "{first}");
        let (line, after) = written.split_once('\n').unwrap();
        assert!(line.starts_with(first), "{first}: {line}");
        assert_eq!(after, rest, "{first}");
        let pages: Vec<PathBuf> = pages.iter().map(PathBuf::from).collect();
        assert_eq!(html_pages(out), pages, "{first}");
    };

    let crash = page_a_theme_error("IsADirectoryError(21, 'Is a directory')");
    let crash = format!("{RECORD_A}{crash}");
    let records = format!(
        "{RECORD_A}<SRCDIR>/index.rst:4: WARNING: undefined label: 'nolabel-index' [ref.ref]\n"
    );
    let built = ["a.html", "genindex.html", "index.html", "search.html"];
    for (name, first, code, rest, pages) in [
        (
            "basic.css",
            format!("{COPY}basic.css.jinja: "),
            2,
            &crash,
            &[][..],
        ),
        (
            "doctools.js",
            format!("{COPY}doctools.js: "),
            2,
            &crash,
            &[],
        ),
        ("pygments.css", STATIC.to_string(), 2, &crash, &[]),
        ("base-stemmer.js", STATIC.to_string(), 0, &records, &built),
    ] {
        let out = out_dir(&format!("t18b-checksum-{name}"));
        std::fs::create_dir_all(out.join("_static").join(name)).unwrap();
        check(&out, &first, code, rest, pages);
    }

    // The file a build writes, which can be written and not read.
    #[cfg(unix)]
    {
        let out = out_dir("t18b-checksum-clean");
        let (result, _) = warning_stream(&src, &out, &[]);
        assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
        let script = std::fs::read(out.join("_static").join("doctools.js")).unwrap();

        let out = out_dir("t18b-checksum-mode");
        std::fs::create_dir_all(out.join("_static")).unwrap();
        let path = out.join("_static").join("doctools.js");
        std::fs::write(&path, script).unwrap();
        let _locked = Locked::new(&[(path.clone(), 0o200, 0o644)]);
        if !reads_anyway(&path) {
            let crash = page_a_theme_error("PermissionError(13, 'Permission denied')");
            let first = format!("{COPY}doctools.js: ");
            check(&out, &first, 2, &format!("{RECORD_A}{crash}"), &[]);
        }
    }
}

/// The pages and the copied sources of the documents win over files of
/// `html_extra_path` with their names, and the index pages win over the
/// pages of documents with theirs, as in Sphinx 9.1.0. What Sphinx does not
/// write stays the project's.
//
// oracle: S5b/plan5b2/probes/p04_sources.out, 3, 4 and 7.
#[test]
fn sphinx_own_files_win_over_extra_files() {
    const EXTRA: &str = "EXTRA\n";
    const DOCTYPE: &[u8] = b"<!DOCTYPE html>";
    let conf = "project = 'P'\nhtml_extra_path = ['extra']\n";
    let documents = [
        (
            "index.rst",
            "Index\n=====\n\n.. toctree::\n\n   a\n   sub/b\n",
        ),
        ("a.rst", "A\n=\n"),
        ("sub/b.rst", "B\n=\n"),
    ];
    let extra = [
        ("extra/index.html", EXTRA),
        ("extra/a.html", EXTRA),
        ("extra/sub/b.html", EXTRA),
        ("extra/_sources/index.rst.txt", EXTRA),
        ("extra/_sources/sub/b.rst.txt", EXTRA),
        ("extra/other.html", EXTRA),
        ("extra/_sources/other.txt", EXTRA),
    ];
    let build = |test: &str, conf: &str| {
        let files = [&[("conf.py", conf)], &documents[..], &extra].concat();
        let tree = silent_build(&temp_source(test, &files), &out_dir(test));
        for page in ["index.html", "a.html", "sub/b.html"] {
            assert!(tree[page].starts_with(DOCTYPE), "{test}: {page}");
        }
        for name in ["other.html", "_sources/other.txt"] {
            assert_eq!(tree[name], EXTRA.as_bytes(), "{test}: {name}");
        }
        tree
    };

    let tree = build("t18b-extra", conf);
    for (name, source) in documents {
        let copy = format!("_sources/{name}.txt");
        assert_eq!(tree[&copy], source.as_bytes(), "{copy}");
    }

    let tree = build(
        "t18b-extra-no-copy",
        &format!("{conf}html_copy_source = False\n"),
    );
    for name in ["_sources/index.rst.txt", "_sources/sub/b.rst.txt"] {
        assert_eq!(tree[name], EXTRA.as_bytes(), "{name}");
    }
    assert!(!tree.contains_key("_sources/a.rst.txt"));

    let test = "t18b-named-like-an-index-page";
    let files = [
        ("conf.py", "project = 'P'\n"),
        (
            "index.rst",
            "Index\n=====\n\n.. toctree::\n\n   genindex\n   search\n",
        ),
        (
            "genindex.rst",
            "My Genindex Doc\n===============\n\nDOCBODY-G\n",
        ),
        ("search.rst", "My Search Doc\n=============\n\nDOCBODY-S\n"),
    ];
    let tree = silent_build(&temp_source(test, &files), &out_dir(test));
    for (name, title, body) in [
        ("genindex", "Index", "DOCBODY-G"),
        ("search", "Search", "DOCBODY-S"),
    ] {
        let page = String::from_utf8_lossy(&tree[&format!("{name}.html")]);
        let title = format!("<title>{title} &#8212; P  documentation</title>");
        assert!(page.contains(&title), "{name}: {title}\n{page}");
        assert!(!page.contains(body), "{name}: {body}\n{page}");
        assert!(tree.contains_key(&format!("_sources/{name}.rst.txt")));
    }
}

/// A second build into one output directory leaves the page and the source
/// of a document that is gone, and writes the page of a new document and one
/// that was deleted from the output, as Sphinx 9.1.0 does.
//
// oracle: S5b/plan5b2/probes/p04_sources.out, 5; S5b/t18b/c/probe_c2.out.
#[test]
fn a_second_build_keeps_what_the_first_wrote() {
    let test = "t18b-second-build";
    let files = [
        ("conf.py", "project = 'P'\n"),
        ("index.rst", "Index\n=====\n\n.. toctree::\n\n   a\n   b\n"),
        ("a.rst", "A\n=\n"),
        ("b.rst", "B\n=\n"),
    ];
    let src = temp_source(test, &files);
    let out = out_dir(test);
    let first = silent_build(&src, &out);

    std::fs::remove_file(src.join("b.rst")).unwrap();
    std::fs::write(src.join("c.rst"), "C\n=\n").unwrap();
    let index = "Index\n=====\n\n.. toctree::\n\n   a\n   c\n";
    std::fs::write(src.join("index.rst"), index).unwrap();
    std::fs::remove_file(out.join("a.html")).unwrap();
    let second = silent_build(&src, &out);
    for name in ["b.html", "_sources/b.rst.txt"] {
        assert!(second[name] == first[name], "{name} changed");
    }
    assert!(second["a.html"].starts_with(b"<!DOCTYPE html>"));
    assert!(second.contains_key("c.html"));
    assert_eq!(second["_sources/c.rst.txt"], b"C\n=\n");
}

/// Two builds of one project into two new directories write the same files
/// with the same bytes.
#[test]
fn two_builds_write_one_tree() {
    let test = "t18b-one-tree";
    let src = temp_source(test, &page_project("project = 'P'\n", &[]));
    let build = |name: &str| {
        let out = out_dir(&format!("{test}-{name}"));
        let (result, _) = warning_stream(&src, &out, &[]);
        assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
        output_files(&out)
    };
    let (first, second) = (build("first"), build("second"));
    assert!(first.keys().eq(second.keys()));
    for name in ALL_PAGES.iter().chain(&["_sources/a.rst.txt"]) {
        assert!(first.contains_key(*name), "{name}");
    }
    for (name, bytes) in &first {
        assert!(*bytes == second[name], "{name} differs");
    }
}

/// `_sources/` holds each document's source under Sphinx 9.1.0's name for
/// it: the suffix of `html_sourcelink_suffix` is added unless the document's
/// own equals it. The bytes are the source's, a byte order mark and carriage
/// returns included.
//
// oracle: S5b/plan5b2/probes/p04_sources.out, 1, 2 and 6.
#[test]
fn sources_are_copied_under_sphinx_names() {
    const INDEX: &str = "Index\n=====\n\n.. toctree::\n\n   notes\n   guide/install\n   sp ace\n";
    const NOTES: &str = "Notes\n=====\n";
    const INSTALL: &str = "Install\n=======\n";
    const SPACE: &str = "Space\n=====\n";
    let base = "project = 'P'\n\
                source_suffix = {'.rst': 'restructuredtext', '.txt': 'restructuredtext'}\n";
    let default = [
        ("guide/install.rst.txt", INSTALL),
        ("index.rst.txt", INDEX),
        ("notes.txt", NOTES),
        ("sp ace.rst.txt", SPACE),
    ];
    let without = [
        ("guide/install.rst", INSTALL),
        ("index.rst", INDEX),
        ("notes.txt", NOTES),
        ("sp ace.rst", SPACE),
    ];
    let rst = [
        ("guide/install.rst", INSTALL),
        ("index.rst", INDEX),
        ("notes.txt.rst", NOTES),
        ("sp ace.rst", SPACE),
    ];
    for (row, line, expected) in [
        ("default", "", &default[..]),
        ("empty", "html_sourcelink_suffix = ''\n", &without),
        ("rst", "html_sourcelink_suffix = '.rst'\n", &rst),
        ("no-link", "html_show_sourcelink = False\n", &default),
        ("no-copy", "html_copy_source = False\n", &[]),
    ] {
        let test = format!("t18b-sources-{row}");
        let conf = format!("{base}{line}");
        let files = [
            ("conf.py", conf.as_str()),
            ("index.rst", INDEX),
            ("notes.txt", NOTES),
            ("guide/install.rst", INSTALL),
            ("sp ace.rst", SPACE),
        ];
        let out = out_dir(&test);
        silent_build(&temp_source(&test, &files), &out);
        let sources = files_below(&out.join("_sources"));
        let expected: BTreeMap<String, Vec<u8>> = expected
            .iter()
            .map(|(name, text)| (name.to_string(), text.as_bytes().to_vec()))
            .collect();
        assert_eq!(sources, expected, "{row}");
        if row == "no-copy" {
            assert!(sorted_names(&out.join("_sources")).is_empty());
        }
    }

    let test = "t18b-sources-bytes";
    let source = "\u{feff}Index\r\n=====\r\n\r\ntext\r\n";
    assert_eq!(source.len(), 25);
    let files = [("conf.py", "project = 'P'\n"), ("index.rst", source)];
    let tree = silent_build(&temp_source(test, &files), &out_dir(test));
    assert_eq!(tree["_sources/index.rst.txt"], source.as_bytes());
}

/// A page that cannot be written is a record, which `-W` counts, and the
/// build goes on: the page's source is copied and the other pages are
/// written, as in Sphinx 9.1.0. The record names the file below the resolved
/// output directory, whatever the command line calls it; its end is the
/// platform's text.
//
// oracle: S5b/plan5b2/probes/p03_write_failures.out, 1;
// S5b/t18b/c/probe_c.out, 30.
#[test]
fn a_page_that_cannot_be_written_is_a_record() {
    let test = "t18b-unwritable-page";
    let src = temp_source(test, &page_project("project = 'P'\n", &[]));
    for (extra, code) in [(&[][..], 0), (&["-W"], 1)] {
        let out = out_dir(test);
        std::fs::create_dir_all(out.join("a.html")).unwrap();
        let resolved = sphinx_ultra::utils::canonicalize_simplified(&out).unwrap();
        let start = format!(
            "WARNING: error writing file {}: ",
            resolved.join("a.html").display()
        );
        // Another spelling of the same directory.
        let dotted = out.parent().unwrap().join(".");
        let out = dotted.join(out.file_name().unwrap());
        let (result, written) = warning_stream(&src, &out, extra);
        assert_eq!(result.status.code(), Some(code), "{}", stderr_of(&result));
        let lines: Vec<&str> = written.split_inclusive('\n').collect();
        let [a, failure, b, index] = lines[..] else {
            panic!("four records: {written}");
        };
        assert_eq!([a, b, index], [RECORD_A, RECORD_B, RECORD_INDEX]);
        assert!(failure.starts_with(&start), "{failure}");
        for name in ["b.html", "index.html", "genindex.html", "search.html"] {
            assert!(out.join(name).is_file(), "{name}");
        }
        assert!(out.join("_sources").join("a.rst.txt").is_file());
    }
}

/// Values the writer and the page context crash on in Sphinx 9.1.0 end the
/// build with its report, and the page is not written: a `meta` attribute
/// named like a parameter of `starttag`, and two values of `html_context`
/// that are not what the page's handlers take them for.
//
// oracle: S5b/t18b/c/probe_c.out, the three `crash` rows; S5b/t15b/probe_meta.out.
#[test]
fn the_writer_s_modelled_crashes_end_the_build_as_sphinx_does() {
    let title = "Index\n=====\n";
    let meta = ".. meta::\n   :d id=x: c\n\nText.\n";
    for (row, conf, index, report) in [
        (
            "meta",
            "project = 'P'\n",
            meta,
            crash_report(None, "AssertionError", Some("<SRCDIR>/index.rst:1")),
        ),
        (
            "logo-url",
            "project = 'P'\nhtml_context = {'logo_url': 5}\n",
            title,
            crash_report(
                Some("Extension error (sphinx.builders.html)"),
                "sphinx.errors.ExtensionError: Handler <function setup_resource_paths at 0x...> \
                 for event 'html-page-context' threw an exception (exception: argument of type \
                 'int' is not iterable)",
                Some("<SRCDIR>/index.rst"),
            ),
        ),
        (
            "rellinks",
            "project = 'P'\nhtml_context = {'rellinks': 5}\n",
            title,
            crash_report(
                None,
                "TypeError: 'int' object is not subscriptable",
                Some("<SRCDIR>/index.rst"),
            ),
        ),
    ] {
        let test = format!("t18b-writer-crash-{row}");
        let files = [("conf.py", conf), ("index.rst", index)];
        assert_eq!(
            resolve_crash_stream(&test, &files, &[], &[], &[]),
            report,
            "{row}"
        );
    }
}

/// The pages of the MathJax pins: `m` is between `a` and `z` in the order
/// the pages are written, and `a` has a resolve record.
fn math_project<'a>(conf: &'a str, m: &'a str) -> [(&'a str, &'a str); 5] {
    [
        ("conf.py", conf),
        ("index.rst", "I\n=\n\n.. toctree::\n\n   a\n   m\n   z\n"),
        ("a.rst", "A\n=\n\n:ref:`nolabel-a`\n"),
        ("m.rst", m),
        ("z.rst", "Z\n=\n\ntext\n"),
    ]
}

/// `m.rst` with a formula between two resolve records, with a display
/// equation after one, with an equation that is not wrapped, and with no
/// mathematics.
const MATH_INLINE: &str = "M\n=\n\n:ref:`nolabel-m`\n\n:math:`x`\n\n:ref:`nolabel-m2`\n";
const MATH_DISPLAY: &str = "M\n=\n\n:ref:`nolabel-m`\n\n.. math::\n\n   x\n";
const MATH_NOWRAP: &str = "M\n=\n\n.. math::\n   :nowrap:\n\n   x\n";
const MATH_NONE: &str = "M\n=\n\ntext\n";

const MATH_RECORD_A: &str = "<SRCDIR>/a.rst:4: WARNING: undefined label: 'nolabel-a' [ref.ref]\n";
const MATH_RECORD_M: &str = "<SRCDIR>/m.rst:4: WARNING: undefined label: 'nolabel-m' [ref.ref]\n";
const MATH_RECORD_M2: &str = "<SRCDIR>/m.rst:8: WARNING: undefined label: 'nolabel-m2' [ref.ref]\n";

/// The output directory of a build of `files` that exits 0, `stream` in its
/// `-w` file and `notices`, then `stream`, on stderr.
fn math_build(test: &str, files: &[(&str, &str)], notices: &str, stream: &str) -> PathBuf {
    let src = temp_source(test, files);
    let out = out_dir(test);
    let (result, written) = warning_stream(&src, &out, &[]);
    let stderr = srcdir_spelled(&result.stderr, &src);
    assert_eq!(result.status.code(), Some(0), "{test}: {stderr}");
    assert_eq!(written, stream, "{test}");
    assert_eq!(stderr, format!("{notices}{stream}"), "{test}");
    out
}

/// What is left of a build that ended at the page `m`: the sources of the
/// pages before it, and no final file.
fn assert_ended_at_m(test: &str) {
    // `out_dir` would empty it.
    let out = std::env::temp_dir().join(format!("sphinx-ultra-e2e-{test}"));
    assert_eq!(
        sorted_names(&out.join("_sources")),
        ["a.rst.txt", "index.rst.txt"],
        "{test}"
    );
    for file in [".buildinfo", "searchindex.js", "objects.inv"] {
        assert!(!out.join(file).exists(), "{test}: {file}");
    }
}

/// Sphinx 9.1.0 looks for `mathjax_path` on every page, before it asks
/// whether the page has mathematics: without one the build ends at the first
/// page. A false value of another type is no path either. Under another math
/// renderer it does not look.
//
// oracle: S5b/plan5b2/probes/p06_c8.out, "row 7"; p06_c8b.out, the last
// row; S5b/t24/probe_types.out.
#[test]
fn an_empty_mathjax_path_ends_the_build_at_the_first_page() {
    let report = "\nExtension error!\n\n    sphinx.errors.ExtensionError: mathjax_path config \
                  value must be set for the mathjax extension to work\n";
    let none = "WARNING: The config value `mathjax_path' has type `NoneType'; expected `str'.\n";
    for (row, conf, extra, m, before) in [
        ("conf", "mathjax_path = ''\n", &[][..], MATH_INLINE, ""),
        ("override", "", &["-D", "mathjax_path="], MATH_INLINE, ""),
        ("no-math", "mathjax_path = ''\n", &[], MATH_NONE, ""),
        ("none", "mathjax_path = None\n", &[], MATH_INLINE, none),
    ] {
        let test = format!("t24-mathjax-path-{row}");
        assert_eq!(
            page_failure_stream(&test, &math_project(conf, m), extra, "", &[]),
            format!("{before}{MATH_RECORD_A}{report}"),
            "{row}"
        );
        // `out_dir` would empty it.
        let out = std::env::temp_dir().join(format!("sphinx-ultra-e2e-{test}"));
        assert!(out.join("_static").join("basic.css").is_file(), "{row}");
        assert_eq!(sorted_names(&out.join("_sources")), [""; 0], "{row}");
    }

    let conf = "extensions = ['sphinx.ext.imgmath']\nmathjax_path = ''\n";
    let notice = "NOTICE: html_math_renderer 'imgmath' is not supported by sphinx-ultra: math is \
                  written for MathJax\n";
    let out = math_build(
        "t24-mathjax-path-imgmath",
        &math_project(conf, MATH_INLINE),
        notice,
        &format!("{MATH_RECORD_A}{MATH_RECORD_M}{MATH_RECORD_M2}"),
    );
    let page = std::fs::read_to_string(out.join("m.html")).unwrap();
    let formula = r#"<span class="math notranslate nohighlight">\(x\)</span>"#;
    assert!(page.contains(formula), "{page}");
    let mut scripts = page.lines().filter(|line| line.contains("<script"));
    assert!(!scripts.any(|line| line.contains("mathjax")), "{page}");
}

/// `mathjax_inline` and `mathjax_display` give the text before and after an
/// equation. Sphinx 9.1.0 crashes on a list of fewer than two items at the
/// first node that needs it: the resolve records of its page are in the
/// stream, and the pages before it on disk.
//
// oracle: S5b/plan5b2/probes/p06_c8.out, "row 8: delimiters".
#[test]
fn a_short_mathjax_delimiter_list_ends_the_build_at_the_first_math_node() {
    let report = crash_report(
        None,
        "IndexError: list index out of range",
        Some("<SRCDIR>/m.rst:6"),
    );
    for (row, conf, m, records) in [
        (
            "inline",
            "mathjax_inline = ['$']\n",
            MATH_INLINE,
            format!("{MATH_RECORD_M}{MATH_RECORD_M2}"),
        ),
        (
            "display",
            "mathjax_display = ['$$']\n",
            MATH_DISPLAY,
            MATH_RECORD_M.to_string(),
        ),
    ] {
        let test = format!("t24-mathjax-delimiters-{row}");
        let files = math_project(conf, m);
        assert_eq!(
            page_failure_stream(&test, &files, &[], "", &["a.html", "index.html"]),
            format!("{MATH_RECORD_A}{records}{report}"),
            "{row}"
        );
        assert_ended_at_m(&test);
    }

    // No node needs the short list.
    let conf = "mathjax_display = ['$$']\n";
    let files = math_project(conf, MATH_NOWRAP);
    let out = math_build("t24-mathjax-delimiters-nowrap", &files, "", MATH_RECORD_A);
    let page = std::fs::read_to_string(out.join("m.html")).unwrap();
    let equation = "<div class=\"math notranslate nohighlight\">\nx</div>";
    assert!(page.contains(equation), "{page}");
    math_build(
        "t24-mathjax-delimiters-unused",
        &math_project(conf, MATH_INLINE),
        "",
        &format!("{MATH_RECORD_A}{MATH_RECORD_M}{MATH_RECORD_M2}"),
    );
}

/// What Sphinx 9.1.0 cannot make a script of ends the build at the first
/// page with mathematics, after its resolve records: an attribute that is no
/// `str` in the render of the page, an option named like a parameter and a
/// value of a type Sphinx does not expect in the hook before it, a priority
/// that is no number in the sort between the two.
//
// oracle: S5b/plan5b2/probes/p06_c8.out, "row 8: mathjax_options";
// p06_c8b.out; S5b/t24/probe_types.out.
#[test]
fn a_mathjax_option_that_is_no_str_ends_the_build_at_the_page_with_math() {
    let hook = |cause: &str| {
        (
            Some("Extension error (sphinx.ext.mathjax)"),
            format!(
                "sphinx.errors.ExtensionError: Handler <function install_mathjax at 0x...> for \
                 event 'html-page-context' threw an exception (exception: {cause})"
            ),
        )
    };
    let wrong_type = |name: &str, found: &str, expected: &str| {
        format!("WARNING: The config value `{name}' has type `{found}'; expected `{expected}'.\n")
    };
    for (row, conf, before, (category, exception)) in [
        (
            "attribute",
            "mathjax_options = {'data-n': 1}\n",
            String::new(),
            (
                Some("Theme error"),
                "sphinx.errors.ThemeError: An error happened in rendering the page m.\n    \
                 Reason: AttributeError(\"'int' object has no attribute 'replace'\")"
                    .to_string(),
            ),
        ),
        (
            "parameter",
            "mathjax_options = {'filename': 'x.js'}\n",
            String::new(),
            hook("StandaloneHTMLBuilder.add_js_file() got multiple values for argument 'filename'"),
        ),
        (
            "priority",
            "mathjax_options = {'priority': 'x'}\n",
            String::new(),
            (
                None,
                "TypeError: '<' not supported between instances of 'str' and 'int'".to_string(),
            ),
        ),
        (
            "options",
            "mathjax_options = 'ab'\n",
            wrong_type("mathjax_options", "str", "dict"),
            hook("dictionary update sequence element #0 has length 1; 2 is required"),
        ),
        (
            "path",
            "mathjax_path = 5\n",
            wrong_type("mathjax_path", "int", "str"),
            hook("argument of type 'int' is not iterable"),
        ),
    ] {
        let test = format!("t24-mathjax-options-{row}");
        let files = math_project(conf, MATH_INLINE);
        let report = crash_report(category, &exception, Some("<SRCDIR>/m.rst"));
        assert_eq!(
            page_failure_stream(&test, &files, &[], "", &["a.html", "index.html"]),
            format!("{before}{MATH_RECORD_A}{MATH_RECORD_M}{MATH_RECORD_M2}{report}"),
            "{row}"
        );
        assert_ended_at_m(&test);
    }
}

/// Under another math renderer Sphinx 9.1.0 reads no value of MathJax, so
/// none can end its build. The mathematics written here for MathJax takes
/// the default of a value that would. With MathJax chosen by name the value
/// ends the build all the same.
//
// oracle: the exit status, the stream and the pages, S5b/t24/probe_imgmath.out;
// what the page `m` holds is this crate's own.
#[test]
fn mathjax_values_under_another_renderer_end_no_build() {
    const NOTICE: &str = "NOTICE: html_math_renderer 'imgmath' is not supported by sphinx-ultra: \
                          math is written for MathJax\n";
    let m = format!("{MATH_INLINE}\n.. math::\n\n   y\n");
    let records = format!("{MATH_RECORD_A}{MATH_RECORD_M}{MATH_RECORD_M2}");
    let wrong_type = |name: &str, found: &str, expected: &str| {
        format!("WARNING: The config value `{name}' has type `{found}'; expected `{expected}'.\n")
    };
    for (row, value, before) in [
        (
            "attribute",
            "mathjax_options = {'data-n': 1}",
            String::new(),
        ),
        (
            "parameter",
            "mathjax_options = {'filename': 'x'}",
            String::new(),
        ),
        (
            "priority",
            "mathjax_options = {'priority': 'x'}",
            String::new(),
        ),
        (
            "options",
            "mathjax_options = 'ab'",
            wrong_type("mathjax_options", "str", "dict"),
        ),
        (
            "path",
            "mathjax_path = 5",
            wrong_type("mathjax_path", "int", "str"),
        ),
        ("query", "mathjax_path = 'mj.js?x'", String::new()),
        // The directory `_static` itself.
        ("directory", "mathjax_path = '.'", String::new()),
        ("inline", "mathjax_inline = ['$']", String::new()),
        ("display", "mathjax_display = []", String::new()),
    ] {
        let conf = format!("extensions = ['sphinx.ext.imgmath']\n{value}\n");
        let test = format!("t24-other-renderer-{row}");
        let src = temp_source(&test, &math_project(&conf, &m));
        let out = out_dir(&test);
        let (result, written) = warning_stream(&src, &out, &[]);
        let stderr = srcdir_spelled(&result.stderr, &src);
        assert_eq!(result.status.code(), Some(0), "{row}: {stderr}");
        assert_eq!(written, format!("{before}{records}"), "{row}");
        // The type of a value is checked before the renderer is chosen.
        assert_eq!(stderr, format!("{before}{NOTICE}{records}"), "{row}");
        let pages = ["a", "genindex", "index", "m", "search", "z"];
        let pages = pages.map(|page| PathBuf::from(format!("{page}.html")));
        assert_eq!(html_pages(&out), pages, "{row}");
        let page = std::fs::read_to_string(out.join("m.html")).unwrap();
        for part in [
            r#"<script defer="defer" src="https://cdn.jsdelivr.net/npm/mathjax@4/tex-mml-chtml.js"></script>"#,
            r#"<span class="math notranslate nohighlight">\(x\)</span>"#,
            "<div class=\"math notranslate nohighlight\">\n\\[y\\]</div>\n",
        ] {
            assert!(page.contains(part), "{row}: {part}\n{page}");
        }
    }

    let conf = "extensions = ['sphinx.ext.imgmath']\nhtml_math_renderer = 'mathjax'\n\
                mathjax_inline = ['$']\n";
    let report = crash_report(
        None,
        "IndexError: list index out of range",
        Some("<SRCDIR>/m.rst:6"),
    );
    assert_eq!(
        page_failure_stream(
            "t24-other-renderer-mathjax",
            &math_project(conf, MATH_INLINE),
            &[],
            "",
            &["a.html", "index.html"],
        ),
        format!("{records}{report}")
    );
}

/// A page with mathematics has the scripts of `mathjax3_config` and
/// `mathjax4_config` and the loader with `mathjax_options`, by their
/// priority between those of the project; the other pages have none.
//
// oracle: S5b/plan5b2/probes/p06_mathjax.out, "both, with options and a user
// file".
#[test]
fn mathjax_scripts_follow_the_configuration() {
    let conf = "mathjax3_config = {'three': 3}\nmathjax4_config = {'four': 4}\n\
                mathjax_options = {'async': 'async'}\n\
                html_js_files = ['user.js', ('early.js', {'priority': 300})]\n";
    let out = math_build(
        "t24-mathjax-scripts",
        &math_project(conf, MATH_INLINE),
        "",
        &format!("{MATH_RECORD_A}{MATH_RECORD_M}{MATH_RECORD_M2}"),
    );
    // The scripts of the head after the builder's own.
    let scripts = |page: &str| -> Vec<String> {
        let text = std::fs::read_to_string(out.join(page)).unwrap();
        let lines = text.lines().map(str::trim);
        lines
            .skip_while(|line| !line.contains("_static/sphinx_highlight.js"))
            .skip(1)
            .take_while(|line| line.starts_with("<script"))
            .map(str::to_string)
            .collect()
    };
    let (early, user) = (
        r#"<script src="_static/early.js"></script>"#,
        r#"<script src="_static/user.js"></script>"#,
    );
    assert_eq!(
        scripts("m.html"),
        [
            early,
            r#"<script>window.MathJax = {"three": 3}</script>"#,
            r#"<script>window.MathJax = {"four": 4}</script>"#,
            r#"<script async="async" src="https://cdn.jsdelivr.net/npm/mathjax@4/tex-mml-chtml.js"></script>"#,
            user,
        ]
    );
    for page in ["a.html", "index.html", "z.html", "genindex.html"] {
        assert_eq!(scripts(page), [early, user], "{page}");
    }
    let search = std::fs::read_to_string(out.join("search.html")).unwrap();
    for line in [early, user] {
        assert!(search.contains(line), "{line}\n{search}");
    }
    for text in ["window.MathJax", "mathjax@4"] {
        assert!(!search.contains(text), "{text}\n{search}");
    }
}

/// Under `numfig` an equation has the number of the figure numbering, with
/// `math_numsep` before its last part; one in a document no toctree reaches
/// has none. Else it has its own.
//
// oracle: S5b/plan5b2/probes/p06_math.out, "page sub of a two-document
// project"; the orphan, S5b/t24/probe_orphan.out.
#[test]
fn equation_numbers_follow_the_figure_numbering() {
    let index = "T\n=\n\n.. toctree::\n   :numbered:\n\n   sub\n";
    let sub = "Sub\n===\n\n.. math::\n   :label: a\n\n   x\n\nInner\n-----\n\n\
               .. math::\n   :label: b\n\n   y\n\n.. math::\n   :label: c\n\n   z\n";
    let orphan = ":orphan:\n\nO\n=\n\n.. math::\n   :label: o\n\n   x\n";
    for (row, conf, numbers, orphan_number) in [
        ("numfig", "numfig = True\n", ["1.1", "1.2", "1.3"], ""),
        (
            "numsep",
            "numfig = True\nmath_numsep = '-'\n",
            ["1-1", "1-2", "1-3"],
            "",
        ),
        (
            "depth",
            "numfig = True\nnumfig_secnum_depth = 2\n",
            ["1.1", "1.1.1", "1.1.2"],
            "",
        ),
        (
            "depth-numsep",
            "numfig = True\nnumfig_secnum_depth = 2\nmath_numsep = '::'\n",
            ["1::1", "1.1::1", "1.1::2"],
            "",
        ),
        (
            "depth-zero",
            "numfig = True\nnumfig_secnum_depth = 0\n",
            ["1", "2", "3"],
            "",
        ),
        (
            "own",
            "numfig = True\nmath_numfig = False\n",
            ["1", "2", "3"],
            "1",
        ),
        ("plain", "", ["1", "2", "3"], "1"),
    ] {
        let files = [
            ("conf.py", conf),
            ("index.rst", index),
            ("sub.rst", sub),
            ("o.rst", orphan),
        ];
        let out = math_build(&format!("t24-equation-numbers-{row}"), &files, "", "");
        let equations = ["a", "b", "c"].into_iter().zip(numbers);
        let equations = equations.map(|(label, number)| ("sub.html", label, number));
        for (page, label, number) in equations.chain([("o.html", "o", orphan_number)]) {
            let text = std::fs::read_to_string(out.join(page)).unwrap();
            let span = format!(
                "<span class=\"eqno\">({number})<a class=\"headerlink\" href=\"#equation-{label}\" \
                 title=\"Link to this equation\">¶</a></span>"
            );
            assert!(text.contains(&span), "{row}: {span}\n{text}");
        }
    }
}

/// The lines of [`PATTERN_INDEX`] in the stream of its build.
const PATTERN_RECORDS: &str = "\
<SRCDIR>/index.rst:4: WARNING: a suitable image for html builder not found: ['application/pdf'] (only.*)
<SRCDIR>/index.rst:6: WARNING: a suitable image for html builder not found: nothing.*
<SRCDIR>/index.rst:8: WARNING: a suitable image for html builder not found: ['application/pdf', 'image/x-xyz'] (multi.*)
<SRCDIR>/index.rst:16: WARNING: a suitable image for html builder not found: ['application/pdf'] (only.*)
<SRCDIR>/index.rst:16: WARNING: a suitable image for html builder not found: ['application/pdf'] (only.*)
";
const PATTERN_INDEX: &str = "T\n=\n\n.. image:: only.*\n\n.. image:: nothing.*\n\n\
     .. figure:: multi.*\n\n   Caption.\n\n.. image:: both.*\n\nB |sub| C\n\n\
     .. |sub| image:: only.*\n\n.. toctree::\n\n   sub/doc\n";

/// A pattern none of whose files a page can show is recorded as its page is
/// written, for each image of the page's tree, the one of a substitution
/// definition included; the page names the pattern.
//
// oracle: S5b/plan5b2/probes/p07_e2e.out, E1.
#[test]
fn a_pattern_image_without_a_usable_file_warns_as_its_page_is_written() {
    let test = "t25a-pattern";
    let src = temp_source(
        test,
        &[
            ("index.rst", PATTERN_INDEX),
            ("sub/doc.rst", "Sub\n===\n\n.. image:: deep.*\n"),
            ("only.pdf", "x"),
            ("multi.pdf", "x"),
            ("multi.xyz", "x"),
            ("both.pdf", "x"),
            ("both.png", "x"),
            ("sub/deep.eps", "x"),
        ],
    );
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    // The URI is written with `/` on every platform.
    let deep = "<SRCDIR>/sub/doc.rst:4: WARNING: a suitable image for html builder not found: \
                ['image/x-eps'] (sub/deep.*)\n";
    let deep = deep.replacen(
        "sub/doc.rst",
        &format!("sub{}doc.rst", std::path::MAIN_SEPARATOR),
        1,
    );
    assert_eq!(stream, format!("{PATTERN_RECORDS}{deep}"));
    assert_eq!(sorted_names(&out.join("_images")), ["both.png"]);
    let page = std::fs::read_to_string(out.join("sub").join("doc.html")).unwrap();
    let image = "<img alt=\"sub/deep.*\" src=\"sub/deep.*\" />";
    assert!(page.contains(image), "{page}");
}

/// Size options Python cannot compute with end the build as its exception,
/// at the image (C8 row 4).
//
// oracle: S5b/plan5b2/probes/p07_e2e.out, E2a to E2e.
#[test]
fn an_image_measure_python_cannot_scale_ends_the_build() {
    let image = |options: &str| format!("T\n=\n\n.. image:: x.png\n{options}");
    let zeros = |count: usize| "0".repeat(count);
    for (row, options, exception) in [
        (
            "measure",
            "   :width: 0.00001em\n".to_string(),
            "ValueError: \"1e-05em\" is no valid measure.",
        ),
        (
            "int",
            format!("   :width: 1{}\n", zeros(309)),
            "OverflowError: int too large to convert to float",
        ),
        (
            "division",
            format!(
                "   :scale: 1{}\n   :width: 10\n   :height: 10\n",
                zeros(400)
            ),
            "OverflowError: integer division result too large for a float",
        ),
        (
            "infinity",
            format!(
                "   :scale: 1{}\n   :width: 100000\n   :height: 1\n",
                zeros(306)
            ),
            "OverflowError: cannot convert float infinity to integer",
        ),
    ] {
        let index = image(&options);
        let files = [("index.rst", index.as_str()), ("x.png", "")];
        assert_eq!(
            crash_stream(&format!("t25a-measure-{row}"), &files, &[], &[]),
            crash_report(None, exception, Some("<SRCDIR>/index.rst:4")),
            "{row}"
        );
    }

    // With units Python prints the infinity.
    let index = image(&format!(
        "   :scale: 1{}\n   :width: 100000px\n   :height: 1px\n",
        zeros(306)
    ));
    let test = "t25a-measure-unit";
    let src = temp_source(test, &[("index.rst", &index), ("x.png", "")]);
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(stream, "");
    let page = std::fs::read_to_string(out.join("index.html")).unwrap();
    let style = "style=\"width: infpx; height: 1e+304px;\"";
    assert!(page.contains(style), "{page}");
}

/// The crash of a page follows its records, those of the image pass over the
/// whole page included. The pages before it stay; nothing that follows the
/// pages is written.
//
// oracle: S5b/plan5b2/probes/p07_e2e.out, E3.
#[test]
fn a_crash_while_a_page_is_written_keeps_the_pages_before_it() {
    let test = "t25a-crash-pages";
    let files = [
        (
            "index.rst",
            "T\n=\n\nA :ref:`nolabel`.\n\n.. toctree::\n\n   a\n   z\n",
        ),
        ("a.rst", "A\n=\n\n.. image:: x.png\n"),
        (
            "z.rst",
            "Z\n=\n\n:ref:`nolabel2`\n\n.. image:: nothing.*\n\n.. figure:: x.png\n   \
             :height: 0.00001em\n\n   Cap.\n\n.. image:: later.*\n",
        ),
        ("x.png", ""),
    ];
    let records = "\
<SRCDIR>/index.rst:4: WARNING: undefined label: 'nolabel' [ref.ref]
<SRCDIR>/z.rst:4: WARNING: undefined label: 'nolabel2' [ref.ref]
<SRCDIR>/z.rst:6: WARNING: a suitable image for html builder not found: nothing.*
<SRCDIR>/z.rst:13: WARNING: a suitable image for html builder not found: later.*
";
    let crash = crash_report(
        None,
        "ValueError: \"1e-05em\" is no valid measure.",
        Some("<SRCDIR>/z.rst:8"),
    );
    assert_eq!(
        resolve_crash_stream(test, &files, &[], &[], &["a.html", "index.html"]),
        format!("{records}{crash}")
    );
    let out = std::env::temp_dir().join(format!("sphinx-ultra-e2e-{test}"));
    assert!(out.join("index.html").exists());
    assert!(!out.join("_images").exists());
}

/// `_images/` is made after the last page, in the order the pages met the
/// files. A file that cannot be copied is recorded and the copy goes on.
//
// oracle: S5b/plan5b2/probes/p07_e2e.out, E4; the text after the last colon
// is this platform's (C25).
#[test]
fn an_image_that_cannot_be_copied_is_reported_after_the_pages() {
    let test = "t25a-copy";
    let src = temp_source(
        test,
        &[
            (
                "index.rst",
                "T\n=\n\n.. image:: alpha.png\n\n.. image:: ok.png\n\n.. toctree::\n\n   a/page\n",
            ),
            (
                "a/page.rst",
                "A\n=\n\n.. image:: ../zeta.png\n\n.. image:: ok.png\n",
            ),
            ("alpha.png", "alpha"),
            ("zeta.png", "zeta"),
            ("ok.png", "one"),
            ("a/ok.png", "two"),
        ],
    );
    let out = out_dir(test);
    let images = out.join("_images");
    for blocked in ["zeta.png", "alpha.png"] {
        std::fs::create_dir_all(images.join(blocked)).unwrap();
    }
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    let lines: Vec<&str> = stream.lines().collect();
    assert_eq!(lines.len(), 2, "{stream}");
    // `a/page` is written before `index`.
    for (line, file) in lines.iter().zip(["zeta.png", "alpha.png"]) {
        let start = format!("WARNING: cannot copy image file '<SRCDIR>/{file}': ");
        assert!(line.starts_with(&start), "{line}");
    }
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
    assert_eq!(read(images.join("ok.png")), "two");
    assert_eq!(read(images.join("ok1.png")), "one");
    let page = read(out.join("a").join("page.html"));
    for source in ["src=\"../_images/zeta.png\"", "src=\"../_images/ok.png\""] {
        assert!(page.contains(source), "{source}\n{page}");
    }
    let index = read(out.join("index.html"));
    assert!(index.contains("src=\"_images/ok1.png\""), "{index}");
}

/// The NOTICE for a file whose size this port does not read comes once for
/// each file of a build, outside the warning stream. Sphinx measures the
/// file and prints nothing.
#[test]
fn a_file_whose_size_is_not_read_is_one_notice_of_the_build() {
    let test = "t25a-notice";
    let scaled = ".. image:: /pic.bmp\n   :scale: 50\n";
    let bmp = format!("BM{}", "\0".repeat(56));
    let src = temp_source(
        test,
        &[
            (
                "index.rst",
                &format!("T\n=\n\n{scaled}\n{scaled}\n.. toctree::\n\n   a\n"),
            ),
            ("a.rst", &format!("A\n=\n\n{scaled}")),
            ("pic.bmp", &bmp),
        ],
    );
    let (result, stream) = warning_stream(&src, &out_dir(test), &["-W"]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(stream, "");
    assert_eq!(
        stderr_of(&result),
        "NOTICE: image 'pic.bmp': sphinx-ultra does not read the size of a BMP file, so :scale: \
         scales only a :width: or :height: the directive gives\n"
    );
}

/// The messages the writer makes about images come after the read's records,
/// in the order of the pages and of the images on them, and stand in the page
/// behind the block that holds the image. The page names the document by its
/// absolute path, an included file as the reporter does.
//
// oracle: S5b/plan5b2/probes/p07_e2e.out, E5, but for the line after `Cannot
// embed image "_images/bad.png":`, where Sphinx prints the error of a file
// this port does not look for.
#[test]
fn writer_messages_follow_the_records_of_the_page() {
    let test = "t25c-messages";
    let src = temp_source(
        test,
        &[
            (
                "index.rst",
                "T\n=\n\n.. image:: bad.png\n   :scale: 50\n\nInline |i| end.\n\n- item |i|\n\nNext.\n\n.. image:: movie.mp4\n   :scale: 50\n\n.. image:: bad.png\n   :loading: embed\n\n.. image:: https://example.org/r.png\n   :loading: embed\n\n.. include:: part.inc\n\n.. toctree::\n\n   sub/deep\n\n.. |i| image:: bad.png\n   :scale: 50\n",
            ),
            ("part.inc", ".. image:: bad.png\n   :scale: 33\n"),
            (
                "sub/deep.rst",
                "Deep\n====\n\n.. image:: ../bad.png\n   :scale: 50\n\n- only |z|\n\n.. |z| image:: ../bad.png\n   :scale: 50\n",
            ),
            ("bad.png", "x"),
            ("movie.mp4", "x"),
        ],
    );
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));

    let ignored = |at: &str| {
        format!("{at}: WARNING: Could not obtain image size. :scale: option is ignored.\n")
    };
    let unscaled = |at: &str, uri: &str, more: &str| {
        format!("{at}: WARNING: Cannot scale image!\n  Could not get size from \"{uri}\":\n  Requires Python Imaging Library.{more} [docutils]\n")
    };
    let both = |at: &str, uri: &str| format!("{}{}", ignored(at), unscaled(at, uri, ""));
    let index = |line: u32| format!("<SRCDIR>/index.rst:{line}");
    // Only the separator after `<SRCDIR>` is spelled by the helper.
    let deep = |line: u32| format!("<SRCDIR>/sub{}deep.rst:{line}", std::path::MAIN_SEPARATOR);
    let bad = "_images/bad.png";
    let expected = [
        both(&index(4), bad),
        both(&index(28), bad),
        both(&index(28), bad),
        ignored(&index(13)),
        unscaled(
            &index(13),
            "_images/movie.mp4",
            "\n  PIL cannot read video images.",
        ),
        format!("{}: ERROR: Cannot embed image \"{bad}\":\n  sphinx-ultra links images and does not embed them. [docutils]\n", index(16)),
        format!("{}: ERROR: Cannot embed image \"https://example.org/r.png\":\n  Cannot get file path corresponding to https://example.org/r.png. [docutils]\n", index(19)),
        ignored("<SRCDIR>/part.inc:1"),
        unscaled("part.inc:1", bad, ""),
        both(&deep(4), "../_images/bad.png"),
        both(&deep(9), "../_images/bad.png"),
    ];
    assert_eq!(stream, expected.concat());

    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
    let page = read(out.join("index.html"));
    let deep_page = read(out.join("sub").join("deep.html"));
    let root = sphinx_ultra::utils::canonicalize_simplified(&src).unwrap();
    // As docutils' `encode` writes text: the temporary directory may hold
    // any of these characters.
    let escaped = |path: &Path| {
        path.display()
            .to_string()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('"', "&quot;")
            .replace('>', "&gt;")
            .replace('@', "&#64;")
    };
    let title = |source: &str, line: u32| {
        format!("System Message: WARNING/2 (<span class=\"docutils literal\">{source}</span>, line {line})</p>")
    };
    for part in [
        title(&escaped(&root.join("index.rst")), 4),
        title("part.inc", 1),
    ] {
        assert!(page.contains(&part), "{part}\n{page}");
    }
    // Nothing comes after the item that holds the image of line 9.
    let asides = deep_page
        .matches("<aside class=\"system-message\">")
        .count();
    assert_eq!(asides, 1, "{deep_page}");
    let text = "Could not get size from &quot;../_images/bad.png&quot;:";
    assert!(deep_page.contains(text), "{deep_page}");
    let out = sphinx_ultra::utils::canonicalize_simplified(&out).unwrap();
    // The source directory is `<out>-src`, so the separator is part of it.
    let out = escaped(&out.join(""));
    for page in [&page, &deep_page] {
        assert!(!page.contains(&out), "{page}");
    }
}

/// A caption's `numfig_format` entry that Python cannot apply to the number
/// ends the build as its exception, at the caption (C8 row 3).
//
// oracle: S5b/plan5b2/probes/p08_e2e_t26.out, 1. Sphinx names no location;
// the one here is this crate's.
#[test]
fn a_numfig_format_that_is_no_format_crashes_on_the_caption() {
    const UNREADABLE: &str =
        "<SRCDIR>/index.rst:4: WARNING: image file not readable: pic.png [image.not_readable]\n";
    const UNCONVERTED: &str = "TypeError: not all arguments converted during string formatting";
    let figure = ".. figure:: pic.png\n\n   Cap\n";
    let table = ".. table:: Cap\n\n   == ==\n   a  b\n   == ==\n";
    let code = ".. code-block:: text\n   :caption: Cap\n\n   x\n";
    for (row, figtype, construct, format, exception) in [
        ("no-conversion", "figure", figure, "'Figure'", UNCONVERTED),
        (
            "number",
            "figure",
            figure,
            "'Fig %d'",
            "TypeError: %d format: a real number is required, not str",
        ),
        (
            "two",
            "figure",
            figure,
            "'Fig %s %s'",
            "TypeError: not enough arguments for format string",
        ),
        (
            "key",
            "figure",
            figure,
            "'Fig %(n)s'",
            "TypeError: format requires a mapping",
        ),
        (
            "incomplete",
            "figure",
            figure,
            "'Fig %'",
            "ValueError: incomplete format",
        ),
        (
            "unsupported",
            "figure",
            figure,
            "'Fig %z'",
            "ValueError: unsupported format character 'z' (0x7a) at index 5",
        ),
        (
            "int",
            "figure",
            figure,
            "5",
            "TypeError: unsupported operand type(s) for %: 'int' and 'str'",
        ),
        ("table", "table", table, "'Table {number}'", UNCONVERTED),
        ("code", "code-block", code, "'L'", UNCONVERTED),
    ] {
        let conf =
            format!("project = 'Temp'\nnumfig = True\nnumfig_format = {{'{figtype}': {format}}}\n");
        let index = format!("Index\n=====\n\n{construct}");
        // The line of a figure's caption, or that of the directive.
        let (records, line) = match figtype {
            "figure" => (UNREADABLE, 6),
            _ => ("", 4),
        };
        let location = format!("<SRCDIR>/index.rst:{line}");
        assert_eq!(
            crash_stream(
                &format!("t26-numfig-format-{row}"),
                &[("conf.py", &conf), ("index.rst", &index)],
                &[],
                &[],
            ),
            format!(
                "{records}{}",
                crash_report(None, exception, Some(&location))
            ),
            "{row}"
        );
    }
}

/// The crash of a caption follows the records of its page. The page before
/// it stays, and nothing that follows the pages is written.
//
// oracle: S5b/plan5b2/probes/p08_e2e_t26.out, 2.
#[test]
fn a_caption_crash_follows_the_records_and_keeps_the_earlier_page() {
    let test = "t26-caption-crash";
    let src = temp_source(
        test,
        &[
            (
                "conf.py",
                "project = 'Temp'\nnumfig = True\nnumfig_format = {'table': 'Table'}\n",
            ),
            (
                "index.rst",
                "Index\n=====\n\n:ref:`nope`\n\n.. table:: Cap\n\n   == ==\n   a  b\n   == ==\n",
            ),
            ("a.rst", ":orphan:\n\nA\n=\n\n:ref:`nope-a`\n"),
        ],
    );
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(2), "{}", stderr_of(&result));
    let records = "\
<SRCDIR>/a.rst:6: WARNING: undefined label: 'nope-a' [ref.ref]
<SRCDIR>/index.rst:4: WARNING: undefined label: 'nope' [ref.ref]
";
    let crash = crash_report(
        None,
        "TypeError: not all arguments converted during string formatting",
        Some("<SRCDIR>/index.rst:6"),
    );
    assert_eq!(stream, format!("{records}{crash}"));
    assert_eq!(html_pages(&out), [PathBuf::from("a.html")]);
    for name in ["searchindex.js", "objects.inv"] {
        assert!(!out.join(name).exists(), "{name}");
    }
    assert!(out.join("_static").exists());
}

/// A `numfig_format` entry that is `None` is a record without a location,
/// after the page's own, and the number's element stays open.
//
// oracle: S5b/plan5b2/probes/p08_e2e_t26.out, 3.
#[test]
fn a_numfig_format_entry_that_is_none_is_a_record() {
    let test = "t26-format-none";
    let src = temp_source(
        test,
        &[
            (
                "conf.py",
                "project = 'Temp'\nnumfig = True\n\
                 numfig_format = {'figure': None, 'table': None}\n",
            ),
            (
                "index.rst",
                "Index\n=====\n\n.. figure:: pic.png\n\n   Cap\n\n.. table:: Tab\n\n   \
                 == ==\n   a  b\n   == ==\n\n:ref:`nope`\n",
            ),
        ],
    );
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(
        stream,
        "\
<SRCDIR>/index.rst:4: WARNING: image file not readable: pic.png [image.not_readable]
<SRCDIR>/index.rst:14: WARNING: undefined label: 'nope' [ref.ref]
WARNING: numfig_format is not defined for figure
WARNING: numfig_format is not defined for table
"
    );
    let page = std::fs::read_to_string(out.join("index.html")).unwrap();
    for caption in [
        "<p><span class=\"caption-number\"><span class=\"caption-text\">Cap</span>",
        "<caption><span class=\"caption-number\"><span class=\"caption-text\">Tab</span>",
    ] {
        assert!(page.contains(caption), "{caption}\n{page}");
    }
}

/// `html_secnumber_suffix` is part of a `%` format in the link of a numbered
/// toctree, where a conversion ends the build (C8 row 5), and plain text in
/// a heading and in the page's title.
//
// oracle: S5b/plan5b2/probes/p08_e2e_t26.out, 4; the location is this
// crate's.
#[test]
fn a_secnumber_suffix_with_a_conversion_crashes_on_the_first_numbered_link() {
    const NUMBERED: &str = "Index\n=====\n\n.. toctree::\n   :numbered:\n\n   z\n";
    const Z: (&str, &str) = ("z.rst", "Zed\n===\n\ntext\n");
    let conf = |suffix: &str| format!("project = 'Temp'\nhtml_secnumber_suffix = {suffix}\n");
    for (row, suffix, exception) in [
        (
            "s",
            "'%s '",
            "TypeError: not enough arguments for format string",
        ),
        (
            "d",
            "'%d '",
            "TypeError: not enough arguments for format string",
        ),
        ("bare", "'%'", "ValueError: incomplete format"),
        ("space", "'% '", "ValueError: incomplete format"),
    ] {
        let conf = conf(suffix);
        assert_eq!(
            crash_stream(
                &format!("t26-suffix-{row}"),
                &[("conf.py", &conf), ("index.rst", NUMBERED), Z],
                &[],
                &[],
            ),
            crash_report(None, exception, Some("<SRCDIR>/index.rst:4")),
            "{row}"
        );
    }

    let test = "t26-suffix-escaped";
    let src = temp_source(
        test,
        &[("conf.py", &conf("'%% '")), ("index.rst", NUMBERED), Z],
    );
    let files = silent_build(&src, &out_dir(test));
    let page = |name: &str| String::from_utf8(files[name].clone()).unwrap();
    for (name, part) in [
        (
            "index.html",
            "<li class=\"toctree-l1\"><a class=\"reference internal\" href=\"z.html\">1% Zed</a></li>",
        ),
        (
            "z.html",
            "<h1><span class=\"section-number\">1%% </span>Zed<a class=\"headerlink\" href=\"#zed\" title=\"Link to this heading\">¶</a></h1>",
        ),
        (
            "z.html",
            "    <title>1%% Zed &#8212; Temp  documentation</title>",
        ),
    ] {
        assert!(page(name).contains(part), "{part}\n{}", page(name));
    }

    let test = "t26-suffix-unnumbered";
    let unnumbered = NUMBERED.replace("   :numbered:\n", "");
    let src = temp_source(
        test,
        &[("conf.py", &conf("'%s '")), ("index.rst", &unnumbered), Z],
    );
    silent_build(&src, &out_dir(test));
}

/// Each file a document offers is copied once, below the digest of its path,
/// and linked from a page at any depth. A second build into the same
/// directory, with other jobs, leaves the same files.
//
// oracle: S5b/plan5b2/probes/p08_e2e_t26.out, 5, "downloads".
#[test]
fn downloads_are_copied_and_linked_from_any_depth() {
    let test = "t26-downloads";
    let src = temp_source(
        test,
        &[
            (
                "index.rst",
                "Index\n=====\n\n.. toctree::\n\n   sub/deep\n   a/b/c\n\n\
                 :download:`f.txt` :download:`sp ace.txt` :download:`missing.txt` \
                 :download:`https://e.org/x.zip`\n",
            ),
            (
                "sub/deep.rst",
                "Deep\n====\n\n:download:`g.txt` :download:`../f.txt`\n",
            ),
            ("a/b/c.rst", "C\n=\n\n:download:`/sub/g.txt`\n"),
            ("f.txt", "f\n"),
            ("sp ace.txt", "s\n"),
            ("sub/g.txt", "g\n"),
        ],
    );
    let out = out_dir(test);
    let build = |jobs: &str| {
        let (result, stream) = warning_stream(&src, &out, &["-E", "-j", jobs]);
        assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
        assert_eq!(
            stream,
            "<SRCDIR>/index.rst:9: WARNING: download file not readable: <SRCDIR>/missing.txt \
             [download.not_readable]\n"
        );
        output_files(&out)
    };
    let files = build("1");
    let downloads: Vec<(&str, &[u8])> = files
        .iter()
        .filter_map(|(name, bytes)| Some((name.strip_prefix("_downloads/")?, bytes.as_slice())))
        .collect();
    let expected: [(&str, &[u8]); 3] = [
        ("22c9e09cf3795d024579387b59906c3b/sp ace.txt", b"s\n"),
        ("8a7cbf1fec08be06692c97095048ab68/f.txt", b"f\n"),
        ("feae585b0a17a20e9e41978e85bfc62f/g.txt", b"g\n"),
    ];
    assert_eq!(downloads, expected);
    for (name, part) in [
        (
            "index.html",
            "href=\"_downloads/8a7cbf1fec08be06692c97095048ab68/f.txt\"",
        ),
        (
            "index.html",
            "href=\"_downloads/22c9e09cf3795d024579387b59906c3b/sp%20ace.txt\"",
        ),
        (
            "index.html",
            "<code class=\"xref download docutils literal notranslate\"><span class=\"pre\">missing.txt</span></code> <a class=\"reference download external\" download=\"\" href=\"https://e.org/x.zip\">",
        ),
        (
            "sub/deep.html",
            "href=\"../_downloads/feae585b0a17a20e9e41978e85bfc62f/g.txt\"",
        ),
        (
            "sub/deep.html",
            "href=\"../_downloads/8a7cbf1fec08be06692c97095048ab68/f.txt\"",
        ),
        (
            "a/b/c.html",
            "href=\"../../_downloads/feae585b0a17a20e9e41978e85bfc62f/g.txt\"",
        ),
    ] {
        let page = String::from_utf8_lossy(&files[name]);
        assert!(page.contains(part), "{name}: {part}\n{page}");
    }

    let again = build("4");
    assert!(files.keys().eq(again.keys()));
    for (name, bytes) in &files {
        assert!(*bytes == again[name], "{name} differs");
    }
}

/// A download that is a directory passes the read and cannot be copied: a
/// record before those of the pages, and the build goes on.
//
// oracle: S5b/plan5b2/probes/p08_e2e_t26.out, 5, "directories", where Sphinx
// prints `zdir` first, the order of the document; the text after the last
// colon is this platform's (C25).
#[test]
fn a_download_that_is_a_directory_is_a_record() {
    let test = "t26-download-directory";
    let src = temp_source(
        test,
        &[
            (
                "index.rst",
                "Index\n=====\n\n:download:`zdir` :download:`ok.txt` :download:`adir`\n\n\
                 :ref:`nope`\n",
            ),
            ("zdir/x.txt", "x"),
            ("adir/x.txt", "x"),
            ("ok.txt", "ok\n"),
        ],
    );
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    // The repr of a `Path` has `/` on every platform, which the helper does
    // not spell where a path prints with `\`.
    let root = sphinx_ultra::utils::canonicalize_simplified(&src).unwrap();
    let root = format!("{}/", root.display()).replace('\\', "/");
    let stream = stream.replace(&root, "<SRCDIR>/");
    let lines: Vec<&str> = stream.lines().collect();
    assert_eq!(lines.len(), 3, "{stream}");
    for (line, name) in lines.iter().zip(["adir", "zdir"]) {
        let start = format!("WARNING: cannot copy downloadable file _StrPath('<SRCDIR>/{name}'): ");
        assert!(line.starts_with(&start), "{line}");
    }
    assert_eq!(
        lines[2],
        "<SRCDIR>/index.rst:6: WARNING: undefined label: 'nope' [ref.ref]"
    );
    let downloads = files_below(&out.join("_downloads"));
    let downloads: Vec<&str> = downloads.keys().map(String::as_str).collect();
    assert_eq!(downloads, ["ba3c0324042879243fb3be55c24f575c/ok.txt"]);
}

/// A numbered document that sorts before the page of its toctree ends the
/// build at its own local toc, after the records of its page: the number of
/// a link there is part of the same `%` format (C8 row 5).
//
// oracle: S5b/plan5b2/probes/p08_e2e_t28.out, 1; the location is this
// crate's.
#[test]
fn a_secnumber_suffix_crash_through_the_local_toc() {
    for (row, suffix, exception) in [
        (
            "s",
            "'%s '",
            "TypeError: not enough arguments for format string",
        ),
        ("bare", "'%'", "ValueError: incomplete format"),
    ] {
        let conf = format!("project = 'Temp'\nhtml_secnumber_suffix = {suffix}\n");
        let stream = crash_stream(
            &format!("t27-suffix-{row}"),
            &[
                ("conf.py", &conf),
                (
                    "index.rst",
                    "Index\n=====\n\n.. toctree::\n   :numbered:\n\n   a\n",
                ),
                ("a.rst", "Aye\n===\n\n:ref:`nope`\n\nSub\n---\n\ntext\n"),
            ],
            &[],
            &[],
        );
        let report = crash_report(None, exception, Some("<SRCDIR>/a.rst"));
        assert_eq!(
            stream,
            format!("<SRCDIR>/a.rst:4: WARNING: undefined label: 'nope' [ref.ref]\n{report}"),
            "{row}"
        );
    }
}

/// A `download` role in a section title ends the build at the local toc of
/// its document (C8 row 22): the downloads are copied, the pages before it
/// are written and its page's own records are printed. A title that
/// `:tocdepth:` cuts from the toc ends nothing.
//
// oracle: S5b/plan5b2/probes/p08_k07.out, 4 and 5, and p08_e2e_t28.out, 2;
// the location is this crate's.
#[test]
fn a_download_role_in_a_title_ends_the_build() {
    const DOWNLOAD: &str = "_downloads/8a7cbf1fec08be06692c97095048ab68/f.txt";
    const CONF: (&str, &str) = ("conf.py", "project = 'Temp'\n");
    let report = |document: &str| {
        let location = format!("<SRCDIR>/{document}");
        crash_report(None, "KeyError: 'anchorname'", Some(&location))
    };

    let test = "t27-title-download";
    let title = "Get :download:`f.txt`\n=====================\n\ntext\n";
    let src = temp_source(test, &[CONF, ("index.rst", title), ("f.txt", "f")]);
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(2), "{}", stderr_of(&result));
    assert_eq!(stream, report("index.rst"));
    assert_eq!(srcdir_spelled(&result.stderr, &src), stream);
    assert_eq!(html_pages(&out), Vec::<PathBuf>::new());
    assert_eq!(output_files(&out)[DOWNLOAD], b"f");

    let title =
        "Get :download:`https://e.org/f.zip`\n===================================\n\ntext\n";
    let stream = crash_stream(
        "t27-title-download-url",
        &[CONF, ("index.rst", title)],
        &[],
        &[],
    );
    assert_eq!(stream, report("index.rst"));

    let test = "t27-title-download-later-page";
    let src = temp_source(
        test,
        &[
            ("conf.py", "project = 'Temp'\nhtml_theme = 'basic'\n"),
            ("index.rst", "Index\n=====\n\n.. toctree::\n\n   b\n"),
            ("0.rst", ":orphan:\n\nZero\n====\n\n:ref:`nope0`\n"),
            (
                "b.rst",
                "Get :download:`f.txt`\n=====================\n\n:ref:`nope`\n",
            ),
            ("f.txt", "f"),
        ],
    );
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(2), "{}", stderr_of(&result));
    let records = "\
<SRCDIR>/0.rst:6: WARNING: undefined label: 'nope0' [ref.ref]
<SRCDIR>/b.rst:4: WARNING: undefined label: 'nope' [ref.ref]
";
    assert_eq!(stream, format!("{records}{}", report("b.rst")));
    assert_eq!(html_pages(&out), [PathBuf::from("0.html")]);

    let test = "t27-title-download-cut";
    let source = ":tocdepth: 1\n\nIndex\n=====\n\n\
                  Get :download:`f.txt`\n---------------------\n\ntext\n";
    let src = temp_source(test, &[CONF, ("index.rst", source), ("f.txt", "f")]);
    let files = silent_build(&src, &out_dir(test));
    assert!(files.contains_key("index.html"));
}

/// The record of a toctree entry whose document has no title: `location`
/// below the source directory, and the document.
fn no_title(location: &str, docname: &str) -> String {
    format!(
        "<SRCDIR>/{location}: WARNING: toctree contains reference to document '{docname}' that \
         doesn't have a title: no link will be generated [toc.no_title]\n"
    )
}

/// The toctree of a sidebar is resolved again for every page that shows it,
/// an index page too, and each time prints the records of the entries it
/// expands: with `sidebar_collapse` those on the way to the page, with
/// `sidebar_includehidden` those of a hidden toctree. `basic`'s sidebars
/// have no such toctree.
//
// oracle: S5b/plan5b2/probes/p08_e2e_t28.out, 4.
#[test]
fn the_sidebar_repeats_a_toctree_record_per_page() {
    const NESTED: [(&str, &str); 4] = [
        ("index.rst", "Index\n=====\n\n.. toctree::\n\n   a\n   b\n"),
        ("a.rst", "A\n=\n\n.. toctree::\n\n   notitle\n"),
        ("b.rst", "B\n=\n"),
        ("notitle.rst", "text only\n"),
    ];
    const HIDDEN: [(&str, &str); 3] = [
        (
            "index.rst",
            "Index\n=====\n\n.. toctree::\n\n   a\n\n.. toctree::\n   :hidden:\n\n   notitle\n",
        ),
        ("a.rst", "A\n=\n"),
        ("notitle.rst", "text only\n"),
    ];
    for (row, documents, conf, location, times) in [
        ("nested", &NESTED[..], "", "a.rst:4", 4),
        (
            "nested-expanded",
            &NESTED,
            "html_theme_options = {'sidebar_collapse': False}\n",
            "a.rst:4",
            8,
        ),
        (
            "nested-basic",
            &NESTED,
            "html_theme = 'basic'\n",
            "a.rst:4",
            2,
        ),
        ("hidden", &HIDDEN, "", "index.rst:8", 5),
        (
            "hidden-left-out",
            &HIDDEN,
            "html_theme_options = {'sidebar_includehidden': False}\n",
            "index.rst:8",
            0,
        ),
    ] {
        let test = format!("t28-repeats-{row}");
        let conf = format!("project = 'Temp'\n{conf}");
        let mut files = vec![("conf.py", conf.as_str())];
        files.extend_from_slice(documents);
        let src = temp_source(&test, &files);
        let (result, stream) = warning_stream(&src, &out_dir(&test), &[]);
        assert!(result.status.success(), "{row}: {}", stderr_of(&result));
        assert_eq!(stream, no_title(location, "notitle").repeat(times), "{row}");
    }
}

/// The report of the `ThemeError` Sphinx 9.1.0 raises for the page
/// `pagename`, a document of the source directory itself, when `toctree()`
/// raises `reason`.
fn sidebar_theme_error(pagename: &str, reason: &str) -> String {
    crash_report(
        Some("Theme error"),
        &format!(
            "sphinx.errors.ThemeError: An error happened in rendering the page {pagename}.\n    \
             Reason: {reason}"
        ),
        Some(&format!("<SRCDIR>/{pagename}.rst")),
    )
}

/// A `html_secnumber_suffix` that is no format string for a number ends the
/// build at the first page whose sidebar shows a numbered entry, after the
/// records of that page and before the page is written (C8 row 5): here an
/// orphan that sorts first, whose own body and toc have no number. Under
/// `basic` that page is written, and the root's body ends the build.
//
// oracle: S5b/plan5b2/probes/p08_e2e_t28.out, 5; S5b/t28/ondisk.out for the
// two pages with records; the locations are this crate's.
#[test]
fn a_secnumber_suffix_crash_in_a_sidebar_is_a_theme_error() {
    const INDEX: (&str, &str) = (
        "index.rst",
        "Index\n=====\n\n.. toctree::\n   :numbered:\n\n   z\n",
    );
    const A: (&str, &str) = ("a.rst", ":orphan:\n\nAye\n===\n\n:ref:`nope`\n");
    const Z: (&str, &str) = ("z.rst", "Zed\n===\n\ntext\n");
    let record = "<SRCDIR>/a.rst:6: WARNING: undefined label: 'nope' [ref.ref]\n";
    let not_enough = "TypeError('not enough arguments for format string')";
    for (row, suffix, reason) in [
        ("s", "'%s '", not_enough),
        ("bare", "'%'", "ValueError('incomplete format')"),
    ] {
        let conf = format!("project = 'Temp'\nhtml_secnumber_suffix = {suffix}\n");
        let files = [("conf.py", conf.as_str()), INDEX, A, Z];
        let stream = crash_stream(&format!("t28-suffix-{row}"), &files, &[], &[]);
        let report = sidebar_theme_error("a", reason);
        assert_eq!(stream, format!("{record}{report}"), "{row}");
    }

    let test = "t28-suffix-basic";
    let conf = "project = 'Temp'\nhtml_theme = 'basic'\nhtml_secnumber_suffix = '%s '\n";
    let src = temp_source(test, &[("conf.py", conf), INDEX, A, Z]);
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(2), "{}", stderr_of(&result));
    let report = crash_report(
        None,
        "TypeError: not enough arguments for format string",
        Some("<SRCDIR>/index.rst:4"),
    );
    assert_eq!(stream, format!("{record}{report}"));
    assert_eq!(html_pages(&out), [PathBuf::from("a.html")]);

    // The orphan sorts before a numbered page with a record of its own.
    let test = "t28-suffix-orphan-first";
    let src = temp_source(
        test,
        &[
            (
                "conf.py",
                "project = 'Temp'\nhtml_secnumber_suffix = '%s '\n",
            ),
            (
                "index.rst",
                "Index\n=====\n\n.. toctree::\n   :numbered:\n\n   a\n   b\n",
            ),
            ("0.rst", ":orphan:\n\nZero\n====\n\n:ref:`nope0`\n"),
            ("a.rst", "Aye\n===\n\n:ref:`nope`\n"),
            ("b.rst", "Bee\n===\n"),
        ],
    );
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(2), "{}", stderr_of(&result));
    let record = "<SRCDIR>/0.rst:6: WARNING: undefined label: 'nope0' [ref.ref]\n";
    let report = sidebar_theme_error("0", not_enough);
    assert_eq!(stream, format!("{record}{report}"));
    let mut left = sorted_names(&out);
    left.retain(|name| name != ".sphinx-ultra-cache");
    assert_eq!(left, ["_sources", "_static"]);
    assert_eq!(sorted_names(&out.join("_sources")), Vec::<String>::new());
}

/// The arguments of a template's `toctree()` are read as Python reads them:
/// what raises there ends the build at the first page. Without a toctree in
/// the root document `maxdepth` is not converted, and no value of it fails.
//
// oracle: S5b/plan5b2/probes/p08_e2e_t28.out, 5; S5b/t28/q_callnone.out for
// the project without a toctree.
#[test]
fn toctree_arguments_fail_as_python_does() {
    const CONF: (&str, &str) = (
        "conf.py",
        "project = 'Temp'\ntemplates_path = ['_templates']\n",
    );
    const INDEX: (&str, &str) = ("index.rst", "Index\n=====\n\n.. toctree::\n\n   a\n");
    const A: (&str, &str) = ("a.rst", "A\n=\n");
    let template = Path::new("_templates").join("layout.html");
    let template = template.to_str().unwrap();
    let layout = |call: &str| {
        format!(
            "{{% extends '!layout.html' %}}{{% block footer %}}{{{{ {call} }}}}{{{{ super() }}}}\
             {{% endblock %}}\n"
        )
    };
    for (row, call, reason) in [
        (
            "literal",
            "toctree(maxdepth='x')",
            "ValueError(\"invalid literal for int() with base 10: 'x'\")",
        ),
        (
            "name",
            "toctree(nosuch=1)",
            "TypeError(\"global_toctree_for_doc() got an unexpected keyword argument 'nosuch'\")",
        ),
        (
            "none",
            "toctree(maxdepth=none)",
            "TypeError(\"int() argument must be a string, a bytes-like object or a real number, \
             not 'NoneType'\")",
        ),
    ] {
        let layout = layout(call);
        let files = [CONF, INDEX, A, (template, layout.as_str())];
        let stream = crash_stream(&format!("t28-arguments-{row}"), &files, &[], &[]);
        assert_eq!(stream, sidebar_theme_error("a", reason), "{row}");
    }

    let test = "t28-arguments-valid";
    let valid = layout("toctree(collapse=nosuchname, maxdepth='')");
    let src = temp_source(test, &[CONF, INDEX, A, (template, &valid)]);
    silent_build(&src, &out_dir(test));

    let test = "t28-arguments-no-toctree";
    let unread = layout("toctree(maxdepth='x')");
    let src = temp_source(
        test,
        &[CONF, ("index.rst", "Index\n=====\n"), (template, &unread)],
    );
    silent_build(&src, &out_dir(test));
}

/// A `download` role in the title of a document a sidebar shows ends the
/// build at the first page with that sidebar (C8 row 22).
//
// oracle: S5b/plan5b2/probes/p08_e2e_t28.out, 5; the location is this
// crate's.
#[test]
fn a_download_title_in_a_sidebar_is_a_theme_error() {
    let stream = crash_stream(
        "t28-download-title",
        &[
            ("conf.py", "project = 'Temp'\n"),
            ("index.rst", "Index\n=====\n\n.. toctree::\n\n   z\n"),
            ("0.rst", ":orphan:\n\nZero\n====\n"),
            (
                "z.rst",
                "Get :download:`f.txt`\n=====================\n\ntext\n",
            ),
            ("f.txt", "f"),
        ],
        &[],
        &[],
    );
    assert_eq!(stream, sidebar_theme_error("0", "KeyError('refuri')"));
}

/// The titles of the next, the previous and the parent documents are
/// rendered for the page that links to them, outside its template: what
/// fails there ends the build at that page, after its records.
/// `rellinks` of `html_context` must be a list for a page with a next or a
/// previous document.
//
// oracle: S5b/t28/ondisk.out; the locations are this crate's.
#[test]
fn a_failing_relation_link_ends_the_build_at_its_page() {
    let record = "<SRCDIR>/a.rst:4: WARNING: undefined label: 'nope' [ref.ref]\n";
    let stream = crash_stream(
        "t28-relation-math",
        &[
            ("conf.py", "project = 'Temp'\nmathjax_inline = ['$']\n"),
            ("index.rst", "Index\n=====\n\n.. toctree::\n\n   a\n   m\n"),
            ("a.rst", "Aye\n===\n\n:ref:`nope`\n"),
            ("m.rst", "Em :math:`x`\n============\n\n:ref:`nopem`\n"),
        ],
        &[],
        &[],
    );
    let report = crash_report(
        None,
        "IndexError: list index out of range",
        Some("<SRCDIR>/a.rst"),
    );
    assert_eq!(stream, format!("{record}{report}"));

    let stream = page_failure_stream(
        "t28-relation-rellinks",
        &[
            (
                "conf.py",
                "project = 'Temp'\nhtml_context = {'rellinks': 'ab'}\n",
            ),
            ("index.rst", "Index\n=====\n\n.. toctree::\n\n   b\n"),
            ("a.rst", ":orphan:\n\nAye\n===\n\n:ref:`nope`\n"),
            ("b.rst", "Bee\n===\n\n:ref:`nopeb`\n"),
        ],
        &[],
        "",
        &["a.html"],
    );
    let records = "\
<SRCDIR>/a.rst:6: WARNING: undefined label: 'nope' [ref.ref]
<SRCDIR>/b.rst:4: WARNING: undefined label: 'nopeb' [ref.ref]
";
    let report = crash_report(
        None,
        "AttributeError: 'str' object has no attribute 'append'",
        Some("<SRCDIR>/b.rst"),
    );
    assert_eq!(stream, format!("{records}{report}"));
}

/// The links of a page below a subdirectory start from its directory: those
/// of the sidebar's toctree and those to the documents around it.
//
// oracle: S5b/plan5b2/probes/p08_e2e_t28.out, 6.
#[test]
fn relations_and_the_sidebar_link_from_a_subdirectory() {
    let test = "t28-subdirectory";
    let path = |parts: &[&str]| parts.iter().collect::<PathBuf>().display().to_string();
    let guide = path(&["guide", "index.rst"]);
    let install = path(&["guide", "install.rst"]);
    let more = path(&["guide", "deep", "more.rst"]);
    let src = temp_source(
        test,
        &[
            ("conf.py", "project = 'Temp'\n"),
            (
                "index.rst",
                "Index\n=====\n\n.. toctree::\n   :maxdepth: 3\n\n   intro\n   guide/index\n",
            ),
            ("intro.rst", "Intro\n=====\n"),
            (
                &guide,
                "Guide\n=====\n\n.. toctree::\n\n   install\n   deep/more\n",
            ),
            (&install, "Install\n=======\n"),
            (&more, "More\n====\n\nSec\n---\n"),
        ],
    );
    let files = silent_build(&src, &out_dir(test));
    let page = |name: &str| String::from_utf8(files[name].clone()).unwrap();
    for (name, parts) in [
        (
            "guide/deep/more.html",
            &[
                "    <link rel=\"prev\" title=\"Install\" href=\"../install.html\" />",
                "<li class=\"toctree-l1\"><a class=\"reference internal\" \
                 href=\"../../intro.html\">Intro</a></li>",
                "<li class=\"toctree-l1 current\"><a class=\"reference internal\" \
                 href=\"../index.html\">Guide</a><ul class=\"current\">",
                "<li class=\"toctree-l2 current\"><a class=\"current reference internal\" \
                 href=\"#\">More</a><ul>",
                "<li class=\"toctree-l3\"><a class=\"reference internal\" \
                 href=\"#sec\">Sec</a></li>",
                "  <li><a href=\"../../index.html\">Documentation overview</a><ul>",
                "  <li><a href=\"../index.html\">Guide</a><ul>",
                "      <li>Previous: <a href=\"../install.html\" \
                 title=\"previous chapter\">Install</a></li>",
            ][..],
        ),
        (
            "guide/index.html",
            &[
                "    <link rel=\"next\" title=\"Install\" href=\"install.html\" />",
                "    <link rel=\"prev\" title=\"Intro\" href=\"../intro.html\" />",
            ],
        ),
        (
            "genindex.html",
            &["<li class=\"toctree-l1\"><a class=\"reference internal\" \
                 href=\"guide/index.html\">Guide</a></li>"],
        ),
    ] {
        let text = page(name);
        for part in parts {
            assert!(text.contains(part), "{name}: {part}\n{text}");
        }
    }
    assert!(!page("guide/deep/more.html").contains("rel=\"next\""));
}

/// A whole `-D` goes by what Sphinx registers, not by the fields of this
/// crate: a name it does not register, a field of this crate's own or a value
/// of an extension that is not loaded, gets its record and changes nothing,
/// and a registered one its conversion. Each stream, exit status and effect
/// is Sphinx 9.1.0's (`final2/fix-cli/p2/check_rows.out`).
#[test]
fn an_override_follows_the_registry_before_the_typed_field() {
    let unknown = |name: &str| {
        format!(
            "WARNING: unknown config value '{name}' in override, ignoring\n<SRCDIR>/index.rst:8: \
             WARNING: py:func reference target not found: other [ref.func]\n"
        )
    };
    let number =
        |name: &str| format!("WARNING: invalid number 'x' for config value '{name}', ignoring\n");
    let ignored = "<SRCDIR>/index.rst:8: WARNING: py:func reference target not found: other \
                   [ref.func]\n";
    let not_ignored = "<SRCDIR>/index.rst:8: WARNING: py:func reference target not found: nosuch \
                       [ref.func]\n";
    let not_a_bool = |name: &str| {
        format!(
            "\nConfiguration error!\n\n    sphinx.errors.ConfigError: '{name}' must be '0' or \
             '1', got 'true'\n"
        )
    };
    let string = |name: &str, types: &str| {
        format!("WARNING: The config value `{name}' has type `str'; expected {types}.\n")
    };
    let intersphinx = "extensions = ['sphinx.ext.intersphinx']\n";
    // conf.py's extra lines, the override, the exit status and the stream.
    let mut rows: Vec<(&str, String, i32, String)> = Vec::new();
    for (name, value) in [
        ("tags", "secret"),
        ("fail_on_warning", "1"),
        ("fail_on_warning", "x"),
        ("doctree_dir", "elsewhere"),
        ("parallel_jobs", "2"),
        ("parallel_jobs", "x"),
        ("intersphinx_timeout", "3"),
        ("intersphinx_cache_limit", "3"),
        ("validate_directives", "1"),
        ("template_dirs", "x"),
    ] {
        rows.push(("", format!("{name}={value}"), 0, unknown(name)));
    }
    rows.extend([
        (
            "",
            "numfig_secnum_depth=x".to_string(),
            0,
            number("numfig_secnum_depth") + ignored,
        ),
        (
            "",
            "numfig_secnum_depth=-1".to_string(),
            0,
            ignored.to_string(),
        ),
        (
            "",
            "numfig_secnum_depth=99999999999".to_string(),
            0,
            ignored.to_string(),
        ),
        (
            "",
            "nitpick_ignore=a,b".to_string(),
            0,
            not_ignored.to_string() + ignored,
        ),
        (
            "nitpicky = False\n",
            "nitpick_ignore_regex=a,b".to_string(),
            0,
            String::new(),
        ),
        ("", "nitpicky=true".to_string(), 2, not_a_bool("nitpicky")),
        (
            "",
            "tls_verify=true".to_string(),
            2,
            not_a_bool("tls_verify"),
        ),
        (
            "",
            "show_warning_types=true".to_string(),
            2,
            not_a_bool("show_warning_types"),
        ),
        (
            "",
            "show_warning_types=0".to_string(),
            0,
            ignored.replace(" [ref.func]", ""),
        ),
        (
            "",
            "maximum_signature_line_length=5".to_string(),
            0,
            string("maximum_signature_line_length", "`NoneType' or `int'") + ignored,
        ),
        (
            "",
            "python_maximum_signature_line_length=x".to_string(),
            0,
            string(
                "python_maximum_signature_line_length",
                "`NoneType' or `int'",
            ) + ignored,
        ),
        (
            intersphinx,
            "intersphinx_cache_limit=x".to_string(),
            0,
            number("intersphinx_cache_limit") + ignored,
        ),
        (
            intersphinx,
            "intersphinx_timeout=abc".to_string(),
            0,
            string("intersphinx_timeout", "`NoneType', `float', or `int'") + ignored,
        ),
    ]);
    for (index, (conf, define, status, stream)) in rows.into_iter().enumerate() {
        let test = format!("override-registry-{index}");
        let src = temp_source(
            &test,
            &[
                (
                    "conf.py",
                    &format!("nitpicky = True\nnitpick_ignore = [('py:func', 'nosuch')]\n{conf}"),
                ),
                (
                    "index.rst",
                    "Title\n=====\n\n.. only:: secret\n\n   Hidden.\n\n\
                     :py:func:`nosuch` :py:func:`other`\n",
                ),
            ],
        );
        let out = out_dir(&test);
        // The directory `-D doctree_dir` would name is relative to this one.
        let log = src.with_extension("w");
        let result = bin()
            .current_dir(&src)
            .arg(&src)
            .arg(&out)
            .args(["-q", "-D", define.as_str(), "-w"])
            .arg(&log)
            .output()
            .expect("binary should run");
        let written = srcdir_spelled(&std::fs::read(&log).unwrap(), &src);
        assert_eq!(written, stream, "{define}");
        assert_eq!(result.status.code(), Some(status), "{define}");
        assert!(!src.join("elsewhere").exists(), "{define}");
        if status == 0 {
            let page = std::fs::read_to_string(out.join("index.html")).unwrap();
            assert!(!page.contains("Hidden."), "{define}");
            // sphinx-ultra's own directory, where no `-d` names another.
            assert!(out.join(".sphinx-ultra-cache").is_dir(), "{define}");
        }
    }
}

/// `conf.py`'s `extensions` that this crate cannot evaluate may hold the
/// extension that registers a `-D` name, which Sphinx then takes without a
/// record (`final2/fix-cli/p2/green.out`): the override is ignored with a
/// NOTICE. A list the command line gives is known.
#[test]
fn an_override_under_unevaluated_extensions_is_a_notice() {
    let notice = "NOTICE: -D todo_include_todos: sphinx-ultra cannot evaluate conf.py's \
                  extensions, one of which may register this configuration value; the override \
                  is ignored\n";
    let conf = "extensions = []\nextensions.append('sphinx.ext.todo')\n";
    let src = temp_source(
        "override-extensions",
        &[("conf.py", conf), ("index.rst", "Title\n=====\n")],
    );
    let out = out_dir("override-extensions");
    let (result, written) = warning_stream(&src, &out, &["-W", "-D", "todo_include_todos=1"]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(written, "");
    assert_eq!(stderr_of(&result).matches(notice).count(), 1);

    let known = [
        "-D",
        "todo_include_todos=1",
        "-D",
        "extensions=sphinx.ext.intersphinx",
    ];
    let (result, written) = warning_stream(&src, &out, &known);
    assert_eq!(
        written,
        "WARNING: unknown config value 'todo_include_todos' in override, ignoring\n"
    );
    assert!(!stderr_of(&result).contains("-D todo_include_todos"));
}

/// A `conf.py` as old `sphinx-quickstart` files have it: its docstring is no
/// dropped statement, and a list of several lines is named on one, so that
/// every line a NOTICE prints has the prefix.
#[test]
fn a_notice_of_a_statement_of_several_lines_is_one_line() {
    let conf = "#!/usr/bin/env python3\n\"\"\"Configuration file.\n\n\
                See https://www.sphinx-doc.org\n\"\"\"\n\
                project = 'Demo'\nmaster_doc = 'index'\n\
                latex_documents = [\n    (master_doc, 'Demo.tex', 'Demo Documentation',\n     \
                'Me', 'manual'),\n]\n\
                texinfo_documents = [(\n    master_doc,\n)]\n";
    let src = temp_source(
        "notice-lines",
        &[("conf.py", conf), ("index.rst", "Title\n=====\n")],
    );
    let (result, written) = warning_stream(&src, &out_dir("notice-lines"), &[]);
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(written, "");
    let place = src.join("conf.py");
    let expected = |line: usize, name: &str, text: &str| {
        format!(
            "NOTICE: {}:{line}: unsupported value for '{name}' dropped (unsupported expression): \
             {text}\n",
            place.display()
        )
    };
    assert_eq!(
        stderr_of(&result),
        expected(8, "latex_documents", "[ …") + &expected(12, "texinfo_documents", "[( …")
    );
}

/// docutils reads a source as `utf-8-sig`: a byte order mark at the start of
/// a document is no part of its text, so the construct it stands before is
/// read. Under `source_encoding = 'utf-8'` Python keeps it, and so the
/// label is lost, as in Sphinx 9.1.0 (`final2/fix-cli/p4/red.out` and
/// `enc_red.out`; Sphinx's copy in `_sources` keeps it too).
#[test]
fn a_byte_order_mark_at_the_start_of_a_document_is_not_read() {
    let bom = "\u{feff}";
    let build = |test: &str, mark: &str| {
        let label = format!("{mark}.. _top:\n\nTop\n===\n\nText.\n");
        let field = format!("{mark}:orphan:\n\nLonely\n======\n");
        let title = format!("{mark}Title\n=====\n");
        let src = temp_source(
            test,
            &[
                (
                    "index.rst",
                    "Index\n=====\n\n.. toctree::\n\n   label\n   title\n\n:ref:`top`\n",
                ),
                ("label.rst", &label),
                ("field.rst", &field),
                ("title.rst", &title),
            ],
        );
        silent_build(&src, &out_dir(test))
    };
    let mut marked = build("bom-marked", bom);
    let mut plain = build("bom-plain", "");
    for name in ["label", "field", "title"] {
        let copy = format!("_sources/{name}.rst.txt");
        let (marked, plain) = (marked.remove(&copy), plain.remove(&copy));
        assert_eq!(
            marked.unwrap(),
            [bom.as_bytes(), &plain.unwrap()].concat(),
            "{copy}"
        );
    }
    for (name, page) in &plain {
        assert!(marked.get(name) == Some(page), "{name}");
    }
    assert_eq!(marked.len(), plain.len());

    let label = format!("{bom}.. _top:\n\nTop\n===\n\n:ref:`top`\n");
    let src = temp_source("bom-kept", &[("index.rst", &label)]);
    let keeps = ["-D", "source_encoding=utf-8"];
    let (_, written) = warning_stream(&src, &out_dir("bom-kept"), &keeps);
    assert_eq!(
        written,
        "<SRCDIR>/index.rst:6: WARNING: undefined label: 'top' [ref.ref]\n"
    );
}

/// A final file that cannot be written ends the build after the records so
/// far, with an error that names the file, in both modes.
#[test]
fn a_final_file_that_cannot_be_written_is_named_after_the_records() {
    let record = "<SRCDIR>/index.rst:4: WARNING: undefined label: 'nosuch' [ref.ref]\n";
    for name in ["searchindex.js", "objects.inv"] {
        let test = format!("unwritable-{}", name.replace('.', "-"));
        let src = temp_source(&test, &[("index.rst", "Title\n=====\n\n:ref:`nosuch`\n")]);
        let out = out_dir(&test);
        let path = out.join(name);
        std::fs::create_dir_all(&path).unwrap();
        let error = format!("cannot write {}: ", path.display());

        let (result, written) = warning_stream(&src, &out, &[]);
        assert_eq!(result.status.code(), Some(2), "{name}");
        assert_eq!(written, record, "{name}");
        let stderr = srcdir_spelled(&result.stderr, &src);
        let last = stderr.strip_prefix(record).unwrap_or(&stderr);
        assert!(last.starts_with(&format!("Error: {error}")), "{stderr}");

        let log = out.with_extension("native.w");
        let native = build(&src, &out, &["-w", log.to_str().unwrap()]);
        assert_eq!(native.status.code(), Some(1), "{name}");
        let written = srcdir_spelled(&std::fs::read(&log).unwrap(), &src);
        assert_eq!(written, record, "{name}");
        // anyhow's own print, the cause on lines of its own.
        let error = error.trim_end_matches(": ");
        assert!(stderr_of(&native).contains(error), "{}", stderr_of(&native));
    }
}

/// Sphinx looks at the source directory before the configuration
/// (`final2/fix-cli/p1/probe_x7.out`); a make-mode clean does not need it.
#[test]
fn sphinx_build_names_a_missing_source_directory() {
    let sandbox = out_dir("missing-source");
    std::fs::create_dir_all(&sandbox).unwrap();
    let sandbox = sphinx_ultra::utils::canonicalize_simplified(&sandbox).unwrap();
    let source = sandbox.join("docz");
    let file = sandbox.join("file.rst");
    std::fs::write(&file, "Title\n=====\n").unwrap();
    std::fs::write(sandbox.join("conf.py"), "").unwrap();
    let out = sandbox.join("out");
    let log = sandbox.join("w.log");
    let path = |path: &Path| path.to_str().unwrap().to_string();
    for (source, before) in [
        (&source, &[][..]),
        (&file, &[]),
        (&source, &["-M".to_string(), "html".to_string()]),
        (&source, &["-c".to_string(), path(&sandbox)]),
    ] {
        let mut args = before.to_vec();
        args.extend([path(source), path(&out), "-w".to_string(), path(&log)]);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let result = sphinx_build(&args);
        let report = format!(
            "\nApplication error!\n\n    sphinx.errors.ApplicationError: Cannot find source \
             directory ({})\n",
            source.display()
        );
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert_eq!(stderr_of(&result), report, "{args:?}");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), report, "{args:?}");
        assert!(!out.exists(), "{args:?}");
    }

    std::fs::create_dir_all(out.join("html")).unwrap();
    let clean = sphinx_build(&["-M", "clean", &path(&source), &path(&out)]);
    assert_eq!(clean.status.code(), Some(0), "{}", stderr_of(&clean));
    assert!(!out.join("html").exists());
}

/// `-j 0` is refused as Sphinx refuses it, before anything is built
/// (`final2/fix-cli/p1/probe_x7.out`).
#[test]
fn sphinx_build_refuses_a_job_number_that_is_not_positive() {
    let src = temp_source("jobs-zero", &[("index.rst", "Title\n=====\n")]);
    let out = out_dir("jobs-zero");
    for jobs in ["0", "-1"] {
        let result = sphinx_build(&[src.to_str().unwrap(), out.to_str().unwrap(), "-j", jobs]);
        assert_eq!(result.status.code(), Some(2), "{jobs}");
        assert!(
            stderr_of(&result).contains("job number should be a positive number"),
            "{jobs}: {}",
            stderr_of(&result)
        );
        assert!(!out.exists(), "{jobs}");
    }
}

/// The help of the subcommands names the sphinx-build form, whose own help
/// is a command away.
#[test]
fn the_top_level_help_names_the_sphinx_build_form() {
    let stdout = |args: &[&str]| {
        let result = sphinx_build(args);
        assert_eq!(result.status.code(), Some(0), "{args:?}");
        String::from_utf8(result.stdout).unwrap()
    };
    let top = stdout(&["--help"]);
    assert!(
        top.contains("sphinx-ultra [OPTIONS] SOURCEDIR OUTPUTDIR"),
        "{top}"
    );
    let compatible = stdout(&["SOURCEDIR", "OUTPUTDIR", "--help"]);
    assert!(compatible.contains("--write-all"), "{compatible}");
}

/// An `html_sourcelink_suffix` that leads out of the output directory ends
/// the build before it writes anything there, where Sphinx 9.1.0 copies the
/// source to the place it names. The suffixes stop inside the test's own
/// directory, where a copy that is written would be found.
//
// oracle: final2/fix-pages/p1_red.out, "suffix", "suffix-inside", "suffix-nocopy".
#[test]
fn a_source_copy_never_leaves_the_output_directory() {
    let sandbox = out_dir("sourcelink-suffix");
    let (src, out) = (
        sandbox.join("work").join("src"),
        sandbox.join("work").join("out"),
    );
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("index.rst"), "Title\n=====\n").unwrap();
    let log = sandbox.join("w.log");
    let run = |conf: &str| {
        let _ = std::fs::remove_dir_all(&out);
        std::fs::write(src.join("conf.py"), conf).unwrap();
        let [src, out, log] = [&src, &out, &log].map(|path| path.to_str().unwrap());
        let result = sphinx_build(&[src, out, "-q", "-w", log]);
        let below = |name: &String| name.starts_with("work/out/") || name == "w.log";
        let mut outside = files_below(&sandbox);
        outside.retain(|name, _| !below(name));
        let outside: Vec<String> = outside.into_keys().collect();
        assert_eq!(
            outside,
            ["work/src/conf.py", "work/src/index.rst"],
            "{conf}"
        );
        (result, std::fs::read_to_string(log).unwrap())
    };

    for suffix in ["/../../../X.txt", "/../../../../X.txt", "/../X.txt", "/.."] {
        let (result, written) = run(&format!("html_sourcelink_suffix = '{suffix}'\n"));
        let expected = format!(
            "\nConfiguration error!\n\n    sphinx.errors.ConfigError: html_sourcelink_suffix is set \
             to '{suffix}', and the copies of the sources cannot be written: the path \
             '_sources/<page>{suffix}' can lead out of the output directory, and sphinx-ultra writes \
             only inside it\n"
        );
        assert_eq!(stderr_of(&result), expected);
        assert_eq!(written, expected);
        assert_eq!(result.status.code(), Some(2), "{suffix}");
        assert!(output_files(&out).is_empty(), "{suffix}");
    }

    // A suffix that names a file below the source's name, and one no copy
    // is made with.
    for (conf, sources) in [
        (
            "html_sourcelink_suffix = '/src.txt'\n",
            &["index.rst/src.txt"][..],
        ),
        (
            "html_copy_source = False\nhtml_sourcelink_suffix = '/../../../X.txt'\n",
            &[],
        ),
    ] {
        let (result, written) = run(conf);
        assert_eq!((result.status.code(), written.as_str()), (Some(0), ""));
        let copies: Vec<String> = files_below(&out.join("_sources")).into_keys().collect();
        assert_eq!(copies, sources, "{conf}");
    }
}

/// A named pipe as an image and as a download is a record of the copy, as
/// in Sphinx 9.1.0, and the build goes on: nothing opens the pipe, which
/// would wait for a writer. The image with a `:scale:` is where Sphinx waits.
/// Only unix has named pipes in directories.
//
// oracle: final2/fix-pages/p1_red.out, "image-fifo", "image-fifo-scale" (it
// does not end), "download-fifo".
#[cfg(unix)]
#[test]
fn a_named_pipe_is_not_read() {
    let index = "Title\n=====\n\n.. image:: pipe.png\n\n:download:`pipe.bin`\n";
    let scaled = "Scaled\n======\n\n.. image:: pipe.png\n   :scale: 50\n";
    let files = [
        ("index.rst", index),
        ("scaled.rst", scaled),
        ("conf.py", "exclude_patterns = ['scaled.rst']\n"),
    ];
    let src = temp_source("named-pipe", &files);
    for name in ["pipe.png", "pipe.bin"] {
        match Command::new("mkfifo").arg(src.join(name)).status() {
            Ok(status) => assert!(status.success(), "{name}"),
            Err(error) => {
                println!("a_named_pipe_is_not_read is skipped: mkfifo: {error}");
                return;
            }
        }
    }
    let copies = "\
WARNING: cannot copy downloadable file _StrPath('<SRCDIR>/pipe.bin'): `<SRCDIR>/pipe.bin` is a named pipe
WARNING: cannot copy image file '<SRCDIR>/pipe.png': `<SRCDIR>/pipe.png` is a named pipe
";
    let size = "\
<SRCDIR>/scaled.rst:4: WARNING: Could not obtain image size. :scale: option is ignored.
<SRCDIR>/scaled.rst:4: WARNING: Cannot scale image!
  Could not get size from \"_images/pipe.png\":
  Requires Python Imaging Library. [docutils]
";
    let (_, last) = copies.split_at(copies.find('\n').unwrap() + 1);
    let out = out_dir("named-pipe");
    for (extra, expected) in [
        (&[][..], copies.to_string()),
        (
            &["-D", "exclude_patterns=index.rst", "-D", "root_doc=scaled"],
            [size, last].concat(),
        ),
    ] {
        let _ = std::fs::remove_dir_all(&out);
        let mut child = bin()
            .arg(&src)
            .arg(&out)
            .arg("-q")
            .args(extra)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // The records fit the buffer of the pipe they are read from below.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if std::time::Instant::now() > deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("the build waits for the named pipe: {extra:?}");
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        let mut stderr = Vec::new();
        child
            .stderr
            .take()
            .unwrap()
            .read_to_end(&mut stderr)
            .unwrap();
        assert_eq!(srcdir_spelled(&stderr, &src), expected, "{extra:?}");
        assert_eq!(status.code(), Some(0), "{extra:?}");
        assert!(files_below(&out.join("_images")).is_empty(), "{extra:?}");
        assert!(files_below(&out).contains_key("searchindex.js"));
    }
}

/// A title with an image has the image's `alt` in the search index, in
/// `alltitles` and among the words of the titles, as `image.astext()` gives it
/// to Sphinx 9.1.0.
//
// oracle: final2/fix-pages/m11_x4_red.out, "small".
#[test]
fn the_search_index_has_the_alt_of_an_image_in_a_title() {
    let index = "Top |i|\n=======\n\n.. toctree::\n\n   a\n\nSec |j| end\n-----------\n\n\
                 .. |i| image:: pic.png\n.. |j| image:: pic.png\n   :alt: Some word\n";
    let files = [
        ("index.rst", index),
        ("a.rst", "A\n=\n"),
        ("pic.png", "x"),
        ("conf.py", ""),
    ];
    let out = out_dir("title-image");
    silent_build(&temp_source("title-image", &files), &out);
    let value = search_value(&out);
    let expected = serde_json::json!({
        "A": [[0, null]], "Sec Some word end": [[1, "sec-j-end"]], "Top i": [[1, null]],
    });
    assert_eq!(value["alltitles"], expected);
    let expected = serde_json::json!({
        "A": 0, "Some": 1, "end": 1, "sec": 1, "top": 1, "word": 1,
    });
    assert_eq!(value["titleterms"], expected);
}

/// A project template that is not UTF-8 ends the build with an error of this
/// crate's own, which does not say that Sphinx fails: Sphinx 9.1.0 prints a
/// warning for each page, writes none and exits 0.
//
// oracle: final2/fix-pages/m11_x4_red.out, "x4", "x4-include".
#[test]
fn a_template_that_is_not_utf8_is_this_crate_s_error() {
    let conf = "project = 'P'\ntemplates_path = ['_templates']\n";
    let include = footer_layout("", "{% include \"b.html\" %}");
    for (row, name, index) in [("layout", "layout.html", 46), ("include", "b.html", 0)] {
        let test = format!("template-not-utf8-{row}");
        let files = page_project(conf, &[("_templates/layout.html", include.as_str())]);
        let src = temp_source(&test, &files);
        let mut bytes = footer_layout("", "").into_bytes()[..index].to_vec();
        bytes.push(0xff);
        std::fs::write(src.join("_templates").join(name), bytes).unwrap();
        let (result, written) = warning_stream(&src, &out_dir(&test), &[]);
        assert_eq!(result.status.code(), Some(2), "{row}");
        let message = configuration_message(&written, RECORD_A);
        let start =
            format!("sphinx-ultra cannot render template '{name}': template that is not UTF-8: ");
        assert!(message.starts_with(&start), "{message}");
        let end = format!("{name}: invalid utf-8 sequence of 1 bytes from index {index}");
        assert!(message.contains(&end), "{message}");
        assert!(message.ends_with(" for the page 'a'"), "{message}");
    }
}

/// Writes `files` below `root`, each name's parts joined, and gives their
/// paths with their texts.
fn write_tree(root: &Path, files: &[(&str, &'static str)]) -> Vec<(PathBuf, &'static str)> {
    let mut written = Vec::new();
    for (name, text) in files {
        let path = root.join(name.split('/').collect::<PathBuf>());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        written.push((path, *text));
    }
    written
}

fn assert_survives(case: &str, files: &[(PathBuf, &str)]) {
    for (path, text) in files {
        assert_eq!(
            std::fs::read_to_string(path).ok().as_deref(),
            Some(*text),
            "{case}: {}",
            path.display()
        );
    }
}

/// A mark of a build at the top does not make what lies below a build's: a
/// repository or a project anywhere in the directory keeps it whole, for
/// `clean` and for `build --clean`.
#[test]
fn clean_refuses_a_marked_directory_that_holds_a_repository_or_a_project() {
    let root = out_dir("clean-marked-sources");
    write_tree(&root, &[("docs/index.rst", "Title\n=====\n")]);
    for (index, (files, found)) in [
        (
            &[
                (".buildinfo", "mark\n"),
                (".git/HEAD", "ref: refs/heads/main\n"),
                ("docs/conf.py", "project = 'P'\n"),
                ("docs/index.rst", "Title\n=====\n"),
            ][..],
            &[".git", "docs/conf.py"][..],
        ),
        (
            &[("objects.inv", ""), ("a/b/conf.py", "project = 'P'\n")],
            &["a/b/conf.py"],
        ),
        // A worktree's `.git` is a file.
        (
            &[("searchindex.js", ""), (".git", "gitdir: elsewhere\n")],
            &[".git"],
        ),
        // Only the `_downloads` at the top is a build's, and only its
        // `conf.py`.
        (
            &[(".buildinfo", ""), ("site/_downloads/1/conf.py", "")],
            &["site/_downloads/1/conf.py"],
        ),
        (
            &[(".buildinfo", ""), ("_downloads/clone/.git/HEAD", "")],
            &["_downloads/clone/.git"],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = root.join(format!("marked-{index}"));
        let written = write_tree(&dir, files);
        for (case, result) in [
            ("clean", clean(&dir)),
            (
                "build --clean",
                build(&root.join("docs"), &dir, &["--clean"]),
            ),
        ] {
            let case = format!("{case} {index}");
            assert_survives(&case, &written);
            let stderr = stderr_of(&result);
            assert_eq!(result.status.code(), Some(1), "{case}: {stderr}");
            let prefix = format!(
                "sphinx-ultra does not remove '{}': it holds ",
                dir.display()
            );
            assert!(
                found.iter().any(|name| {
                    let path = dir.join(name.split('/').collect::<PathBuf>());
                    stderr.contains(&format!("{prefix}'{}'", path.display()))
                }),
                "{case}: {stderr}"
            );
            assert!(stderr.contains("Nothing was removed"), "{case}: {stderr}");
        }
        assert!(!dir.join("index.html").exists(), "{index}");
    }
}

/// A build without `--clean` into a directory of documents puts its marks
/// beside them, as Sphinx's does; `--clean` still keeps the documents. The
/// suffixes are the project's own.
#[test]
fn build_clean_refuses_the_documents_a_build_was_written_beside() {
    for (test, conf, document) in [
        ("clean-two-steps", "project = 'P'\n", "a.rst"),
        ("clean-two-steps-txt", "source_suffix = '.txt'\n", "a.txt"),
    ] {
        let root = out_dir(test);
        let docs = root.join("docs");
        let guide = docs.join("guide");
        let index = document.replace('a', "index");
        let kept = write_tree(
            &docs,
            &[
                ("conf.py", conf),
                (&index, "Title\n=====\n\n.. toctree::\n\n   guide/a\n"),
                (&format!("guide/{document}"), "A\n=\n"),
            ],
        );
        for (step, extra, status) in [
            ("first", &["--clean"][..], 1),
            ("second", &[], 0),
            ("third", &["--clean"], 1),
            ("fourth", &["--clean"], 1),
        ] {
            let case = format!("{test}, {step}");
            let result = build(&docs, &guide, extra);
            assert_survives(&case, &kept);
            let stderr = stderr_of(&result);
            assert_eq!(result.status.code(), Some(status), "{case}: {stderr}");
            assert_eq!(guide.join("index.html").exists(), step != "first", "{case}");
            if step == "third" {
                assert!(stderr.contains(document), "{case}: {stderr}");
                assert!(stderr.contains("The build did not run"), "{case}: {stderr}");
            }
        }
        // `clean` knows no project: it looks for `.rst` and `.md`.
        if document == "a.rst" {
            let result = clean(&guide);
            assert_survives(test, &kept);
            assert_holds_sources(test, &result, &guide, &["a.rst"]);
        }
    }
}

/// The refusal of a clean of `dir`, which a build wrote, for one of `found`
/// below it.
fn assert_holds_sources(case: &str, result: &Output, dir: &Path, found: &[&str]) {
    let stderr = stderr_of(result);
    assert_eq!(result.status.code(), Some(1), "{case}: {stderr}");
    let prefix = format!(
        "sphinx-ultra does not remove '{}': it holds ",
        dir.display()
    );
    assert!(
        found.iter().any(|name| {
            let path = dir.join(name.split('/').collect::<PathBuf>());
            stderr.contains(&format!("{prefix}'{}'", path.display()))
        }),
        "{case}: {stderr}"
    );
    assert!(stderr.contains("Nothing was removed"), "{case}: {stderr}");
    assert!(
        stderr.contains("A file that a build copied there itself"),
        "{case}: {stderr}"
    );
}

/// One rule for both commands, wherever the directory lies: a source file
/// outside the `_sources` and `_downloads` at its top keeps it. Names are
/// compared without regard to case, on every file system.
#[test]
fn clean_refuses_a_marked_directory_that_holds_a_source_file() {
    let root = out_dir("clean-source-files");
    write_tree(
        &root,
        &[
            ("docs/conf.py", "source_suffix = ['.txt', '.Inc']\n"),
            ("docs/index.txt", "Title\n=====\n"),
        ],
    );
    // The file, and whether `clean` and `build --clean` refuse it.
    for (index, (name, by_clean, by_build)) in [
        ("a.rst", true, true),
        ("sub/a.RST", true, true),
        ("_static/README.rst", true, true),
        ("html/_downloads/1/a.rst", true, true),
        ("notes.md", true, false),
        ("sub/Conf.py", true, true),
        (".GIT/HEAD", true, true),
        ("sub/a.txt", false, true),
        ("sub/a.INC", false, true),
        ("_downloads/1/a.rst", false, false),
        ("_sources/a.md", false, false),
        ("sub/a.rst.txt.html", false, false),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = root.join(format!("out-{index}"));
        let entry = name.strip_suffix("/HEAD").unwrap_or(name);
        for (command, refused) in [("clean", by_clean), ("build --clean", by_build)] {
            let case = format!("{command}, {name}");
            let written = write_tree(&dir, &[(".buildinfo", "mark\n"), (name, "text\n")]);
            let result = match command {
                "clean" => clean(&dir),
                _ => build(&root.join("docs"), &dir, &["--clean"]),
            };
            if refused {
                assert_survives(&case, &written);
                assert_holds_sources(&case, &result, &dir, &[entry]);
            } else {
                let stderr = stderr_of(&result);
                assert_eq!(result.status.code(), Some(0), "{case}: {stderr}");
                assert!(!written[1].0.exists(), "{case}");
            }
        }
    }
}

/// The document a build was written beside, with the output directory given
/// through a link. Symbolic links need a privilege on Windows.
#[cfg(unix)]
#[test]
fn clean_refuses_documents_under_another_name_of_the_directory() {
    let root = out_dir("clean-other-name");
    let kept = write_tree(
        &root.join("docs"),
        &[
            ("conf.py", ""),
            ("index.rst", "Title\n=====\n"),
            ("guide/a.rst", "A\n=\n"),
        ],
    );
    let link = root.join("link");
    std::os::unix::fs::symlink(root.join("docs"), &link).unwrap();
    let guide = link.join("guide");
    let first = build(&root.join("docs"), &guide, &[]);
    assert_eq!(first.status.code(), Some(0), "{}", stderr_of(&first));
    for case in ["clean", "build --clean"] {
        let result = match case {
            "clean" => clean(&guide),
            _ => build(&root.join("docs"), &guide, &["--clean"]),
        };
        assert_survives(case, &kept);
        assert_holds_sources(case, &result, &guide, &["a.rst"]);
    }
}

/// The layouts a build writes stay cleanable: inside the sources and
/// outside, without source copies, and with an `.rst` file as a download.
/// A make-mode directory of Sphinx's has no mark at its top; its `html` has.
#[test]
fn clean_removes_the_usual_layouts() {
    for (index, conf) in ["", "html_copy_source = False\n"].into_iter().enumerate() {
        let root = out_dir(&format!("clean-layouts-{index}"));
        let docs = root.join("docs");
        let kept = write_tree(
            &docs,
            &[
                ("conf.py", conf),
                ("index.rst", "Title\n=====\n\n:download:`files/a.rst`\n"),
                ("files/a.rst", ":orphan:\n\nA\n=\n"),
            ],
        );
        for out in [
            docs.join("_build"),
            // One the native discovery does not leave out.
            docs.join("site"),
            root.join("out"),
            root.join("make").join("html"),
        ] {
            let case = format!("{conf:?} {}", out.display());
            for run in 0..3 {
                let result = build(&docs, &out, &["--clean"]);
                let stderr = stderr_of(&result);
                assert_eq!(result.status.code(), Some(0), "{case}, {run}: {stderr}");
                assert!(!out.join("stale.html").exists(), "{case}, {run}");
                assert!(out.join("files").join("a.html").is_file(), "{case}, {run}");
                assert!(out.join("_downloads").is_dir(), "{case}, {run}");
                // No document was read from the output it removed.
                assert!(!out.join("site").exists(), "{case}, {run}");
                std::fs::write(out.join("stale.html"), "").unwrap();
            }
            if out.ends_with("html") {
                let make = out.parent().unwrap();
                write_tree(make, &[("doctrees/environment.pickle", "")]);
                assert_no_build_output(&case, &clean(make), make);
                assert!(out.join("index.html").is_file(), "{case}");
            }
            let result = clean(&out);
            assert_eq!(
                result.status.code(),
                Some(0),
                "{case}: {}",
                stderr_of(&result)
            );
            assert!(!out.exists(), "{case}");
            assert_survives(&case, &kept);
        }
    }
}

/// What stops a build before it writes stops it before it removes: the
/// output of the last good build stays, byte for byte.
#[test]
fn build_clean_removes_nothing_when_the_build_cannot_start() {
    let root = out_dir("clean-cannot-start");
    let docs = root.join("docs");
    write_tree(
        &docs,
        &[
            ("conf.py", ""),
            ("index.rst", "Title\n=====\n"),
            ("notes.md", "# Notes\n"),
        ],
    );
    let out = root.join("out");
    let good = build(&docs, &out, &[]);
    assert_eq!(good.status.code(), Some(0), "{}", stderr_of(&good));
    let before = output_files(&out);
    for (conf, status, error) in [
        (
            "source_suffix = {'.rst': 'restructuredtext', '.md': 'markdown'}\n",
            1,
            "reads only reStructuredText documents",
        ),
        ("source_suffix = 3\n", 1, "source_suffix"),
        ("html_theme = ''\n", 2, "Theme error!"),
        ("template_bridge = 'x.Y'\n", 1, "template_bridge"),
        (
            "html_sourcelink_suffix = '/../x'\n",
            1,
            "html_sourcelink_suffix",
        ),
        ("html_math_renderer = 'nosuch'\n", 1, "nosuch"),
        ("exclude_patterns = 3\n", 2, "TypeError"),
        ("exclude_patterns = ['[b-a]']\n", 2, "bad character range"),
        ("templates_path = 3\n", 2, "TypeError"),
        (
            "extensions = ['sphinx.ext.intersphinx']\n\
             intersphinx_mapping = {'a': ('https://example.invalid/', ())}\n",
            1,
            "intersphinx_mapping",
        ),
    ] {
        std::fs::write(docs.join("conf.py"), conf).unwrap();
        let result = build(&docs, &out, &["--clean"]);
        let stderr = stderr_of(&result);
        assert!(output_files(&out) == before, "{conf}: {stderr}");
        assert_eq!(result.status.code(), Some(status), "{conf}: {stderr}");
        assert!(stderr.contains(error), "{conf}: {stderr}");
    }
}

/// What a build of a project itself copies is no reason to keep its output:
/// a `conf.py` offered as a download, and the source copies, in an output
/// directory inside the sources too.
#[test]
fn clean_removes_a_build_that_offers_a_conf_py_as_a_download() {
    let root = out_dir("clean-download");
    let docs = root.join("docs");
    let kept = write_tree(
        &docs,
        &[
            ("conf.py", "html_sourcelink_suffix = ''\n"),
            (
                "index.rst",
                "Title\n=====\n\n:download:`examples/conf.py`\n",
            ),
            ("examples/conf.py", "project = 'Example'\n"),
        ],
    );
    let out = docs.join("_build");
    for extra in [&[][..], &["--clean"]] {
        let result = build(&docs, &out, extra);
        assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
        assert!(out.join("_sources").join("index.rst").is_file());
        let downloads = std::fs::read_dir(out.join("_downloads")).unwrap();
        let copied = downloads
            .map(|entry| entry.unwrap().path().join("conf.py"))
            .filter(|path| path.is_file())
            .count();
        assert_eq!(copied, 1);
        std::fs::write(out.join("stale.html"), "").unwrap();
    }
    let result = build(&docs, &out, &["--clean"]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert!(!out.join("stale.html").exists());
    let result = clean(&out);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert!(!out.exists());
    assert_survives("the sources", &kept);
}

/// A link in the output directory is an entry, not a directory to enter:
/// what it points to neither keeps the directory nor is removed with it.
/// Symbolic links need a privilege on Windows.
#[cfg(unix)]
#[test]
fn clean_does_not_follow_a_link_to_a_project() {
    let root = out_dir("clean-linked-project");
    let kept = write_tree(
        &root.join("other"),
        &[("conf.py", "project = 'P'\n"), (".git/HEAD", "ref\n")],
    );
    let out = root.join("out");
    write_tree(&out, &[(".buildinfo", "")]);
    std::os::unix::fs::symlink(root.join("other"), out.join("link")).unwrap();
    std::os::unix::fs::symlink(&out, out.join("itself")).unwrap();
    let result = clean(&out);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert!(!out.exists());
    assert_survives("the link's target", &kept);
}

/// `--clean` with a `--source` that does not exist removes nothing: the
/// output of the last good build stays.
#[test]
fn build_clean_looks_for_the_source_directory_before_it_removes() {
    let root = out_dir("clean-missing-source");
    write_tree(
        &root,
        &[("docs/conf.py", ""), ("docs/index.rst", "Title\n=====\n")],
    );
    let out = root.join("out");
    let good = build(&root.join("docs"), &out, &[]);
    assert_eq!(good.status.code(), Some(0), "{}", stderr_of(&good));
    let before = output_files(&out);
    let file = root.join("docs").join("index.rst");
    for source in [root.join("docz"), file] {
        let result = build(&source, &out, &["--clean"]);
        assert!(output_files(&out) == before, "{}", source.display());
        let stderr = stderr_of(&result);
        assert_eq!(result.status.code(), Some(2), "{stderr}");
        assert!(stderr.contains("Cannot find source directory"), "{stderr}");
    }
}

/// A dropped statement that only reads `extensions` leaves the list known,
/// so a `-D` of an unknown name is Sphinx's record, which `-W` counts; one
/// that may change it does not (`final2/fix-cli/p6/ext_green.out`).
#[test]
fn an_override_after_a_statement_that_reads_extensions_is_a_record() {
    let record = "WARNING: unknown config value 'nosuch' in override, ignoring\n";
    for (index, (statement, status)) in [
        ("for e in extensions: pass\n", 1),
        ("for e in extensions:\n    print(e)\n", 1),
        ("def setup(app):\n    print(app.extensions)\n", 1),
        ("extensions.append('sphinx.ext.ifconfig')\n", 0),
        ("for e in names: extensions.append(e)\n", 0),
        ("for e in extensions: extensions.append(e)\n", 0),
        (
            "def setup(app):\n    app.extensions, extensions[0] = x\n",
            0,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let test = format!("extensions-read-{index}");
        let conf = format!("extensions = ['sphinx.ext.todo']\n{statement}");
        let src = temp_source(
            &test,
            &[("conf.py", &conf), ("index.rst", "Title\n=====\n")],
        );
        let (result, written) = warning_stream(&src, &out_dir(&test), &["-W", "-D", "nosuch=1"]);
        assert_eq!(result.status.code(), Some(status), "{statement}");
        let expected = if status == 1 { record } else { "" };
        assert_eq!(written, expected, "{statement}");
        let noticed = stderr_of(&result).contains("NOTICE: -D nosuch: ");
        assert_eq!(noticed, status == 0, "{statement}");
    }
}

/// A table of 5,000 cells is written whole, each cell once and in order.
// Sphinx 9.1.0: `final2/fix-gates/g11/probe.out`; `g11/check_formula.py` holds the text built
// here to its page.
#[test]
fn a_table_of_five_thousand_cells_is_written_whole() {
    let test = "wide-table";
    let mut source = "T\n=\n\n.. list-table::\n\n".to_string();
    let mut expected = "<table class=\"docutils align-default\">\n<tbody>\n".to_string();
    for row in 0..100 {
        let parity = if row % 2 == 0 { "odd" } else { "even" };
        expected.push_str(&format!("<tr class=\"row-{parity}\">"));
        for column in 0..50 {
            let bullet = if column == 0 { "* -" } else { "  -" };
            source.push_str(&format!("   {bullet} r{row}c{column}\n"));
            expected.push_str(&format!("<td><p>r{row}c{column}</p></td>\n"));
        }
        expected.push_str("</tr>\n");
    }
    expected.push_str("</tbody>\n</table>");

    let src = temp_source(test, &[("index.rst", &source)]);
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(stream, "");
    let page = std::fs::read_to_string(out.join("index.html")).unwrap();
    let start = page.find("<table").unwrap();
    let end = page.rfind("</table>").unwrap() + "</table>".len();
    // Not assert_eq!: the two texts have 116,214 characters.
    assert!(page[start..end] == expected, "the table differs");
}

/// Markup characters in titles and in a document's first paragraph: the
/// search index holds the titles as text, unescaped, and none of the
/// paragraph's punctuation; the summary under a search result is cut in the
/// browser from the page, which holds the paragraph escaped, as the search
/// page holds the titles of its sidebar.
// Sphinx 9.1.0: `final2/fix-gates/g11/probe.out`.
#[test]
fn the_search_index_and_the_pages_hold_markup_characters_as_sphinx_does() {
    let test = "search-markup";
    let src = temp_source(
        test,
        &[
            (
                "index.rst",
                "Fish & <b>chips</b> \"now\" it's\n==============================\n\n\
                 A <script>alert(\"x\")</script> & 'summary' of ``a<b && c>d``.\n\n\
                 .. toctree::\n\n   sub\n",
            ),
            (
                "sub.rst",
                "Sub <i> & \"q\"\n=============\n\nText &amp; more <em>.\n\n\
                 Part 1 < 2 & '3'\n----------------\n\nEnd.\n",
            ),
        ],
    );
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(stream, "");

    let read = |name: &str| std::fs::read_to_string(out.join(name)).unwrap();
    let index = read("searchindex.js");
    let titles = r#"Search.setIndex({"alltitles":{"Fish & <b>chips</b> \u201cnow\u201d it\u2019s":[[0,null]],"Part 1 < 2 & \u20183\u2019":[[1,"part-1-2-3"]],"Sub <i> & \u201cq\u201d":[[1,null]]},"docnames":["#;
    assert!(index.starts_with(titles), "{index}");
    let terms = r#""terms":{"A":0,"alert":0,"amp":1,"c":0,"d":0,"em":1,"end":1,"part":0,"q":0,"script":0,"sub":0,"summari":0,"text":1,"x":0},"titles":["Fish & <b>chips</b> \u201cnow\u201d it\u2019s","Sub <i> & \u201cq\u201d"],"titleterms":{"b":0,"chip":0,"fish":0,"now":0,"part":1,"q":1,"s":0,"sub":1}})"#;
    assert!(index.ends_with(terms), "{index}");

    for (name, parts) in [
        (
            "index.html",
            [
                "<title>Fish &amp; &lt;b&gt;chips&lt;/b&gt; “now” it’s &#8212; Temp  documentation</title>",
                "\n<p>A &lt;script&gt;alert(“x”)&lt;/script&gt; &amp; ‘summary’ of <code class=\"docutils literal notranslate\"><span class=\"pre\">a&lt;b</span> <span class=\"pre\">&amp;&amp;</span> <span class=\"pre\">c&gt;d</span></code>.</p>\n",
            ],
        ),
        (
            "sub.html",
            [
                "<title>Sub &lt;i&gt; &amp; “q” &#8212; Temp  documentation</title>",
                "\n<p>Text &amp;amp; more &lt;em&gt;.</p>\n",
            ],
        ),
        (
            "search.html",
            [
                "<title>Search &#8212; Temp  documentation</title>",
                "\n<li class=\"toctree-l1\"><a class=\"reference internal\" href=\"sub.html\">Sub &lt;i&gt; &amp; “q”</a></li>\n",
            ],
        ),
    ] {
        let page = read(name);
        for part in parts {
            assert!(page.contains(part), "{name}: {part}\n{page}");
        }
    }
}

// ---------------------------------------------------------------------------
// Read-side faults found beside Sphinx 9.1.0 while the document pages were
// built (doctree format 6). Every pinned stream and every pinned page byte
// below is Sphinx 9.1.0's own for the same project (`-q -w`, cwd = the source
// directory).
// ---------------------------------------------------------------------------

/// A toctree entry's explicit title ends at the last `<` of the entry
/// (`explicit_title_re`, `sphinx/util/nodes.py:35`), so a title may hold
/// `<…>` itself: the document is in the toctree, has its relation links and
/// no record, and the title's words are in the search index. A title that is
/// only white space keeps its first character; the separator before `<` is
/// what Python's `\s` matches (`\x1f` here).
#[test]
fn a_toctree_entry_title_may_hold_angle_brackets() {
    let test = "read6-toctree-entry-split";
    let page = |title: &str| format!("{title}\n=\n\ntext\n");
    let src = temp_source(
        test,
        &[
            (
                "index.rst",
                "T\n=\n\n.. toctree::\n\n   My <b> <a>\n   Ext & <x> <https://e.org/>\n   \
                 Vec<T> <c>\n     <d>\n   U\u{1f}<e>\n",
            ),
            ("a.rst", &page("A")),
            ("c.rst", &page("C")),
            ("d.rst", &page("D")),
            ("e.rst", &page("E")),
        ],
    );
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &["-W"]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(stream, "");

    let read = |name: &str| std::fs::read_to_string(out.join(name)).unwrap();
    let index = read("index.html");
    let wrapper = "<div class=\"toctree-wrapper compound\">\n<ul>\n\
         <li class=\"toctree-l1\"><a class=\"reference internal\" href=\"a.html\">My &lt;b&gt;</a></li>\n\
         <li class=\"toctree-l1\"><a class=\"reference external\" href=\"https://e.org/\">Ext &amp; &lt;x&gt;</a></li>\n\
         <li class=\"toctree-l1\"><a class=\"reference internal\" href=\"c.html\">Vec&lt;T&gt;</a></li>\n\
         <li class=\"toctree-l1\"><a class=\"reference internal\" href=\"d.html\"> </a></li>\n\
         <li class=\"toctree-l1\"><a class=\"reference internal\" href=\"e.html\">U</a></li>\n\
         </ul>\n</div>";
    assert!(index.contains(wrapper), "{index}");
    let a = read("a.html");
    for link in [
        "    <link rel=\"next\" title=\"C\" href=\"c.html\" />\n",
        "    <link rel=\"prev\" title=\"T\" href=\"index.html\" />\n",
    ] {
        assert!(a.contains(link), "{link}\n{a}");
    }
    let terms = r#""terms":{"My":4,"b":4,"ext":4,"text":[0,1,2,3],"u":4,"vec":4,"x":4},"#;
    let search = read("searchindex.js");
    assert!(search.contains(terms), "{search}");
}

/// The id of a labelled equation is its target's until `PropagateTargets`
/// hands it on (`MathDirective.add_target`,
/// `sphinx/directives/patches.py:177-200`). A label or an `.. index::`
/// before the equation therefore lands on the equation's block (`tgt`,
/// `index-0`: their anchors are on the page and `:ref:` resolves). In a
/// version change and in a `py` field the transform passes over the target,
/// so the target keeps the id and the equation has a number and no link. In
/// a substitution definition the target is docutils' ERROR, and the block
/// stays where the definition stood.
#[test]
fn a_labelled_equation_takes_its_id_from_its_target() {
    let test = "read6-equation-target";
    let index = "M\n=\n\n.. _tgt:\n\n.. math:: x\n   :label: e\n\n:ref:`t <tgt>`\n\n\
                 .. index:: foo\n\n.. math:: y\n   :label: f\n\n\
                 .. versionadded:: 1\n   a\n\n   .. math:: z\n      :label: g\n\n\
                 .. py:function:: f()\n\n   :returns: a\n\n             .. math:: w\n                :label: h\n\n\
                 .. |m| math:: v\n   :label: i\n\n|m|\n";
    let src = temp_source(test, &[("index.rst", index)]);
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(
        stream,
        "<SRCDIR>/index.rst:29: ERROR: Targets (names and identifiers) are not supported in a \
         substitution definition.\n\n.. |m| math:: v\n   :label: i [docutils]\n\
         <SRCDIR>/index.rst:32: ERROR: Undefined substitution referenced: \"m\". [docutils]\n"
    );

    let page = std::fs::read_to_string(out.join("index.html")).unwrap();
    let body = r##"<h1>M<a class="headerlink" href="#m" title="Link to this heading">¶</a></h1>
<div class="math notranslate nohighlight" id="equation-e">
<span id="tgt"></span><span class="eqno">(1)<a class="headerlink" href="#equation-e" title="Link to this equation">¶</a></span>\[x\]</div>
<p><a class="reference internal" href="#tgt"><span class="std std-ref">t</span></a></p>
<div class="math notranslate nohighlight" id="equation-f">
<span id="index-0"></span><span class="eqno">(2)<a class="headerlink" href="#equation-f" title="Link to this equation">¶</a></span>\[y\]</div>
<div class="versionadded">
<p><span class="versionmodified added">Added in version 1: </span>a</p>
<span class="target" id="equation-g"></span><div class="math notranslate nohighlight">
<span class="eqno">(3)</span>\[z\]</div>
</div>
<dl class="py function">
<dt class="sig sig-object py" id="f">
<span class="sig-name descname"><span class="pre">f</span></span><span class="sig-paren">(</span><span class="sig-paren">)</span><a class="headerlink" href="#f" title="Link to this definition">¶</a></dt>
<dd><dl class="field-list simple">
<dt class="field-odd">Returns<span class="colon">:</span></dt>
<dd class="field-odd"><p><p>a</p>
<span class="target" id="equation-h"></span><div class="math notranslate nohighlight">
<span class="eqno">(4)</span>\[w\]</div>
</p>
</dd>
</dl>
</dd></dl>

<div class="math notranslate nohighlight">
<span class="eqno">(5)</span>\[v\]</div>
<p><a href="#id1"><span class="problematic" id="id2">|m|</span></a></p>
</section>
"##;
    assert!(page.contains(body), "{page}");
    let genindex = std::fs::read_to_string(out.join("genindex.html")).unwrap();
    let entry = "      <li><a href=\"index.html#index-0\">foo</a>\n";
    assert!(genindex.contains(entry), "{genindex}");
}

/// Under `numfig` the HTML writer reads the first id of a numbered equation
/// (`get_node_equation_number`, `sphinx/util/math.py:21`), and an equation
/// whose target kept the id has none: Sphinx 9.1.0 ends the build with
/// `IndexError: list index out of range` and exit status 2, after the
/// records of the read, and writes no page. `math_number_all` labels an
/// equation the same way.
///
/// The last line of each report is this crate's own (Sphinx prints its
/// traceback there). It names the line docutils gives the equation, in a
/// Python field too.
#[test]
fn a_numbered_equation_without_an_id_ends_a_numfig_build() {
    let substitution_records = "<SRCDIR>/index.rst:4: ERROR: Targets (names and identifiers) \
         are not supported in a substitution definition.\n\n.. |m| math:: x\n   :label: e \
         [docutils]\n<SRCDIR>/index.rst:7: ERROR: Undefined substitution referenced: \"m\". \
         [docutils]\n";
    for (row, conf, index, records, line) in [
        (
            "versionadded",
            "",
            "M\n=\n\n.. versionadded:: 1\n   a\n\n   .. math:: x\n      :label: e\n",
            "",
            7,
        ),
        (
            "returns",
            "",
            "M\n=\n\n.. py:function:: f()\n\n   :returns: a\n\n             .. math:: x\n                :label: e\n",
            "",
            8,
        ),
        (
            "substitution",
            "",
            "M\n=\n\n.. |m| math:: x\n   :label: e\n\n|m|\n",
            substitution_records,
            4,
        ),
        (
            "number-all",
            "math_number_all = True\n",
            "M\n=\n\n.. versionadded:: 1\n   a\n\n   .. math:: x\n",
            "",
            7,
        ),
    ] {
        let conf = format!("project = 'Temp'\nnumfig = True\n{conf}");
        let stream = crash_stream(
            &format!("read6-equation-numfig-{row}"),
            &[("conf.py", conf.as_str()), ("index.rst", index)],
            &[],
            &[],
        );
        let location = format!("<SRCDIR>/index.rst:{line}");
        let report = crash_report(
            None,
            "IndexError: list index out of range",
            Some(location.as_str()),
        );
        assert_eq!(stream, format!("{records}{report}"), "{row}");
    }
}

/// The toctree option `:class:` puts its classes on the wrapper `div`, after
/// `toctree-wrapper` (`sphinx/directives/other.py:79-81`): with a name and a
/// caption, on a hidden toctree, each class made an id (`Two_Words` is
/// `two-words`), and one given twice written once.
#[test]
fn a_toctree_class_option_is_on_the_wrapper() {
    let test = "read6-toctree-class";
    let src = temp_source(
        test,
        &[
            (
                "index.rst",
                "T\n=\n\n.. toctree::\n   :class: k  Two_Words\n   :name: nm\n   :caption: Cap\n\n   a\n\n\
                 .. toctree::\n   :class: toctree-wrapper side side\n   :hidden:\n\n   b\n",
            ),
            ("a.rst", "A\n=\n\ntext\n"),
            ("b.rst", "B\n=\n\ntext\n"),
        ],
    );
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(stream, "");
    let page = std::fs::read_to_string(out.join("index.html")).unwrap();
    let wrappers = "<div class=\"toctree-wrapper k two-words compound\" id=\"nm\">\n\
         <p class=\"caption\" role=\"heading\"><span class=\"caption-text\">Cap</span></p>\n\
         <ul>\n\
         <li class=\"toctree-l1\"><a class=\"reference internal\" href=\"a.html\">A</a></li>\n\
         </ul>\n</div>\n\
         <div class=\"toctree-wrapper side compound\">\n</div>\n";
    assert!(page.contains(wrappers), "{page}");
}

/// A role with a trailing `_` or `__` is docutils' `Mismatch` WARNING,
/// whichever side of the text the role stands on and whatever the role is
/// (`Inliner.interpreted_or_phrase_ref`, `docutils/parsers/rst/states.py`):
/// the construct is a `problematic`, the role never runs (no download is
/// copied, no label is looked up, an unknown role is not reported), and the
/// words of the construct are in the search index. A role on both sides is
/// the `Multiple roles` WARNING, the suffix included.
#[test]
fn a_role_with_a_reference_suffix_is_a_mismatch() {
    let test = "read6-role-mismatch";
    let src = temp_source(
        test,
        &[
            (
                "index.rst",
                "T\n=\n\n:download:`f.txt`_\n\nA :emphasis:`x`_ and `y`:strong:__ here.\n\n\
                 * :py:func:`f`_ and :ref:`nolabel`_\n* :nope:`z`_\n\n\
                 Both :emphasis:`a`:strong:_ end.\n\nKept `ref`_ and :emphasis:`plain`.\n\n\
                 .. _ref: https://e.org/\n",
            ),
            ("f.txt", "x"),
        ],
    );
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    let prefix =
        "WARNING: Mismatch: both interpreted text role prefix and reference suffix. [docutils]\n";
    let suffix =
        "WARNING: Mismatch: both interpreted text role suffix and reference suffix. [docutils]\n";
    assert_eq!(
        stream,
        format!(
            "<SRCDIR>/index.rst:4: {prefix}<SRCDIR>/index.rst:6: {prefix}<SRCDIR>/index.rst:6: \
             {suffix}<SRCDIR>/index.rst:8: {prefix}<SRCDIR>/index.rst:8: {prefix}\
             <SRCDIR>/index.rst:9: {prefix}<SRCDIR>/index.rst:11: WARNING: Multiple roles in \
             interpreted text (both prefix and suffix present; only one allowed). [docutils]\n"
        )
    );

    let page = std::fs::read_to_string(out.join("index.html")).unwrap();
    let body = r##"<h1>T<a class="headerlink" href="#t" title="Link to this heading">¶</a></h1>
<p><a href="#id1"><span class="problematic" id="id2">:download:`f.txt`_</span></a></p>
<p>A <a href="#id3"><span class="problematic" id="id4">:emphasis:`x`_</span></a> and <a href="#id5"><span class="problematic" id="id6">`y`:strong:__</span></a> here.</p>
<ul class="simple">
<li><p><a href="#id7"><span class="problematic" id="id8">:py:func:`f`_</span></a> and <a href="#id9"><span class="problematic" id="id10">:ref:`nolabel`_</span></a></p></li>
<li><p><a href="#id11"><span class="problematic" id="id12">:nope:`z`_</span></a></p></li>
</ul>
<p>Both <a href="#id13"><span class="problematic" id="id14">:emphasis:`a`:strong:_</span></a> end.</p>
<p>Kept <a class="reference external" href="https://e.org/">ref</a> and <em>plain</em>.</p>
</section>
"##;
    assert!(page.contains(body), "{page}");
    assert!(
        !out.join("_downloads").exists(),
        "no role ran, so no file is copied"
    );
    let terms = r#""terms":{"A":0,"Both":0,"_":0,"__":0,"download":0,"emphasi":0,"end":0,"f":0,"func":0,"kept":0,"nolabel":0,"nope":0,"plain":0,"py":0,"ref":0,"strong":0,"txt":0,"x":0,"y":0,"z":0},"#;
    let search = std::fs::read_to_string(out.join("searchindex.js")).unwrap();
    assert!(search.contains(terms), "{search}");
}

/// docutils locates a directive's messages at the line its state machine
/// counts, and the machine of a grid- or simple-table cell counts one high
/// (`build_table_row` starts it at `tableline + offset`,
/// `docutils/parsers/rst/states.py`), two high in a table in a table: an
/// unknown directive, a directive's option error and its missing content
/// are each reported one line below the directive there, in the stream and
/// in the page's system messages (`keep_warnings`), and at the directive's
/// own line outside a table.
#[test]
fn a_directive_message_in_a_table_cell_is_one_line_down() {
    let test = "read6-directive-line-in-cell";
    let index = "T\n=\n\n\
                 +--------------------+---------------+\n\
                 | para               | .. note::     |\n\
                 |                    |    :bogus: 1  |\n\
                 | .. nodir::         |               |\n\
                 +--------------------+---------------+\n\
                 | +----------------+ | para          |\n\
                 | | .. nested::    | |               |\n\
                 | +----------------+ | .. note::     |\n\
                 +--------------------+---------------+\n\
                 \n\
                 ============  ==\n\
                 a             b\n\
                 .. simple::   c\n\
                 ============  ==\n\
                 \n\
                 .. top::\n";
    let src = temp_source(
        test,
        &[
            ("conf.py", "project = 'Temp'\nkeep_warnings = True\n"),
            ("index.rst", index),
        ],
    );
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(
        stream,
        "<SRCDIR>/index.rst:8: ERROR: Unknown directive type \"nodir\".\n\n.. nodir:: [docutils]\n\
         <SRCDIR>/index.rst:6: ERROR: Error in \"note\" directive:\nunknown option: \"bogus\".\n\n\
         .. note::\n   :bogus: 1 [docutils]\n\
         <SRCDIR>/index.rst:12: ERROR: Unknown directive type \"nested\".\n\n.. nested:: [docutils]\n\
         <SRCDIR>/index.rst:12: ERROR: Content block expected for the \"note\" directive; none \
         found. [docutils]\n\
         <SRCDIR>/index.rst:17: ERROR: Unknown directive type \"simple\".\n\n.. simple:: [docutils]\n\
         <SRCDIR>/index.rst:19: ERROR: Unknown directive type \"top\".\n\n.. top:: [docutils]\n"
    );

    // The end of each system message's title on the page, after the source
    // path (which the page spells as the platform does).
    let page = std::fs::read_to_string(out.join("index.html")).unwrap();
    let located: Vec<&str> = page
        .lines()
        .filter(|line| {
            line.starts_with("<p class=\"system-message-title\">System Message: ERROR/3 (")
        })
        .filter_map(|line| line.rsplit("index.rst</span>, ").next())
        .collect();
    let expected = [8, 6, 12, 12, 17, 19].map(|line| format!("line {line})</p>"));
    assert_eq!(located, expected, "{page}");
}

/// The bytes of an image no reader knows, in a cell of a csv table: the two
/// records of the writer and the message in the page are located on the
/// line of the cell, as docutils counts it, not of the document.
//
// oracle (Sphinx 9.1.0): the `-w` stream and the page of the same project.
#[test]
fn an_image_in_a_csv_cell_is_located_in_the_cell() {
    let test = "t25cr-csv-image";
    let src = temp_source(
        test,
        &[
            ("conf.py", "project = 'P'\n"),
            (
                "index.rst",
                "T\n=\n\n.. csv-table:: Cap\n   :header: \"h1\", \"h2\"\n\n   \"e\", \".. image:: bad.png\n      :scale: 50\"\n",
            ),
            ("bad.png", "x"),
        ],
    );
    let out = out_dir(test);
    let (result, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    assert_eq!(stream, CSV_IMAGE_RECORDS);
    let page = std::fs::read_to_string(out.join("index.html")).unwrap();
    let root = sphinx_ultra::utils::canonicalize_simplified(&src).unwrap();
    let place = format!("{}</span>, line 1)</p>", root.join("index.rst").display());
    assert!(page.contains(&place), "{place}\n{page}");
}

/// The writer's records of the image in a csv cell of `index.rst` in
/// [`an_image_in_a_csv_cell_is_located_in_the_cell`] and
/// [`a_page_written_from_the_cache_has_the_locations_of_the_first_build`].
const CSV_IMAGE_RECORDS: &str = "\
<SRCDIR>/index.rst:1: WARNING: Could not obtain image size. :scale: option is ignored.
<SRCDIR>/index.rst:1: WARNING: Cannot scale image!
  Could not get size from \"_images/bad.png\":
  Requires Python Imaging Library. [docutils]
";

/// A page written again because another document changed is written from the
/// doctree of the cache: `index` is not read again, as its read record is
/// not printed, and the writer's records have the locations of the first
/// build.
#[test]
fn a_page_written_from_the_cache_has_the_locations_of_the_first_build() {
    let test = "t25cr-warm";
    let src = temp_source(
        test,
        &[
            ("conf.py", "project = 'P'\n"),
            (
                "index.rst",
                "T\n=\n\nSee *this.\n\n.. csv-table:: Cap\n   :header: \"h1\", \"h2\"\n\n   \"e\", \".. image:: bad.png\n      :scale: 50\"\n\n.. toctree::\n\n   b\n",
            ),
            ("b.rst", "Before\n======\n\ntext\n"),
            ("bad.png", "x"),
        ],
    );
    let out = out_dir(test);
    let read_record = "<SRCDIR>/index.rst:4: WARNING: Inline emphasis start-string without \
                       end-string. [docutils]\n";
    let (cold, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(cold.status.code(), Some(0), "{}", stderr_of(&cold));
    assert_eq!(stream, format!("{read_record}{CSV_IMAGE_RECORDS}"));

    std::fs::write(src.join("b.rst"), "After it\n========\n\ntext\n").unwrap();
    let (warm, stream) = warning_stream(&src, &out, &[]);
    assert_eq!(warm.status.code(), Some(0), "{}", stderr_of(&warm));
    assert_eq!(stream, CSV_IMAGE_RECORDS);
    let page = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(page.contains("After it"), "{page}");
}

// ---------------------------------------------------------------------------
// Highlighted code: what the lexers log over a whole build, and the options
// they refuse. Every pinned stream, exit code and page byte below is Sphinx
// 9.1.0's own for the same project (`-q -w`, cwd = the source directory
// unless the test names another). This crate's own are the NOTICE lines, the
// last sentence of a crash report, and code without spans in a language it
// has no lexer for.
// ---------------------------------------------------------------------------

/// Sphinx's record about a language Pygments has no lexer for.
fn unknown_lexer(at: &str, language: &str) -> String {
    format!(
        "{at}: WARNING: Pygments lexer name '{language}' is not known [misc.highlighting_failure]\n"
    )
}

/// Sphinx's record about code its lexer has no rule for at `token`.
fn lexing_failure(at: &str, code: &str, language: &str, token: &str) -> String {
    format!(
        "{at}: WARNING: Lexing literal_block '{code}' as \"{language}\" resulted in an error at \
         token: '{token}'. Retrying in relaxed mode. [misc.highlighting_failure]\n"
    )
}

/// The highlighted blocks of a page: the language in the class of each, and
/// what stands in its `<pre>` behind Pygments' empty first span.
fn highlighted_blocks(page: &str) -> Vec<(&str, &str)> {
    let start = " notranslate\"><div class=\"highlight\"><pre><span></span>";
    page.split("<div class=\"highlight-")
        .skip(1)
        .map(|block| {
            let (language, code) = block.split_once(start).expect(block);
            let (code, _) = code.split_once("</pre></div>\n</div>\n").expect(block);
            (language, code)
        })
        .collect()
}

/// Sphinx renders the title of a page more than once: in its body, for its
/// head, for the relation links of its neighbours, for its local table of
/// contents, and for the sidebar of every page, `genindex` and `search`
/// included. Each render logs the records of the code in the title again. The
/// body gives them the line of the title, a body toctree its own line; all
/// other renders are located at `<partial node>`, without a line, in the
/// directory the build runs in.
#[test]
fn lexer_records_of_a_title_follow_every_render() {
    let titles = ".. role:: bad(code)\n   :language: nosuch\n\n\
                  .. role:: pyc(code)\n   :language: python\n\n\
                  B :bad:`z` and :pyc:`e = $`\n===========================\n\n\
                  Sub :pyc:`s = $`\n----------------\n\ntext\n";
    let title =
        |at: &str| unknown_lexer(at, "nosuch") + &lexing_failure(at, "e = $", "python", "$");
    let section = |at: &str| lexing_failure(at, "s = $", "python", "$");
    let toc = |at: &str| title(at) + &section(at);
    // A build of `src` that runs in `cwd`, a canonical path.
    let stream = |test: &str, src: &Path, cwd: &Path| {
        let out = out_dir(test);
        let log = out.with_extension("w");
        let _ = std::fs::remove_file(&log);
        let result = bin()
            .current_dir(cwd)
            .arg(src)
            .arg(&out)
            .args(["-q", "-w"])
            .arg(&log)
            .output()
            .expect("binary should run");
        assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
        srcdir_spelled(&std::fs::read(&log).unwrap(), src)
    };
    let canonical = |path: &Path| sphinx_ultra::utils::canonicalize_simplified(path).unwrap();

    let partial = "<SRCDIR>/<partial node>:";
    let b_body = title("<SRCDIR>/b.rst:8") + &section("<SRCDIR>/b.rst:11");
    let index_body = toc("<SRCDIR>/index.rst:7");
    // `a`: its link to the next page. `b`: its body, its title and its local
    // table of contents. `index`: its body.
    let without_a_sidebar_toctree = [
        title(partial),
        b_body.clone(),
        title(partial),
        toc(partial),
        index_body.clone(),
    ]
    .concat();
    // The same with a sidebar after each page, which opens the entry of the
    // page it stands on, then `genindex` and `search`.
    let with_a_sidebar_toctree = [
        title(partial),
        title(partial),
        b_body,
        title(partial),
        toc(partial),
        toc(partial),
        index_body,
        title(partial),
        title(partial),
        title(partial),
    ]
    .concat();
    for (test, conf, expected) in [
        ("t38c-titles-alabaster", "", &with_a_sidebar_toctree),
        (
            "t38c-titles-basic",
            "html_theme = 'basic'\n",
            &without_a_sidebar_toctree,
        ),
        (
            "t38c-titles-searchbox",
            "html_sidebars = {'**': ['searchbox.html']}\n",
            &without_a_sidebar_toctree,
        ),
    ] {
        let files = [
            ("conf.py", conf),
            ("index.rst", "Root\n====\n\n.. toctree::\n\n   a\n   b\n"),
            ("a.rst", "A\n=\n\ntext\n"),
            ("b.rst", titles),
        ];
        let src = temp_source(test, &files);
        assert_eq!(&stream(test, &src, &canonical(&src)), expected, "{test}");
    }

    // One document, built in its source directory and in another one.
    let test = "t38c-titles-alone";
    let src = temp_source(test, &[("conf.py", ""), ("index.rst", titles)]);
    let elsewhere = out_dir("t38c-titles-elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let elsewhere = canonical(&elsewhere);
    let there = format!("{}:", elsewhere.join("<partial node>").display());
    for (cwd, partial) in [(canonical(&src), partial), (elsewhere, there.as_str())] {
        let expected = [
            title("<SRCDIR>/index.rst:8"),
            section("<SRCDIR>/index.rst:11"),
            title(partial),
            toc(partial),
        ]
        .concat();
        assert_eq!(stream(test, &src, &cwd), expected, "{}", cwd.display());
    }
}

/// A value of `highlight_options` that Pygments refuses ends the build at the
/// first block of its language, after the record about that block if Sphinx
/// logs one. The page is not written and the environment is not saved: the
/// next build reads every document again, as the read's records show. A dict
/// that holds something else than dicts is the old form of the value, the
/// options of the default language, and no reason to stop.
#[test]
fn a_refused_lexer_option_ends_the_build() {
    let unclosed = |at: &str| {
        format!(
            "<SRCDIR>/{at}: WARNING: Inline emphasis start-string without end-string. [docutils]\n"
        )
    };
    let read = unclosed("index.rst:12") + &unclosed("z.rst:4");
    let python = "<SRCDIR>/index.rst:4";
    let text = "<SRCDIR>/index.rst:8";
    for (row, value, code, record, exception, at) in [
        (
            "stripnl",
            "{'python': {'stripnl': 'maybe'}}",
            "x = 1",
            String::new(),
            "pygments.util.OptionError: Invalid value 'maybe' for option stripnl; use 1/0, \
             yes/no, true/false, on/off",
            python,
        ),
        (
            "tabsize",
            "{'python': {'tabsize': 'x'}}",
            "x = 1",
            String::new(),
            "pygments.util.OptionError: Invalid value 'x' for option tabsize; you must give an \
             integer value",
            python,
        ),
        (
            "filter",
            "{'python': {'filters': ['nosuch']}}",
            "x = 1",
            String::new(),
            "pygments.util.ClassNotFound: filter 'nosuch' not found",
            python,
        ),
        (
            "text-filter",
            "{'text': {'filters': ['nosuch']}}",
            "x = 1",
            unknown_lexer(text, "text"),
            "pygments.util.ClassNotFound: filter 'nosuch' not found",
            text,
        ),
        (
            "raiseonerror",
            "{'python': {'filters': ['raiseonerror']}}",
            "x = $",
            lexing_failure(python, "x = $", "python", "$"),
            "pygments.filters.ErrorToken: $",
            python,
        ),
    ] {
        let test = format!("t38c-refused-{row}");
        let conf = format!("highlight_options = {value}\n");
        let index = format!(
            "T\n=\n\n.. code-block:: python\n\n   {code}\n\n.. code-block:: text\n\n   t\n\n\
             An *open one.\n\n.. toctree::\n\n   z\n"
        );
        let files = [
            ("conf.py", conf.as_str()),
            ("index.rst", &index),
            ("z.rst", "Z\n=\n\nAn *open one.\n"),
        ];
        let expected = format!("{read}{record}{}", crash_report(None, exception, Some(at)));
        let stream = resolve_crash_stream(&test, &files, &[], &[], &[]);
        assert_eq!(stream, expected, "{row}");

        // Again, over what the first build left.
        let out = std::env::temp_dir().join(format!("sphinx-ultra-e2e-{test}"));
        let src = std::env::temp_dir().join(format!("sphinx-ultra-e2e-{test}-src"));
        let (again, stream) = warning_stream(&src, &out, &[]);
        assert_eq!(again.status.code(), Some(2), "{row}");
        assert_eq!(stream, expected, "{row}, again");
        assert!(html_pages(&out).is_empty(), "{row}, again");
    }

    let stripped = "<span class=\"n\">x</span> <span class=\"o\">=</span> \
                    <span class=\"mi\">1</span>\n<span class=\"n\">y</span>\n";
    let kept = format!("  {stripped}");
    let ignored = "NOTICE: highlighting: sphinx-ultra ignores the lexer option 'python' of \
                   highlight_options['default']\n";
    for (row, value, default, notice) in [
        ("old-int", "{'python': 5}", kept.as_str(), ignored),
        ("old-bool", "{'stripall': True}", stripped, ""),
    ] {
        let test = format!("t38c-options-{row}");
        let conf = format!("highlight_options = {value}\n");
        let index = "T\n=\n\n.. code-block:: python\n\n     x = 1\n   y\n\nDefault::\n\n     \
                     x = 1\n   y\n";
        let src = temp_source(&test, &[("conf.py", &conf), ("index.rst", index)]);
        let out = out_dir(&test);
        let (result, stream) = warning_stream(&src, &out, &[]);
        assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
        assert_eq!(stream, "", "{row}");
        assert_eq!(stderr_of(&result), notice, "{row}");
        let page = std::fs::read_to_string(out.join("index.html")).unwrap();
        let expected = [("python", kept.as_str()), ("default", default)];
        assert_eq!(highlighted_blocks(&page), expected, "{row}");
    }
}

/// A project whose code is in languages this crate has no lexer for builds as
/// under Sphinx but for the colours: exit 0, under `-W` too, and an empty
/// stream. Each block is Sphinx's without its spans, a file without the blank
/// lines at its ends. stderr has one NOTICE per language, however many blocks
/// and pages use it, and none about `highlight_options`, which are not read
/// for these languages.
#[test]
fn a_project_of_unported_languages_builds_quietly() {
    let index = "T\n=\n\n\
                 .. code-block:: bash\n\n   echo \"$X\" <a> & 'b'\n\n\
                 .. code-block:: console\n\n   $ ls -l\n\n\
                 .. code-block:: json\n\n   {\"a\": 1}\n\n\
                 .. code-block:: yaml\n\n   a:\n     - 1\n\n\
                 .. code-block:: rst\n\n   *x*\n\n\
                 .. code-block:: ruby\n\n   puts 1\n\n\
                 .. literalinclude:: new.txt\n   :diff: old.txt\n\n\
                 .. toctree::\n\n   z\n";
    let z = "Z\n=\n\n\
             .. code-block:: php\n\n   echo 1;\n\n\
             .. literalinclude:: blank.sh\n   :language: bash\n\n\
             .. code-block:: json\n\n   []\n";
    let conf = "highlight_options = {'php': {'startinline': True}, 'bash': {'nosuchoption': 1}}\n";
    let test = "t38c-unported";
    let src = temp_source(
        test,
        &[
            ("conf.py", conf),
            ("index.rst", index),
            ("z.rst", z),
            ("new.txt", "n\n"),
            ("old.txt", "o\n"),
            ("blank.sh", "\n\nexit\n\n"),
        ],
    );
    let notices: String = [
        "bash", "console", "json", "yaml", "rst", "ruby", "udiff", "php",
    ]
    .map(|language| {
        format!(
            "NOTICE: highlighting: sphinx-ultra has no '{language}' lexer; code in that language \
             is not highlighted\n"
        )
    })
    .concat();
    let index_blocks = [
        ("bash", "echo \"$X\" &lt;a&gt; &amp; 'b'\n"),
        ("console", "$ ls -l\n"),
        ("json", "{\"a\": 1}\n"),
        ("yaml", "a:\n  - 1\n"),
        ("rst", "*x*\n"),
        ("ruby", "puts 1\n"),
        (
            "udiff",
            "--- <SRCDIR>/old.txt\n+++ <SRCDIR>/new.txt\n@@ -1 +1 @@\n-o\n+n\n",
        ),
    ];
    let z_blocks = [("php", "echo 1;\n"), ("bash", "exit\n"), ("json", "[]\n")];
    for (name, extra) in [(test, &[][..]), ("t38c-unported-w", &["-W"])] {
        let out = out_dir(name);
        let (result, stream) = warning_stream(&src, &out, extra);
        assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
        assert_eq!(stream, "", "{extra:?}");
        assert_eq!(stderr_of(&result), notices, "{extra:?}");
        // The diff names its files by their absolute paths.
        let page = |name: &str| srcdir_spelled(&std::fs::read(out.join(name)).unwrap(), &src);
        let blocks = page("index.html");
        assert_eq!(highlighted_blocks(&blocks), index_blocks, "{extra:?}");
        let blocks = page("z.html");
        assert_eq!(highlighted_blocks(&blocks), z_blocks, "{extra:?}");
    }
}

/// Both lexer records count for `-W`, and `suppress_warnings` silences both
/// by their type and by the type with its subtype; what it silences does not
/// count.
#[test]
fn highlighting_failures_can_be_suppressed() {
    let index = "T\n=\n\n.. code-block:: python\n\n   a = $\n\n.. code-block:: nosuch\n\n   b\n";
    let records = lexing_failure("<SRCDIR>/index.rst:4", "a = $", "python", "$")
        + &unknown_lexer("<SRCDIR>/index.rst:8", "nosuch");
    for (row, conf, under_w, stream) in [
        ("none", "", 1, records.as_str()),
        (
            "subtype",
            "suppress_warnings = ['misc.highlighting_failure']\n",
            0,
            "",
        ),
        ("type", "suppress_warnings = ['misc']\n", 0, ""),
    ] {
        let test = format!("t38c-suppressed-{row}");
        let src = temp_source(&test, &[("conf.py", conf), ("index.rst", index)]);
        for (extra, status) in [(&[][..], 0), (&["-W"], under_w)] {
            let (result, written) = warning_stream(&src, &out_dir(&test), extra);
            assert_eq!(written, stream, "{row} {extra:?}");
            assert_eq!(result.status.code(), Some(status), "{row} {extra:?}");
        }
    }
}

/// The lexer's records stand where the writer meets their blocks, among its
/// records about images, page after page. The read's records come first.
#[test]
fn lexer_records_keep_the_order_of_the_page() {
    let test = "t38c-order";
    let src = temp_source(
        test,
        &[
            ("conf.py", ""),
            (
                "index.rst",
                "T\n=\n\n.. image:: bad.png\n   :scale: 50\n\n.. code-block:: python\n\n   a = $\n\n\
                 .. code-block:: nosuch\n\n   b\n\n.. toctree::\n\n   z\n",
            ),
            (
                "z.rst",
                "Z\n=\n\n.. code-block:: c\n\n   int z = 3 @ 4;\n\n:undefined:`x`\n",
            ),
            ("bad.png", "x"),
        ],
    );
    let (result, stream) = warning_stream(&src, &out_dir(test), &[]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr_of(&result));
    let before = "\
<SRCDIR>/z.rst:8: ERROR: Unknown interpreted text role \"undefined\". [docutils]
<SRCDIR>/index.rst:4: WARNING: Could not obtain image size. :scale: option is ignored.
<SRCDIR>/index.rst:4: WARNING: Cannot scale image!
  Could not get size from \"_images/bad.png\":
  Requires Python Imaging Library. [docutils]
";
    let expected = [
        before.to_string(),
        lexing_failure("<SRCDIR>/index.rst:7", "a = $", "python", "$"),
        unknown_lexer("<SRCDIR>/index.rst:11", "nosuch"),
        lexing_failure("<SRCDIR>/z.rst:4", "int z = 3 @ 4;", "c", "@"),
    ];
    assert_eq!(stream, expected.concat());
}
