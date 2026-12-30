mod support {
    pub mod diagnostics;
    pub mod html_oracle;
    pub mod text_diff;
}

use flate2::write::ZlibEncoder;
use flate2::Compression;
use regex::Regex;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, LazyLock, Mutex};
use std::time::Duration;
use support::diagnostics::{run_bounded, run_bounded_with_timeout, ExitStatusKind, ProcessOutput};
use support::html_oracle::{
    apply_retention, aux_component_of, body_outside_highlighting, body_with_highlighted_text,
    bounded_assertion_message, build_report, case_key, compare_file, compare_trees,
    compare_warnings, compare_warnings_with_roots, diagnose_html, diagnose_inventory,
    diagnose_needs_json, diagnose_searchindex, diagnose_warnings, exit_code_diagnostic,
    group_first_divergences, is_document_page, load_fixture_suite, materialize_case_expected,
    materialize_case_inputs, page_component_of, parse_inventory, parse_keep, read_record,
    reference_crash_diagnostics, reference_crash_stream_matches, reference_html_regions,
    resolve_ultra_binary, status_name, walk_tree, warning_diagnostics_with_roots,
    write_logical_file, AuxComponent, CaseOutcome, CaseRecord, CaseResult, CaseStatus, Diagnostic,
    FixtureSuite, IndexDocument, InventoryRecord, Keep, PageComponent, Policy, ProfileRecord,
    ReportInputs, CRASH_SENTENCE, INDEX_PAGE_PATHS,
};
use support::text_diff::first_differing_line;

fn minimal_case() -> serde_json::Value {
    json!({
        "profile": "core",
        "source_set": "synthetic",
        "case_id": "case-1",
        "status": "built",
        "exception_type": null,
        "exit_code": 0,
        "warnings": "",
        "excluded_reason": null,
        "origin": {
            "source_set": "synthetic",
            "origin_path": "synthetic.json[0]",
            "pytest_node_ids": [],
            "variants_not_captured": false
        },
        "input_files": [],
        "input_sha256": "0000000000000000000000000000000000000000000000000000000000000000",
        "tree_sha256": "0000000000000000000000000000000000000000000000000000000000000000",
        "files": [],
        "needs_json": null,
        "needs_status": null,
        "needs_exit_code": null,
        "needs_warnings": null
    })
}

fn minimal_index(case_record: serde_json::Value) -> serde_json::Value {
    json!({
        "schema_version": 1,
        "generator": "html-oracle/1",
        "profiles": {
            "core": {
                "sphinx": "9.1.0",
                "docutils": "0.22.4",
                "platform": "linux",
                "needs_version": null,
                "needs_commit": null,
                "needs_tree": null,
                "lock_path": "tools/oracle_profiles/core/uv.lock",
                "lock_sha256": "0000000000000000000000000000000000000000000000000000000000000000",
                "determinism_shims": ["uuid.uuid4=counter"]
            }
        },
        "cases": [case_record]
    })
}

fn minimal_local_index(case_record: serde_json::Value) -> serde_json::Value {
    json!({
        "schema_version": 1,
        "generator": "html-oracle/1",
        "profiles": {
            "local_needs": {
                "sphinx": "9.1.0",
                "docutils": "0.21.2",
                "platform": "linux",
                "needs_version": "8.5.0",
                "needs_commit": "58bcb59d861da95f2aca79f343e8bae6ec5c1250",
                "needs_tree": "958172a89defcec69704f6b9d61e482e7c4e8409",
                "lock_path": "tools/oracle_profiles/local_needs/uv.lock",
                "lock_sha256": "0000000000000000000000000000000000000000000000000000000000000000",
                "determinism_shims": ["uuid.uuid4=counter", "needs_reproducible_json=1"]
            }
        },
        "cases": [case_record]
    })
}

#[test]
fn schema_deserializes_complete_index_document() {
    let document = IndexDocument::from_value(minimal_index(minimal_case()))
        .expect("complete schema should deserialize and validate");
    assert_eq!(document.schema_version, 1);
    assert_eq!(document.cases.len(), 1);
    assert_eq!(document.profiles["core"].platform, "linux");
}

#[test]
fn schema_rejects_missing_profile_platform() {
    let mut index = minimal_index(minimal_case());
    index["profiles"]["core"]
        .as_object_mut()
        .unwrap()
        .remove("platform");
    assert!(IndexDocument::from_value(index).is_err());
}

#[test]
fn schema_keeps_exception_type_null_for_built_case() {
    let document = IndexDocument::from_value(minimal_index(minimal_case())).unwrap();
    assert!(document.cases[0].exception_type.is_none());
}

#[test]
fn schema_rejects_exception_type_for_built_case() {
    let mut case = minimal_case();
    case["exception_type"] = json!("TypeError");
    assert!(IndexDocument::from_value(minimal_index(case)).is_err());
}

#[test]
fn schema_allows_nullable_build_error_exception_type() {
    let mut case = minimal_case();
    case["status"] = json!("build-error");
    case["exit_code"] = json!(1);
    assert!(IndexDocument::from_value(minimal_index(case)).is_ok());
}

#[test]
fn schema_accepts_typed_build_error_and_reference_crash() {
    let mut build_error = minimal_case();
    build_error["status"] = json!("build-error");
    build_error["exception_type"] = json!("sphinx.errors.ConfigError");
    build_error["exit_code"] = json!(1);
    assert!(IndexDocument::from_value(minimal_index(build_error)).is_ok());

    let mut reference_crash = minimal_case();
    reference_crash["status"] = json!("reference-crash");
    reference_crash["exception_type"] = json!("TypeError");
    reference_crash["exit_code"] = json!(1);
    assert!(IndexDocument::from_value(minimal_index(reference_crash)).is_ok());
}

#[test]
fn schema_rejects_reference_crash_without_exception_type() {
    let mut case = minimal_case();
    case["status"] = json!("reference-crash");
    case["exit_code"] = json!(1);
    assert!(IndexDocument::from_value(minimal_index(case)).is_err());
}

#[test]
fn schema_rejects_unknown_status() {
    let mut case = minimal_case();
    case["status"] = json!("not-a-status");
    assert!(IndexDocument::from_value(minimal_index(case)).is_err());
}

#[test]
fn schema_rejects_missing_input_files() {
    let mut case = minimal_case();
    case.as_object_mut().unwrap().remove("input_files");
    assert!(IndexDocument::from_value(minimal_index(case)).is_err());
}

#[test]
fn schema_rejects_missing_input_hash() {
    let mut case = minimal_case();
    case.as_object_mut().unwrap().remove("input_sha256");
    assert!(IndexDocument::from_value(minimal_index(case)).is_err());
}

#[test]
fn schema_rejects_path_escape() {
    let mut case = minimal_case();
    case["input_files"] = json!([{
        "logical_path": "index.rst",
        "storage": "input",
        "storage_path": "inputs/../outside/index.rst",
        "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
        "size": 0
    }]);
    assert!(IndexDocument::from_value(minimal_index(case)).is_err());
}

#[test]
fn schema_rejects_hash_mismatch() {
    let mut case = minimal_case();
    case["input_files"] = json!([{
        "logical_path": "index.rst",
        "storage": "input",
        "storage_path": "inputs/synthetic/case-1/index.rst",
        "sha256": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
        "size": 5
    }]);
    let root = tempfile::tempdir().unwrap();
    let profile_root = root.path().join("core");
    std::fs::create_dir_all(profile_root.join("inputs/synthetic/case-1")).unwrap();
    std::fs::write(
        profile_root.join("inputs/synthetic/case-1/index.rst"),
        b"hello",
    )
    .unwrap();
    let index_path = profile_root.join("index.json");
    std::fs::write(
        &index_path,
        serde_json::to_vec(&minimal_index(case)).unwrap(),
    )
    .unwrap();
    assert!(IndexDocument::load(&index_path).is_err());
}

/// A file that several records name is read once; each record is still held
/// to its own size and hash.
#[test]
fn schema_rejects_a_later_record_of_the_same_file_that_does_not_match() {
    let hello = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
    let record = |name: &str, sha256: &str, size: u64| {
        json!({
            "logical_path": name,
            "storage": "input",
            "storage_path": "inputs/synthetic/case-1/index.rst",
            "sha256": sha256,
            "size": size
        })
    };
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("inputs").join("synthetic").join("case-1");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("index.rst"), b"hello").unwrap();
    for (second, error) in [
        (
            record("b.rst", &"f".repeat(64), 5),
            "hash mismatch for b.rst",
        ),
        (record("b.rst", hello, 6), "size mismatch for b.rst"),
    ] {
        let mut case = minimal_case();
        case["input_files"] = json!([record("a.rst", hello, 5), second]);
        let document = IndexDocument::from_value(minimal_index(case)).unwrap();
        let found = document.validate_files(root.path()).unwrap_err();
        assert!(found.starts_with(error), "{found}");
    }
}

#[test]
fn schema_rejects_duplicate_case_key() {
    let first = minimal_case();
    let second = minimal_case();
    let mut index = minimal_index(first);
    index["cases"] = json!([second, minimal_case()]);
    assert!(IndexDocument::from_value(index).is_err());
}

#[test]
fn schema_rejects_null_exit_code_for_built_case() {
    let mut case = minimal_case();
    case["exit_code"] = serde_json::Value::Null;
    assert!(IndexDocument::from_value(minimal_index(case)).is_err());
}

#[test]
fn schema_rejects_files_on_excluded_case() {
    let mut case = minimal_case();
    case["status"] = json!("excluded-network");
    case["exit_code"] = serde_json::Value::Null;
    case["excluded_reason"] = json!("synthetic exclusion");
    case["files"] = json!([{
        "logical_path": "index.html",
        "storage": "ref",
        "storage_path": "refs/synthetic/case-1/index.html",
        "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
        "size": 0
    }]);
    assert!(IndexDocument::from_value(minimal_index(case)).is_err());
}

#[test]
fn schema_keeps_needs_fields_null_for_core_cases() {
    let document = IndexDocument::from_value(minimal_index(minimal_case())).unwrap();
    let case = &document.cases[0];
    assert!(case.needs_json.is_none());
    assert!(case.needs_status.is_none());
    assert!(case.needs_exit_code.is_none());
    assert!(case.needs_warnings.is_none());
}

#[test]
fn schema_accepts_consistent_local_needs_second_build_fields() {
    let mut case = minimal_case();
    case["profile"] = json!("local_needs");
    case["needs_json"] = json!({
        "logical_path": "needs.json",
        "storage": "ref",
        "storage_path": "refs/sphinx_needs_doc_tests/case-1/needs/needs.json",
        "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
        "size": 2
    });
    case["needs_status"] = json!("built");
    case["needs_exit_code"] = json!(0);
    case["needs_warnings"] = json!("");
    let document = IndexDocument::from_value(minimal_local_index(case))
        .expect("local-needs second build fields should be accepted");
    assert!(document.cases[0].needs_json.is_some());
}

#[test]
fn schema_rejects_inconsistent_local_needs_second_build_fields() {
    let mut case = minimal_case();
    case["profile"] = json!("local_needs");
    case["needs_exit_code"] = json!(0);
    case["needs_warnings"] = json!("");
    assert!(IndexDocument::from_value(minimal_local_index(case)).is_err());
}

#[test]
fn needs_builder_failure_is_reported_as_its_own_category() {
    let diagnostic = support::html_oracle::needs_builder_diagnostic(
        CaseStatus::Built,
        CaseStatus::BuildError,
        true,
    )
    .expect("built-to-empty-build-error should be a builder mismatch");
    assert_eq!(diagnostic.category, "needs-builder");
    assert_eq!(diagnostic.logical_path, "needs.json");
}

#[test]
fn comparator_normalizes_crlf_text_but_not_buildinfo() {
    assert!(compare_file("index.html", b"a\r\nb\r\n", b"a\nb\n", None).is_empty());
    assert_eq!(
        compare_file("environment.buildinfo", b"a\r\nb", b"a\nb", None)[0].category,
        "bytes-value"
    );
    assert_eq!(
        support::html_oracle::policy_for_path("index.html"),
        Policy::TextCrlf
    );
    assert_eq!(
        support::html_oracle::policy_for_path("environment.buildinfo"),
        Policy::ExactBytes
    );
}

#[test]
fn comparator_replaces_source_root_only_for_warnings() {
    let expected = b"/oracle/source/index.rst:1: WARNING: issue\r\n";
    let actual = b"C:\\run\\source/index.rst:1: WARNING: issue\n";
    assert!(compare_warnings(
        expected,
        actual,
        Some(Path::new("/oracle/source")),
        Some(Path::new("C:\\run\\source")),
    )
    .is_empty());
    assert_eq!(
        compare_file("index.html", b"/oracle/source", b"C:\\run\\source", None)[0].category,
        "text-value"
    );
}

#[test]
fn comparator_replaces_source_root_in_text_and_searchindex_only() {
    let source_root = Path::new("C:/run/source");
    let text_expected = b"path=<SRCDIR>/index.rst\nliteral=C:/run/source-code\n";
    let text_actual = b"path=C:/run/source/index.rst\nliteral=C:/run/source-code\n";
    assert!(compare_file("index.html", text_expected, text_actual, Some(source_root)).is_empty());

    let search_expected = br#"Search.setIndex({"filenames":["<SRCDIR>/index"]});"#;
    let search_actual = br#"Search.setIndex({"filenames":["C:/run/source/index"]});"#;
    assert!(compare_file(
        "searchindex.js",
        search_expected,
        search_actual,
        Some(source_root)
    )
    .is_empty());

    let windows_root = Path::new(r"C:\run\source");
    let windows_search_expected = br#"Search.setIndex({"filenames":["<SRCDIR>\\index"]});"#;
    let windows_search_actual = br#"Search.setIndex({"filenames":["C:\\run\\source\\index"]});"#;
    assert!(compare_file(
        "searchindex.js",
        windows_search_expected,
        windows_search_actual,
        Some(windows_root)
    )
    .is_empty());

    let windows_text_expected = br#"path=<SRCDIR>\\index.rst"#;
    let windows_text_actual = br#"path=C:\\run\\source\\index.rst"#;
    assert!(compare_file(
        "index.html",
        windows_text_expected,
        windows_text_actual,
        Some(windows_root)
    )
    .is_empty());
}

/// A page holds the source directory HTML-escaped (the title of a system
/// message), so a root with markup characters has a second spelling there.
#[test]
fn comparator_replaces_the_escaped_source_root_in_pages_only() {
    let source_root = Path::new("/w/user@host/<a> & \"b\"/input");
    let expected = b"<SRCDIR>/index.rst, <SRCDIR>/a.rst\n";
    let actual = b"/w/user&#64;host/&lt;a&gt; &amp; &quot;b&quot;/input/index.rst, \
/w/user@host/<a> & \"b\"/input/a.rst\n";
    assert!(compare_file("index.html", expected, actual, Some(source_root)).is_empty());
    let localized = |path: &str| {
        support::html_oracle::mismatch_diagnostics_with_source_root(
            path,
            expected,
            actual,
            Some(source_root),
        )
    };
    assert!(localized("index.html").is_empty());
    // A real difference shows no trace of the root.
    let differs = support::html_oracle::mismatch_diagnostics_with_source_root(
        "index.html",
        b"<SRCDIR>/index.rst",
        b"/w/user&#64;host/&lt;a&gt; &amp; &quot;b&quot;/input/other.rst",
        Some(source_root),
    );
    assert_eq!(differs[0].actual, "<SRCDIR>/other.rst");
    // The escaped spelling outside a page is no spelling of the root.
    assert_eq!(localized("_sources/index.rst.txt").len(), 1);
    // The path boundary holds for the escaped spelling too.
    let sibling = b"/w/user&#64;host/&lt;a&gt; &amp; &quot;b&quot;/input-2/a.rst";
    assert!(compare_file("index.html", sibling, sibling, Some(source_root)).is_empty());
}

#[test]
fn comparator_normalizes_all_runtime_tokens_in_warnings() {
    let expected = b"<SRCDIR>/index.rst <OUTDIR>/index.html <DOCTREEDIR>/index.doctree <CASEDIR>\\warnings.txt <SPHINX_ERR_LOG>\n";
    let actual = br#"C:\run\case\source/index.rst C:\run\case\output/index.html C:\run\case\doctree/index.doctree C:\run\case\warnings.txt C:\tmp\sphinx-err-abc.log
"#;
    let roots = support::html_oracle::WarningRoots {
        source_root: Some(Path::new(r"C:\run\case\source")),
        output_root: Some(Path::new(r"C:\run\case\output")),
        doctree_root: Some(Path::new(r"C:\run\case\doctree")),
        case_root: Some(Path::new(r"C:\run\case")),
    };
    let diagnostics = compare_warnings_with_roots(expected, actual, None, Some(roots));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn comparator_reduces_real_sphinx_error_report() {
    // The committed sidecar mirrors the ledger's `warnings` field for this
    // build-error case; the generator already reduced Sphinx's report and
    // normalized the source directory to <SRCDIR>.
    let expected = String::from_utf8_lossy(include_bytes!(
        "fixtures/html_oracle/core/warnings/html_projects/literalinclude.txt"
    ))
    .into_owned();
    let actual = br#"
Configuration error!

Versions
========

* Platform:         windows; (Windows-11)
* Python version:   3.12.15 (CPython)

Last Messages
=============

None.

Loaded Extensions
=================

None.

Traceback
=========

      File "C:\run\site-packages\sphinx\config.py", line 349, in read
        raise ConfigError(
    sphinx.errors.ConfigError: config directory doesn't contain a conf.py file (C:\run\case\source)


The full traceback has been saved in:
/tmp/sphinx-err-actual.log

To report this error to the developers, please open an issue.
"#;
    let roots = support::html_oracle::WarningRoots {
        source_root: Some(Path::new(r"C:\run\case\source")),
        output_root: Some(Path::new(r"C:\run\case\output")),
        doctree_root: Some(Path::new(r"C:\run\case\doctree")),
        case_root: Some(Path::new(r"C:\run\case")),
    };
    let diagnostics = compare_warnings_with_roots(expected.as_bytes(), actual, None, Some(roots));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn comparator_reduces_real_crash_reports_on_ultra_side() {
    let fixtures: &[(&[u8], &str)] = &[
        (
            include_bytes!("fixtures/sphinx_error_reports/docutils-0500.txt").as_slice(),
            "ValueError: list.remove(x): x not in list",
        ),
        (
            include_bytes!("fixtures/sphinx_error_reports/numfig_on.txt").as_slice(),
            "TypeError: not all arguments converted during string formatting",
        ),
        (
            include_bytes!("fixtures/sphinx_error_reports/doc_service_github.txt").as_slice(),
            "RuntimeError: network disabled by html oracle",
        ),
    ];
    for (expected, exception_line) in fixtures {
        let actual = String::from_utf8_lossy(expected)
            .replace("Linux-6.17.0-1022-azure-x86_64-with-glibc2.39", "Windows-11")
            .replace(
                "/home/runner/work/sphinx-ultra/sphinx-ultra/tools/oracle_profiles/core/.venv/lib/python3.12/site-packages/",
                r"C:\run\.venv\Lib\site-packages\\",
            )
            .replace(
                "/home/runner/work/sphinx-ultra/sphinx-ultra/tools/html_oracle_runner.py",
                r"C:\run\html_oracle_runner.py",
            );
        assert!(String::from_utf8_lossy(expected).contains(exception_line));
        assert!(actual.contains(exception_line));
        let diagnostics = compare_warnings_with_roots(expected, actual.as_bytes(), None, None);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }
}

#[test]
fn comparator_parses_searchindex_and_needs_json_with_key_order_ignored() {
    let search_expected = br#"Search.setIndex({"docnames":["a"],"titles":["A"]});"#;
    let search_actual = br#"Search.setIndex({"titles":["A"],"docnames":["a"]});"#;
    assert!(compare_file("searchindex.js", search_expected, search_actual, None).is_empty());

    let needs_expected = br#"{"versions":[{"needs":{"N-1":{"title":"One","status":"open"}}}]}"#;
    let needs_actual = br#"{"versions":[{"needs":{"N-1":{"status":"open","title":"One"}}}]}"#;
    assert!(compare_file("needs.json", needs_expected, needs_actual, None).is_empty());
}

#[test]
fn comparator_preserves_array_order_and_rejects_malformed_wrappers() {
    let expected = br#"Search.setIndex({"docnames":["a","b"]});"#;
    let reordered = br#"Search.setIndex({"docnames":["b","a"]});"#;
    assert_eq!(
        compare_file("searchindex.js", expected, reordered, None)[0].category,
        "searchindex-value"
    );
    let malformed = br#"{"docnames":[]}"#;
    assert_eq!(
        compare_file("searchindex.js", expected, malformed, None)[0].category,
        "invalid-searchindex"
    );
}

fn inventory_bytes(records: &str) -> Vec<u8> {
    let header = b"# Sphinx inventory version 2\n# Project: synthetic\n# Version: 1\n# The remainder of this file is compressed using zlib.\n";
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(records.as_bytes()).unwrap();
    let mut bytes = header.to_vec();
    bytes.extend(encoder.finish().unwrap());
    bytes
}

#[test]
fn comparator_holds_the_order_of_inventory_records_and_keeps_opaque_bytes_exact() {
    let first = inventory_bytes("alpha py:function 1 a.html -\nbeta py:function 1 b.html Beta\n");
    let second = inventory_bytes("beta py:function 1 b.html Beta\nalpha py:function 1 a.html -\n");
    assert!(compare_file("objects.inv", &first, &first, None).is_empty());
    // The same records in another order: both the comparator and the
    // localized form say so, on the first line that differs.
    for diagnostics in [
        compare_file("objects.inv", &first, &second, None),
        support::html_oracle::mismatch_diagnostics_with_source_root(
            "objects.inv",
            &first,
            &second,
            None,
        ),
    ] {
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].category, "objects-inventory-value");
        assert_eq!(
            first_differing_line(&diagnostics[0].expected, &diagnostics[0].actual),
            Some((
                5,
                "alpha py:function 1 a.html -",
                "beta py:function 1 b.html Beta"
            ))
        );
    }
    assert_eq!(
        compare_file("image.png", b"\x00\x01", b"\x00\x02", None)[0].category,
        "bytes-value"
    );
}

#[test]
fn parse_inventory_accepts_every_sphinx_v2_record_shape() {
    // The regex rejects this line, which the docutils-0407 and sphinx_read-0172 references hold;
    // Sphinx's loader skips it.
    let empty_name = " std:label -1 index.html#id1$ -";
    let bytes = inventory_bytes(&format!(
        "my label std:label -1 index.html#my-label My label\n\
         index std:doc -1  Welcome\n\
         f py:function 1 api.html#$ -\n\
         {empty_name}\n",
    ));
    let (_, records) = parse_inventory(&bytes).expect("no record line makes an inventory invalid");
    let got: Vec<_> = records
        .iter()
        .map(|r| {
            (
                r.name.as_str(),
                r.domain_role.as_str(),
                r.priority,
                r.uri.as_str(),
                r.display_name.as_str(),
                r.raw.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (
                "my label",
                "std:label",
                -1,
                "index.html#my-label",
                "My label",
                None
            ),
            ("index", "std:doc", -1, "", "Welcome", None),
            ("f", "py:function", 1, "api.html#$", "-", None),
            ("", "", 0, "", "", Some(empty_name)), // opaque raw record
        ]
    ); // in the order of the file
    let with = |line: &str| inventory_bytes(&format!("f py:function 1 api.html#$ -\n{line}\n"));
    assert!(compare_file("objects.inv", &with(empty_name), &with(empty_name), None).is_empty());
    let changed = compare_file(
        "objects.inv",
        &with(empty_name),
        &with(" std:label -1 index.html#id2$ -"),
        None,
    );
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].category, "objects-inventory-value");
}

#[test]
fn inventory_lines_that_do_not_rejoin_compare_byte_for_byte() {
    // The sphinx_read-0351 reference holds `nbsp`. Sphinx's regex reads the name `term` from it,
    // but its fields do not re-join to the line, so it stays a raw record and a writer that
    // drops the no-break space is caught.
    let nbsp = "term\u{a0} std:term -1 index.html#term-term -";
    let canonical = "term std:term -1 index.html#term-term -";
    let with = |line: &str| inventory_bytes(&format!("{line}\n"));
    let diagnostics = compare_file("objects.inv", &with(nbsp), &with(canonical), None);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].category, "objects-inventory-value");
    let (_, records) =
        parse_inventory(&with(nbsp)).expect("no record line makes an inventory invalid");
    assert_eq!(records[0].raw.as_deref(), Some(nbsp));
    // The exhaustive report localizes it: the raw line is missing, the parsed record extra.
    let tree = |line: &str| BTreeMap::from([(String::from("objects.inv"), with(line))]);
    let mut localized = compare_trees(&tree(nbsp), &tree(canonical), None, None, None)
        .into_iter()
        .map(|diagnostic| diagnostic.category)
        .collect::<Vec<_>>();
    localized.sort();
    assert_eq!(
        localized,
        ["inventory-extra-record", "inventory-missing-record"]
    );
    // The other field-boundary and priority spellings the regex alone absorbs.
    let index = "index std:doc -1 index.html T";
    let function = "f py:function 1 api.html#$ -";
    for (expected, actual) in [
        ("term\u{1f} std:term -1 index.html#term-term -", canonical), // sphinx_read-0352
        ("index std:doc -1 index.html \u{a0}T", index),               // docutils-0731
        ("f\tpy:function 1 api.html#$ -", function),
        ("f py:function 001 api.html#$ -", function),
        ("f py:function 1 api.html#$ - ", function),
    ] {
        let diagnostics = compare_file("objects.inv", &with(expected), &with(actual), None);
        assert_eq!(diagnostics.len(), 1, "{expected:?} vs {actual:?}");
        assert_eq!(diagnostics[0].category, "objects-inventory-value");
    }
}

/// The payload lines `parse_inventory` reads, and which of them stay raw,
/// for the shapes no reference holds (`SP/sphinx/util/inventory.py:113-128`):
/// `str.splitlines()` breaks at every Unicode line boundary and at a CRLF
/// pair once, a final break opens no line and a blank line inside is one
/// (raw `""`); the loader's `\s` and `rstrip()` take U+001F for whitespace,
/// so the fields it reads from a line holding one do not re-join to the
/// line; a role without a `:` and a priority past an `i32` stay raw.
#[test]
fn parse_inventory_splits_and_strips_lines_as_the_loader_does() {
    let records = |payload: &str| -> Vec<(String, Option<String>)> {
        let (_, records) = parse_inventory(&inventory_bytes(payload))
            .expect("no record line makes an inventory invalid");
        records
            .into_iter()
            .map(|record| (record.name, record.raw))
            .collect()
    };
    let parsed = |names: &str| -> Vec<(String, Option<String>)> {
        names.chars().map(|name| (name.to_string(), None)).collect()
    };
    let raw = |line: &str| (String::new(), Some(line.to_string()));

    let separators = [
        "\r", "\x0b", "\x0c", "\x1c", "\x1d", "\x1e", "\u{85}", "\u{2028}", "\u{2029}", "\r\n",
        "\n",
    ];
    let payload = ('a'..='k')
        .zip(separators)
        .map(|(name, separator)| format!("{name} py:function 1 {name}.html -{separator}"))
        .collect::<String>();
    assert_eq!(records(&payload), parsed("abcdefghijk"));

    let line = |name: &str| format!("{name} py:function 1 api.html -\n");
    assert_eq!(
        records(&format!("{}\n{}", line("a"), line("b"))),
        [parsed("a"), vec![raw("")], parsed("b")].concat()
    );

    for (shape, payload) in [
        ("U+001F the strip drops", "f py:function 1 api.html -\u{1f}"),
        ("U+001F between fields", "f\u{1f}py:function 1 api.html -"),
        (
            "U+001F ending the name",
            "term\u{1f} std:term -1 index.html#term-term -",
        ),
        ("a role without a colon", "f function 1 api.html -"),
        ("a priority past i32", "f py:function 2147483648 api.html -"),
        (
            "a priority below i32",
            "f py:function -2147483649 api.html -",
        ),
    ] {
        assert_eq!(records(payload), [raw(payload)], "{shape}");
    }
    assert_eq!(
        records("f py:function -2147483648 api.html -\ng py:function 2147483647 api.html -"),
        parsed("fg"),
        "the priorities an i32 holds"
    );
}

#[test]
fn comparator_reports_missing_and_unexpected_files() {
    let expected = BTreeMap::from([(String::from("index.html"), b"same".to_vec())]);
    let actual = BTreeMap::from([
        (String::from("index.html"), b"same".to_vec()),
        (String::from("extra.css"), b"extra".to_vec()),
    ]);
    let diagnostics = compare_trees(&expected, &actual, None, None, None);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].category, "unexpected-file");
    assert_eq!(diagnostics[0].logical_path, "extra.css");

    let actual = BTreeMap::new();
    let diagnostics = compare_trees(&expected, &actual, None, None, None);
    assert_eq!(diagnostics[0].category, "missing-file");
}

#[test]
fn comparator_localizes_tree_mismatches_and_status_class() {
    let expected = BTreeMap::from([(
        String::from("index.html"),
        b"<html><div class=\"body\" role=\"main\">\nA\n</div><footer>ok</footer></html>".to_vec(),
    )]);
    let actual = BTreeMap::from([(
        String::from("index.html"),
        b"<html><div class=\"body\" role=\"main\">\nB\n</div><footer>ok</footer></html>".to_vec(),
    )]);
    let diagnostics = compare_trees(
        &expected,
        &actual,
        Some(CaseStatus::Built),
        Some(CaseStatus::BuildError),
        None,
    );
    assert_eq!(
        diagnostics
            .iter()
            .map(|diagnostic| diagnostic.category.as_str())
            .collect::<Vec<_>>(),
        ["status", "html-body"]
    );
    assert!(compare_trees(
        &expected,
        &expected,
        Some(CaseStatus::Built),
        Some(CaseStatus::Built),
        None
    )
    .is_empty());
}

#[test]
fn comparator_parses_real_searchindex_wrapper_with_and_without_semicolon() {
    let reference = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/html_oracle/core/refs/html_projects/basic/searchindex.js");
    let bytes = fs::read(&reference).expect("committed searchindex reference");
    let value = support::html_oracle::parse_json_value(&bytes, true)
        .expect("Sphinx's `Search.setIndex(...)` without a semicolon parses");
    assert!(value.get("docnames").is_some());
    let mut with_semicolon = bytes.clone();
    with_semicolon.extend_from_slice(b";\n");
    assert_eq!(
        support::html_oracle::parse_json_value(&with_semicolon, true).unwrap(),
        value
    );
    assert!(compare_file("searchindex.js", &bytes, &with_semicolon, None).is_empty());
    assert!(support::html_oracle::parse_json_value(b"Search.setIndex({}", true).is_err());
}

#[test]
fn comparator_maps_ultra_source_path_terms_onto_the_srcdir_token() {
    // The reference indexed <SRCDIR> for document 0; Ultra indexed the stems
    // of its own absolute input directory for the same document.
    let expected = json!({
        "terms": {"example": 0, "srcdir": 0, "titl": [0, 1], "work": 1},
        "titleterms": {"titl": [0, 1]},
    });
    let actual_text = json!({
        "terms": {
            "example": 0,
            "home": 0,
            "runner": 0,
            "work": [0, 1],
            "html_oracl": 0,
            "run": 0,
            "input": 0,
            "titl": [0, 1]
        },
        "titleterms": {"titl": [0, 1]},
    });
    let source_root = Path::new("/home/runner/work/html_oracle/runs/case/input");
    let actual = format!("Search.setIndex({actual_text})");
    let expected_bytes = format!("Search.setIndex({expected})");
    assert!(compare_file(
        "searchindex.js",
        expected_bytes.as_bytes(),
        actual.as_bytes(),
        Some(source_root),
    )
    .is_empty());
    // Without the source root nothing is rewritten.
    assert!(!compare_file(
        "searchindex.js",
        expected_bytes.as_bytes(),
        actual.as_bytes(),
        None,
    )
    .is_empty());
    // A document the reference did not mark keeps its terms ("work" in
    // document 1), and a real extra term still shows.
    let mut actual_value = actual_text.clone();
    actual_value["terms"]["bogus"] = json!(0);
    let actual = format!("Search.setIndex({actual_value})");
    let diagnostics = compare_file(
        "searchindex.js",
        expected_bytes.as_bytes(),
        actual.as_bytes(),
        Some(source_root),
    );
    assert_eq!(diagnostics.len(), 1);
    assert!(diagnostics[0].actual.contains("bogus"));
    assert!(diagnostics[0].actual.contains("\"work\": 1"));
    assert!(diagnostics[0].actual.contains("\"srcdir\": 0"));
    assert!(!diagnostics[0].actual.contains("runner"));
}

#[test]
fn comparator_zeroes_schema_report_timings_on_both_sides() {
    let expected = b"{\n  \"validation_summary\": \"Schema validation completed with 0 warning(s) in 0.000 seconds. Validated 0 needs/s.\",\n  \"validated_needs_per_second\": 0,\n  \"validated_needs_count\": 2,\n  \"validation_warnings\": {}\n}";
    let actual = b"{\r\n  \"validation_summary\": \"Schema validation completed with 0 warning(s) in 0.013 seconds. Validated 153.8 needs/s.\",\r\n  \"validated_needs_per_second\": 153.8,\r\n  \"validated_needs_count\": 2,\r\n  \"validation_warnings\": {}\r\n}";
    assert_eq!(
        support::html_oracle::policy_for_path("schema_violations.json"),
        Policy::NeedsSchemaReport
    );
    assert_eq!(
        support::html_oracle::policy_for_path("nested/schema_violations.json"),
        Policy::NeedsSchemaReport
    );
    assert!(compare_file("schema_violations.json", expected, actual, None).is_empty());
    let mut changed = actual.to_vec();
    changed.extend_from_slice(b"\n");
    let diagnostics = compare_file("schema_violations.json", expected, &changed, None);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].category, "text-value");
    // Other JSON files keep their timings.
    assert!(!compare_file("report.json", expected, actual, None).is_empty());
    assert_eq!(
        support::html_oracle::zero_schema_timings(actual),
        support::html_oracle::zero_schema_timings(&support::html_oracle::zero_schema_timings(
            actual
        ))
    );
}

#[test]
fn comparator_folds_lone_carriage_returns_like_the_generator() {
    assert!(compare_file("index.html", b"a\rb\r\nc\n", b"a\nb\nc\n", None).is_empty());
    assert!(compare_warnings(b"w\r", b"w\n", None, None).is_empty());
}

/// Two warning streams that differ only in a final line break have no
/// line that differs, so the line diagnostics alone would pass them: the
/// helper every harness shares reports the whole stream instead.
#[test]
fn warning_diagnostics_see_a_final_line_break_difference() {
    for (expected, actual) in [
        (&b"w\n"[..], &b"w"[..]),
        (b"w", b"w\n"),
        (b"a\nb\n", b"a\nb"),
    ] {
        let diagnostics = warning_diagnostics_with_roots(expected, actual, None, None);
        let categories: Vec<&str> = diagnostics
            .iter()
            .map(|diagnostic| diagnostic.category.as_str())
            .collect();
        assert_eq!(
            categories,
            ["warning"],
            "{:?} vs {:?}",
            String::from_utf8_lossy(expected),
            String::from_utf8_lossy(actual)
        );
    }
    assert!(warning_diagnostics_with_roots(b"w\r\n", b"w\n", None, None).is_empty());
    let lines = warning_diagnostics_with_roots(b"a\nb\n", b"a\nc", None, None);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].category, "warning-changed-line");
}

#[test]
fn committed_ledgers_load_and_validate() {
    let suite = fixture_suite();
    for (profile, document) in &suite.profiles {
        let record = &document.profiles[profile];
        assert_eq!(record.platform, "linux");
        assert_eq!(record.sphinx, "9.1.0");
        assert!(record
            .determinism_shims
            .contains(&"uuid.uuid4=counter".to_string()));
        assert!(!document.cases.is_empty(), "{profile} has no cases");
        assert!(
            document.cases.iter().any(|case| case.status.is_runnable()),
            "{profile} has no runnable case"
        );
    }
    check_gate_case_counts(&suite.profiles["core"].cases);
    let core = &suite.profiles["core"].profiles["core"];
    assert_eq!(core.docutils, "0.22.4");
    assert_eq!(core.needs_version, None);
    assert!(core
        .determinism_shims
        .contains(&"source_date_epoch=1700000000".to_string()));
    let local_needs = &suite.profiles["local_needs"].profiles["local_needs"];
    assert_eq!(local_needs.docutils, "0.21.2");
    assert_eq!(local_needs.needs_version.as_deref(), Some("8.5.0"));
    assert_eq!(
        local_needs.needs_commit.as_deref(),
        Some("58bcb59d861da95f2aca79f343e8bae6ec5c1250")
    );
    assert_eq!(
        local_needs.needs_tree.as_deref(),
        Some("958172a89defcec69704f6b9d61e482e7c4e8409")
    );
    assert!(local_needs
        .determinism_shims
        .contains(&"needs_reproducible_json=1".to_string()));
    assert!(suite.profiles["local_needs"]
        .cases
        .iter()
        .any(|case| !case.origin.pytest_node_ids.is_empty()));
}

#[test]
fn diagnostic_synthetic_html_localization_classifies_body_and_chrome() {
    let expected = "<html><div class=\"body\" role=\"main\">\nA\n</div><footer>ok</footer></html>";
    let body_changed =
        "<html><div class=\"body\" role=\"main\">\nB\n</div><footer>ok</footer></html>";
    let chrome_changed =
        "<html><div class=\"body\" role=\"main\">\nA\n</div><footer>changed</footer></html>";
    let both_changed =
        "<html><div class=\"body\" role=\"main\">\nB\n</div><footer>changed</footer></html>";
    let unstructured = "<html><main>A</main></html>";
    assert_eq!(diagnose_html(expected, body_changed).category, "html-body");
    assert_eq!(
        diagnose_html(expected, chrome_changed).category,
        "html-chrome"
    );
    assert_eq!(diagnose_html(expected, both_changed).category, "html-both");
    assert_eq!(
        diagnose_html(expected, unstructured).category,
        "html-body-fallback"
    );
}

#[test]
fn diagnostic_synthetic_html_falls_back_to_actual_main_region() {
    let expected = "<html><div class=\"body\" role=\"main\">\nA\n</div><footer>ok</footer></html>";
    let actual = "<html><header>different</header><main>\nB\n</main><footer>ok</footer></html>";
    let diagnostic = diagnose_html(expected, actual);
    assert_eq!(diagnostic.category, "html-body-fallback");
    assert!(diagnostic.detail.contains("-A"));
    assert!(diagnostic.detail.contains("+B"));
}

#[test]
fn diagnostic_html_fallback_prefers_role_main_before_main_and_body() {
    let expected = "<html><div class=\"body\" role=\"main\">\nA\n</div></html>";
    let actual =
        "<html><aside role=\"main\">\nROLE\n</aside><main>\nMAIN\n</main><body>BODY</body></html>";
    let diagnostic = diagnose_html(expected, actual);
    assert_eq!(diagnostic.category, "html-body-fallback");
    assert!(diagnostic.detail.contains("+ROLE"));
    assert!(!diagnostic.detail.contains("+MAIN"));
}

#[test]
fn diagnostic_synthetic_needs_json_is_keyed_by_need_id() {
    let expected = json!({
        "versions": [{
            "version": "1",
            "needs": {
                "N-1": {"title": "One", "status": "open"},
                "N-2": {"title": "Two"}
            }
        }]
    });
    let actual = json!({
        "versions": [{
            "version": "1",
            "needs": {
                "N-1": {"title": "Changed", "status": "open"},
                "N-3": {"title": "Three"}
            }
        }],
        "extra": true
    });
    let diagnostics = diagnose_needs_json(&expected, &actual);
    assert!(diagnostics.iter().any(|item| {
        item.category == "missing-need" && item.logical_path.contains("needs[\"N-2\"]")
    }));
    assert!(diagnostics.iter().any(|item| {
        item.category == "extra-need" && item.logical_path.contains("needs[\"N-3\"]")
    }));
    assert!(diagnostics.iter().any(|item| {
        item.category == "need-field"
            && item.logical_path == "versions[0].needs[\"N-1\"]"
            && item.detail.contains("title")
    }));
    assert!(diagnostics
        .iter()
        .any(|item| item.category == "needs-top-level"));
    assert_eq!(
        diagnose_needs_json(&json!({"versions": "bad"}), &actual)[0].category,
        "needs-json-path"
    );
}

#[test]
fn diagnostic_synthetic_structured_files_report_key_and_record_differences() {
    let expected_search = json!({"docnames": ["a"], "missing": false, "titles": ["A"]});
    let actual_search = json!({"docnames": ["a"], "extra": true, "titles": ["B"]});
    let search = diagnose_searchindex(&expected_search, &actual_search);
    assert!(search
        .iter()
        .any(|item| item.category == "searchindex-missing-key"));
    assert!(search
        .iter()
        .any(|item| item.category == "searchindex-extra-key"));
    assert!(search
        .iter()
        .any(|item| item.category == "searchindex-changed-key"));

    let record = |name: &str, uri: &str, display_name: &str| InventoryRecord {
        name: name.to_string(),
        domain_role: "py:function".to_string(),
        priority: 1,
        uri: uri.to_string(),
        display_name: display_name.to_string(),
        raw: None,
    };
    let inventory = diagnose_inventory(
        &[
            record("missing", "missing.html", "-"),
            record("changed", "old.html", "Old"),
        ],
        &[
            record("extra", "extra.html", "-"),
            record("changed", "new.html", "New"),
        ],
    );
    assert!(inventory
        .iter()
        .any(|item| item.category == "inventory-missing-record"));
    assert!(inventory
        .iter()
        .any(|item| item.category == "inventory-extra-record"));
    assert!(inventory
        .iter()
        .any(|item| item.category == "inventory-changed-record"));
}

#[test]
fn diagnostic_synthetic_warnings_and_first_divergence_are_grouped() {
    let warnings = diagnose_warnings("one\r\ntwo\nthree\n", "one\ntwo-changed\n");
    assert!(warnings
        .iter()
        .any(|item| item.category == "warning-changed-line"));
    assert!(warnings
        .iter()
        .any(|item| item.category == "warning-missing-line"));
    let diagnostics = (0..3)
        .map(|index| Diagnostic {
            category: "html-body".to_string(),
            logical_path: format!("page-{index}.html"),
            first_expected_line: Some(7),
            expected: "same expected\nrest".to_string(),
            actual: "same actual\nrest".to_string(),
            detail: String::new(),
        })
        .collect::<Vec<_>>();
    let mut diagnostics = diagnostics;
    diagnostics.push(Diagnostic {
        category: "html-body".to_string(),
        logical_path: "page-0.html".to_string(),
        first_expected_line: Some(7),
        expected: "same expected\nrest".to_string(),
        actual: "same actual\nrest".to_string(),
        detail: String::new(),
    });
    let groups = group_first_divergences(&diagnostics);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].expected_text, "same expected");
    assert_eq!(groups[0].actual_text, "same actual");
    assert_eq!(groups[0].expected_line, Some(7));
    assert_eq!(groups[0].count, 4);
    assert_eq!(groups[0].sample_files.len(), 3);
}

#[test]
fn diagnostic_first_divergence_groups_by_content_not_line_number() {
    let diagnostics = vec![
        Diagnostic {
            category: "html-body".to_string(),
            logical_path: "one.html".to_string(),
            first_expected_line: Some(1),
            expected: "one\nrest".to_string(),
            actual: "uno\nrest".to_string(),
            detail: String::new(),
        },
        Diagnostic {
            category: "html-body".to_string(),
            logical_path: "two.html".to_string(),
            first_expected_line: Some(9),
            expected: "one\nother".to_string(),
            actual: "uno\nother".to_string(),
            detail: String::new(),
        },
        Diagnostic {
            category: "html-body".to_string(),
            logical_path: "three.html".to_string(),
            first_expected_line: Some(9),
            expected: "two\nrest".to_string(),
            actual: "dos\nrest".to_string(),
            detail: String::new(),
        },
    ];
    let groups = group_first_divergences(&diagnostics);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].count, 2);
    assert_eq!(groups[0].expected_text, "one");
    assert_eq!(groups[0].actual_text, "uno");
}

#[test]
fn diagnostic_synthetic_keep_and_filter_policy_defaults_and_rejects_invalid_values() {
    assert_eq!(parse_keep(None).unwrap().as_str(), "failed");
    assert_eq!(parse_keep(Some("all")).unwrap().as_str(), "all");
    assert!(parse_keep(Some("passing")).is_err());
    assert_eq!(
        support::html_oracle::rerun_filter("core/synthetic/case-1", Some("synthetic")),
        Some("core/synthetic/case-1".to_string())
    );
    assert_eq!(
        support::html_oracle::rerun_filter("core/synthetic/case-1", Some("other")),
        None
    );
    assert_eq!(
        resolve_ultra_binary(Some("C:/fix/sphinx-ultra.exe"), "built-in"),
        "C:/fix/sphinx-ultra.exe"
    );
    assert_eq!(resolve_ultra_binary(Some(""), "built-in"), "built-in");
}

fn diagnostics_helper_command(mode: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .arg("--exact")
        .arg("diagnostics_helper")
        .arg("--ignored")
        .arg("--nocapture")
        .env("HTML_ORACLE_DIAGNOSTICS_HELPER", mode);
    command
}

#[test]
#[ignore]
fn diagnostics_helper() {
    match std::env::var("HTML_ORACLE_DIAGNOSTICS_HELPER").as_deref() {
        Ok("sleep") => std::thread::sleep(Duration::from_secs(5)),
        Ok("flood") => {
            let block = vec![b'x'; 8192];
            let mut stdout = std::io::stdout().lock();
            let mut stderr = std::io::stderr().lock();
            for _ in 0..128 {
                stdout.write_all(&block).unwrap();
                stderr.write_all(&block).unwrap();
            }
        }
        _ => {}
    }
}

#[test]
fn diagnostics_timeout_is_reported_without_hanging() {
    let result = run_bounded_with_timeout(
        diagnostics_helper_command("sleep"),
        Duration::from_millis(100),
    );
    assert!(matches!(result.status, ExitStatusKind::Timeout));
}

#[test]
fn diagnostics_caps_both_output_streams_after_draining_them() {
    let result =
        run_bounded_with_timeout(diagnostics_helper_command("flood"), Duration::from_secs(5));
    assert!(matches!(result.status, ExitStatusKind::Success));
    assert!(result.stdout.len() <= 256 * 1024 + 32);
    assert!(result.stderr.len() <= 256 * 1024 + 32);
    assert!(result.stdout.contains("[output truncated]"));
    assert!(result.stderr.contains("[output truncated]"));
}

#[test]
fn diagnostics_reports_spawn_errors() {
    let command = Command::new("html-oracle-command-that-does-not-exist");
    let result = run_bounded_with_timeout(command, Duration::from_millis(100));
    assert!(matches!(result.status, ExitStatusKind::SpawnError(_)));
}

fn report_case(
    profile: &str,
    source_set: &str,
    case_id: &str,
    outcome: CaseOutcome,
    category: Option<&str>,
    line: Option<usize>,
) -> CaseResult {
    CaseResult {
        profile: profile.to_string(),
        source_set: source_set.to_string(),
        case_id: case_id.to_string(),
        html_status: "built".to_string(),
        exception_type: None,
        needs_status: None,
        outcome,
        run_dir: format!("target/html-oracle/runs/{profile}/{source_set}/{case_id}"),
        rerun_filter: format!("{profile}/{source_set}/{case_id}"),
        common_mismatch_count: 0,
        diagnostics: category
            .map(|category| {
                vec![Diagnostic {
                    category: category.to_string(),
                    logical_path: format!("{case_id}.html"),
                    first_expected_line: line,
                    expected: "expected".to_string(),
                    actual: "actual".to_string(),
                    detail: "synthetic".to_string(),
                }]
            })
            .unwrap_or_default(),
    }
}

fn report_case_with_diagnostic(
    profile: &str,
    source_set: &str,
    case_id: &str,
    logical_path: &str,
    category: &str,
    expected: &str,
    actual: &str,
) -> CaseResult {
    let mut result = report_case(
        profile,
        source_set,
        case_id,
        CaseOutcome::Failed(Vec::new()),
        None,
        None,
    );
    result.diagnostics = vec![Diagnostic {
        category: category.to_string(),
        logical_path: logical_path.to_string(),
        first_expected_line: Some(1),
        expected: expected.to_string(),
        actual: actual.to_string(),
        detail: "synthetic".to_string(),
    }];
    result
}

#[test]
fn report_compacts_diagnostics_and_aggregates_common_mismatches() {
    let expected = "expected text\n".repeat(100_000);
    let actual = "actual text\n".repeat(100_000);
    let results = vec![
        report_case_with_diagnostic(
            "core",
            "set-a",
            "case-1",
            "_static/alabaster.css",
            "text-value",
            &expected,
            &actual,
        ),
        report_case_with_diagnostic(
            "core",
            "set-b",
            "case-2",
            "_static/alabaster.css",
            "text-value",
            &expected,
            &actual,
        ),
    ];
    let (report, markdown) = build_report(&ReportInputs {
        total_cases: 2,
        results: &results,
        ultra_bin: Some("C:/ultra/sphinx-ultra.exe"),
        ..Default::default()
    });
    let serialized = serde_json::to_vec(&report).unwrap();
    assert!(serialized.len() < 1_000_000);
    let common = &report["common_mismatches"][0];
    assert_eq!(common["count"], 2);
    assert_eq!(common["source_set_count"], 2);
    assert!(report["cases"][0]["diagnostics"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(report["cases"][0]["common_mismatch_count"], 1);
    assert!(common["diff"].as_str().unwrap().len() <= 64 * 1024);
    assert!(common["expected_sha256"].as_str().unwrap().len() == 64);
    assert!(common["actual_sha256"].as_str().unwrap().len() == 64);
    assert_eq!(common["expected_size"], expected.len());
    assert_eq!(common["actual_size"], actual.len());
    assert!(markdown.contains("## Common mismatches"));
    assert!(markdown.contains("+1 common mismatches (see Common mismatches)"));
    assert!(markdown.contains("Ultra binary: `C:/ultra/sphinx-ultra.exe`"));
}

#[test]
fn report_counts_failing_cases_by_file_kind() {
    let results = vec![
        report_case_with_diagnostic(
            "core",
            "synthetic",
            "html",
            "index.html",
            "html-body",
            "a",
            "b",
        ),
        report_case_with_diagnostic(
            "core",
            "synthetic",
            "static",
            "_static/app.css",
            "text-value",
            "a",
            "b",
        ),
        report_case_with_diagnostic(
            "core",
            "synthetic",
            "needs",
            "needs.json",
            "needs-top-level",
            "a",
            "b",
        ),
        report_case_with_diagnostic(
            "core",
            "synthetic",
            "images",
            "_images/dot.png",
            "bytes-value",
            "a",
            "b",
        ),
        report_case_with_diagnostic(
            "core",
            "synthetic",
            "downloads",
            "_downloads/0f1e2d3c/data.csv",
            "missing-file",
            "a",
            "b",
        ),
        report_case_with_diagnostic(
            "core",
            "synthetic",
            "other",
            "robots.txt",
            "missing-file",
            "a",
            "b",
        ),
    ];
    let (report, _) = build_report(&ReportInputs {
        total_cases: 6,
        results: &results,
        ..Default::default()
    });
    assert_eq!(report["failing_cases_by_file_kind"]["html"], 1);
    assert_eq!(report["failing_cases_by_file_kind"]["static"], 1);
    assert_eq!(report["failing_cases_by_file_kind"]["needs.json"], 1);
    assert_eq!(report["failing_cases_by_file_kind"]["searchindex"], 0);
    assert_eq!(report["failing_cases_by_file_kind"]["images"], 1);
    assert_eq!(report["failing_cases_by_file_kind"]["downloads"], 1);
    assert_eq!(report["failing_cases_by_file_kind"]["other"], 1);
}

#[test]
fn extra_path_root_files_keep_their_policies() {
    // Three of the six root files end in `.txt`.
    for path in [
        "robots.txt",
        "skip-me.txt",
        "nested/kept.txt",
        "_static/rendered.css",
    ] {
        assert_eq!(
            support::html_oracle::policy_for_path(path),
            Policy::TextCrlf,
            "{path}"
        );
    }
    for path in [
        ".htaccess",
        "downloads/data.csv",
        "verbatim.css_t",
        ".buildinfo",
        "_images/chart.svg",
        "_images/dot.png",
        "_static/favicon.ico",
    ] {
        assert_eq!(
            support::html_oracle::policy_for_path(path),
            Policy::ExactBytes,
            "{path}"
        );
    }
}

#[test]
fn inventory_difference_hidden_by_last_wins_is_a_value_mismatch() {
    // Two expected records share (name, role, priority); `diagnose_inventory` keeps the last and sees no difference.
    let expected = inventory_bytes("a std:label -1 x.html#a A\na std:label -1 x.html#b B\n");
    let actual = inventory_bytes("a std:label -1 x.html#b B\n");
    let diagnostics = support::html_oracle::mismatch_diagnostics_with_source_root(
        "objects.inv",
        &expected,
        &actual,
        None,
    );
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].category, "objects-inventory-value"); // was invalid-objects-inventory
    assert_eq!(
        aux_component_of(&diagnostics[0]),
        Some(AuxComponent::ObjectsInv)
    );
}

#[test]
fn report_synthetic_data_is_sorted_and_contains_summary_counts() {
    let results = vec![
        report_case(
            "local_needs",
            "z-set",
            "z-case",
            CaseOutcome::Failed(vec!["a check".to_string()]),
            Some("html-body"),
            Some(7),
        ),
        report_case("core", "a-set", "a-case", CaseOutcome::Passed, None, None),
        report_case(
            "core",
            "a-set",
            "b-case",
            CaseOutcome::Failed(Vec::new()),
            Some("warning"),
            Some(2),
        ),
        report_case(
            "core",
            "a-set",
            "c-case",
            CaseOutcome::Allowed(vec!["row 1".to_string(), "row 2".to_string()]),
            Some("warning"),
            Some(1),
        ),
    ];
    let (report, markdown) = build_report(&ReportInputs {
        total_cases: 6,
        excluded_cases: 1,
        reference_crash_cases: 1,
        results: &results,
        ..Default::default()
    });
    assert_eq!(report["total_cases"], 6);
    assert_eq!(report["scheduled_cases"], 4);
    assert_eq!(report["passed_cases"], 1);
    assert_eq!(report["allowed_cases"], 1);
    assert_eq!(report["failed_cases"], 2);
    assert_eq!(
        report["counts_by_source_set"]["a-set"],
        json!({"scheduled": 3, "passed": 1, "allowed": 1, "failed": 1})
    );
    assert_eq!(report["excluded_cases"], 1);
    assert_eq!(report["reference_crash_cases"], 1);
    assert_eq!(report["cases"][0]["rerun_filter"], "core/a-set/a-case");
    assert_eq!(report["cases"][1]["rerun_filter"], "core/a-set/b-case");
    assert_eq!(report["counts_by_category"]["html-body"], 1);
    assert_eq!(report["counts_by_category"]["warning"], 2);
    let cases = ["passed", "failed", "allowed", "failed"];
    for (case, outcome) in cases.iter().enumerate() {
        assert_eq!(report["cases"][case]["outcome"], *outcome, "{case}");
    }
    assert_eq!(report["cases"][2]["allowed_by"], json!(["row 1", "row 2"]));
    assert_eq!(report["cases"][3]["failed_checks"], json!(["a check"]));
    assert!(report["cases"][1]["diagnostics"][0]["expected"].is_null());
    assert_eq!(
        report["cases"][1]["diagnostics"][0]["expected_sha256"]
            .as_str()
            .unwrap()
            .len(),
        64
    );
    assert!(markdown.contains("## Summary"));
    assert!(markdown.contains("\nTotal: 4 scheduled, 1 passed, 2 failed; "));
    assert!(markdown.contains("neither passed nor failed: 1. "));
    assert!(markdown.contains("| core/a-set/c-case | row 1; row 2 |\n"));
    assert!(markdown.contains("- result: allowed\n"));
    assert!(markdown.contains("\n```text\na check\n```\n"));
    assert!(markdown.contains("## Category counts"));
    assert!(markdown.contains("## Most common first-divergence"));
    assert!(markdown.contains("## core/a-set/a-case"));
}

#[test]
fn report_prints_reference_platform_and_host_difference_note() {
    let results = vec![report_case(
        "core",
        "synthetic",
        "case",
        CaseOutcome::Passed,
        None,
        None,
    )];
    let platforms = BTreeMap::from([(String::from("core"), String::from("reference-test"))]);
    let (_report, markdown) = build_report(&ReportInputs {
        total_cases: 1,
        results: &results,
        reference_platforms: &platforms,
        ..Default::default()
    });
    assert!(markdown.contains("| core | reference-test |"));
    assert!(markdown.contains("Reference platform: `reference-test`"));
    assert!(markdown.contains("Separator and path differences are expected when"));
}

#[test]
fn report_places_exception_type_next_to_build_error_and_reference_crash_status() {
    let mut build_error = report_case(
        "core",
        "synthetic",
        "build-error",
        CaseOutcome::Failed(Vec::new()),
        None,
        None,
    );
    build_error.html_status = "build-error".to_string();
    build_error.exception_type = Some("sphinx.errors.ConfigError".to_string());
    let reference_crash = support::html_oracle::ReferenceCase {
        profile: "core".to_string(),
        source_set: "synthetic".to_string(),
        case_id: "reference-crash".to_string(),
        status: "reference-crash".to_string(),
        exception_type: Some("TypeError".to_string()),
    };
    let (report, markdown) = build_report(&ReportInputs {
        total_cases: 2,
        reference_crash_cases: 1,
        results: &[build_error],
        reference_cases: &[reference_crash],
        ..Default::default()
    });
    assert_eq!(report["cases"][0]["html_status"], "build-error");
    assert_eq!(
        report["cases"][0]["exception_type"],
        "sphinx.errors.ConfigError"
    );
    assert_eq!(report["reference_cases"][0]["status"], "reference-crash");
    assert_eq!(report["reference_cases"][0]["exception_type"], "TypeError");
    assert!(markdown.contains("status: build-error (exception_type: `sphinx.errors.ConfigError`)"));
    assert!(markdown.contains("| reference-crash | TypeError |"));
}

#[test]
fn report_synthetic_first_divergences_are_capped_at_twenty_five() {
    let results = (0..30)
        .map(|index| {
            report_case_with_diagnostic(
                "core",
                "synthetic",
                &format!("case-{index:02}"),
                &format!("page-{index:02}.html"),
                "html-body",
                &format!("expected-{index}"),
                &format!("actual-{index}"),
            )
        })
        .collect::<Vec<_>>();
    let (report, markdown) = build_report(&ReportInputs {
        total_cases: 30,
        results: &results,
        ..Default::default()
    });
    assert_eq!(report["first_divergences"].as_array().unwrap().len(), 25);
    assert_eq!(report["first_divergences"][0]["expected_line"], 1);
    assert!(markdown.contains("| 1 | expected-0 | actual-0 | 1 |"));
}

#[test]
fn report_assertion_text_is_capped_and_points_to_both_files() {
    let message = support::html_oracle::bounded_assertion_message(
        Path::new("target/html-oracle/report.md"),
        Path::new("target/html-oracle/report.json"),
        &"x".repeat(100 * 1024),
    );
    assert!(message.len() <= 64 * 1024 + 128);
    assert!(message.contains("target/html-oracle/report.md"));
    assert!(message.contains("target/html-oracle/report.json"));
    assert!(message.contains("[output truncated]"));
}

#[test]
fn report_retention_deletes_only_passing_failed_runs() {
    let root = tempfile::tempdir().unwrap();
    let passing = root.path().join("passing");
    let failing = root.path().join("failing");
    std::fs::create_dir_all(&passing).unwrap();
    std::fs::create_dir_all(&failing).unwrap();
    support::html_oracle::apply_retention(&passing, true, Keep::Failed).unwrap();
    support::html_oracle::apply_retention(&failing, false, Keep::Failed).unwrap();
    assert!(!passing.exists());
    assert!(failing.exists());

    let all = root.path().join("all");
    std::fs::create_dir_all(&all).unwrap();
    support::html_oracle::apply_retention(&all, true, Keep::All).unwrap();
    assert!(all.exists());
}

#[test]
fn missing_fixture_corpus_has_a_clear_error() {
    let root = tempfile::tempdir().unwrap();
    let error = support::html_oracle::load_fixture_suite(root.path())
        .expect_err("missing fixture corpus should be reported");
    assert!(error.contains("core/index.json"));
    assert!(error.contains("local_needs/index.json"));
}

#[test]
#[ignore]
/// Runs all committed HTML oracle cases. A case passes when it is equal to its reference; the
/// rows of the gap tables ([`AllowList`]) allow what they name, and the report lists those cases
/// apart.
///
/// Set `HTML_ORACLE_ULTRA_BIN` to an alternate Ultra executable for fix branches.
fn html_oracle_exhaustive() {
    let fixture_root = fixture_root();
    let suite = fixture_suite();
    let keep = parse_keep(std::env::var("HTML_ORACLE_KEEP").ok().as_deref())
        .unwrap_or_else(|error| panic!("{error}"));
    let filter = std::env::var("HTML_ORACLE_FILTER").ok();
    let ultra_bin = selected_ultra_binary();
    let all_cases = suite
        .profiles
        .values()
        .flat_map(|document| document.cases.iter().cloned())
        .collect::<Vec<_>>();
    let reference_cases = all_cases
        .iter()
        .filter(|case| case.status == CaseStatus::ReferenceCrash)
        .map(|case| support::html_oracle::ReferenceCase {
            profile: case.profile.clone(),
            source_set: case.source_set.clone(),
            case_id: case.case_id.clone(),
            status: status_name(case.status).to_string(),
            exception_type: case.exception_type.clone(),
        })
        .collect::<Vec<_>>();
    let reference_platforms = suite
        .profiles
        .iter()
        .map(|(profile, document)| {
            let platform = document
                .profiles
                .get(profile)
                .expect("fixture profile should be present")
                .platform
                .clone();
            (profile.clone(), platform)
        })
        .collect::<BTreeMap<_, _>>();
    // Each profile's builds export SOURCE_DATE_EPOCH exactly when its ledger lists the shim.
    let source_date_epochs = suite
        .profiles
        .iter()
        .map(|(profile, document)| {
            let epoch = document
                .profiles
                .get(profile)
                .and_then(source_date_epoch_of)
                .map(str::to_string);
            (profile.clone(), epoch)
        })
        .collect::<BTreeMap<_, _>>();
    let source_date_epochs = Arc::new(source_date_epochs);
    let allow = Arc::new(AllowList::committed());
    let rows_of_no_case = allow.rows_of_no_case(&all_cases);
    let total_cases = all_cases.len();
    let excluded_cases = all_cases
        .iter()
        .filter(|case| case.status.is_excluded())
        .count();
    let reference_crash_cases = all_cases
        .iter()
        .filter(|case| case.status == CaseStatus::ReferenceCrash)
        .count();
    let jobs = all_cases
        .into_iter()
        .filter(|case| case.status.is_runnable())
        .filter(|case| {
            filter
                .as_deref()
                .is_none_or(|filter| case_key(case).contains(filter))
        })
        .collect::<Vec<_>>();
    if let Some(filter) = &filter {
        // A filter that selects only excluded or reference-crash cases would
        // otherwise produce an empty, green run.
        assert!(
            !jobs.is_empty(),
            "HTML_ORACLE_FILTER matched no runnable ledger case: {filter}"
        );
    }
    let run_root = canonical_run_root("runs");
    let worker_count = std::thread::available_parallelism()
        .map(|parallelism| parallelism.get())
        .unwrap_or(1)
        .min(jobs.len().max(1));
    let queue = Arc::new(Mutex::new(VecDeque::from(jobs)));
    let (sender, receiver) = mpsc::channel();
    let mut workers = Vec::new();
    for _ in 0..worker_count {
        let queue = Arc::clone(&queue);
        let sender = sender.clone();
        let run_root = run_root.clone();
        let fixture_root = fixture_root.clone();
        let source_date_epochs = Arc::clone(&source_date_epochs);
        let allow = Arc::clone(&allow);
        workers.push(std::thread::spawn(move || loop {
            let case = queue.lock().unwrap().pop_front();
            let Some(case) = case else {
                break;
            };
            let profile_root = fixture_root.join(&case.profile);
            let source_date_epoch = source_date_epochs
                .get(&case.profile)
                .and_then(Option::as_deref);
            let result = run_html_case(
                &case,
                &profile_root,
                &run_root,
                keep,
                source_date_epoch,
                &allow,
            );
            sender
                .send(result)
                .expect("report receiver should remain open");
        }));
    }
    drop(sender);
    let mut results = Vec::new();
    for result in receiver {
        results.push(result.unwrap_or_else(|error| panic!("HTML oracle case failed: {error}")));
    }
    for worker in workers {
        worker.join().expect("HTML oracle worker should not panic");
    }

    let (report, markdown) = build_report(&ReportInputs {
        total_cases,
        excluded_cases,
        reference_crash_cases,
        results: &results,
        reference_platforms: &reference_platforms,
        reference_cases: &reference_cases,
        ultra_bin: Some(&ultra_bin),
    });
    let report_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/html-oracle");
    let report_json = report_root.join("report.json");
    let report_markdown = report_root.join("report.md");
    fs::write(
        &report_json,
        serde_json::to_vec_pretty(&report).expect("report JSON serializes"),
    )
    .expect("write report.json");
    fs::write(&report_markdown, markdown).expect("write report.md");
    let mut failures = rows_of_no_case
        .iter()
        .map(|row| format!("no ledger holds a case for the row {row}"))
        .collect::<Vec<_>>();
    for result in &results {
        if let CaseOutcome::Failed(checks) = &result.outcome {
            failures.push(format!("{} fails", result.rerun_filter));
            failures.extend(checks.iter().cloned());
        }
    }
    if !failures.is_empty() {
        let details = serde_json::to_string_pretty(&report).unwrap_or_default();
        let details = format!("{}\n\n{details}", failures.join("\n"));
        panic!(
            "{}",
            bounded_assertion_message(&report_markdown, &report_json, &details)
        );
    }
}

/// What the exhaustive run allows: the rows of tests/html_page_gaps.tsv and of `KNOWN_AUX_GAPS`,
/// all of them with an open owner.
struct AllowList<'a> {
    page: Vec<PageGapRow>,
    aux: &'a [(&'a str, AuxComponent, &'a str)],
}

impl AllowList<'static> {
    fn committed() -> Self {
        check_aux_owners(KNOWN_AUX_GAPS).unwrap_or_else(|error| panic!("KNOWN_AUX_GAPS: {error}"));
        Self {
            page: parse_page_gaps(PAGE_GAPS)
                .unwrap_or_else(|error| panic!("tests/html_page_gaps.tsv: {error}")),
            aux: KNOWN_AUX_GAPS,
        }
    }
}

impl AllowList<'_> {
    /// The rows that name none of `cases` the gates run: no run would judge them.
    fn rows_of_no_case(&self, cases: &[CaseRecord]) -> Vec<String> {
        let keys = cases
            .iter()
            .filter(|case| case.status.runs_in_aux_gate())
            .map(case_key)
            .collect::<BTreeSet<_>>();
        let page = self
            .page
            .iter()
            .map(|row| (row.case.as_str(), page_row_name(row)));
        let aux = self.aux.iter().map(|row| (row.0, aux_row_name(row)));
        page.chain(aux)
            .filter(|(case, _)| !keys.contains(*case))
            .map(|(case, row)| format!("{case} {row}"))
            .collect()
    }

    /// The outcome of a build of `case` that ended with `diagnostics`. A case with rows is held
    /// to the gates' own checks, on its own: its mismatching components are those of its rows, a
    /// page its `Body` row exempts differs in nothing but the spans the row excuses, its code
    /// included, and the census gives its rows of `KNOWN_AUX_GAPS` their reasons.
    fn outcome(&self, case: &CaseRecord, diagnostics: &[Diagnostic]) -> CaseOutcome {
        let key = case_key(case);
        let page = self.page.iter().filter(|row| row.case == key);
        let page = page.cloned().collect::<Vec<_>>();
        let aux = self.aux.iter().filter(|row| row.0 == key);
        let aux = aux.copied().collect::<Vec<_>>();
        if page.is_empty() && aux.is_empty() {
            return if diagnostics.is_empty() {
                CaseOutcome::Passed
            } else {
                CaseOutcome::Failed(Vec::new())
            };
        }
        let cases = [GateCase::new(case.clone(), diagnostics.to_vec())];
        let mut failures = page_gate_failures(&cases, &page, &[]);
        failures.extend(aux_gate_failures(&cases, &aux));
        if !failures.is_empty() {
            return CaseOutcome::Failed(failures);
        }
        let page = page.iter().map(page_row_name);
        CaseOutcome::Allowed(page.chain(aux.iter().map(aux_row_name)).collect())
    }
}

/// A row of the page table without its case, as a report prints it.
fn page_row_name(row: &PageGapRow) -> String {
    format!(
        "tests/html_page_gaps.tsv: {}, {}, {}",
        row.component.name(),
        row.owner,
        row.features
    )
}

/// The same of a row of `KNOWN_AUX_GAPS`.
fn aux_row_name((_, component, reason): &(&str, AuxComponent, &str)) -> String {
    format!("KNOWN_AUX_GAPS: {component:?}, {reason}")
}

/// The Ultra executable, as an absolute path: cases run with the input
/// directory as the working directory, so a relative override must be
/// resolved against the test's own working directory first.
fn selected_ultra_binary() -> String {
    let selected = resolve_ultra_binary(
        std::env::var("HTML_ORACLE_ULTRA_BIN").ok().as_deref(),
        env!("CARGO_BIN_EXE_sphinx-ultra"),
    );
    let path = Path::new(&selected);
    if path.is_absolute() || path.components().count() == 1 {
        return selected;
    }
    std::env::current_dir()
        .map(|cwd| cwd.join(path).to_string_lossy().into_owned())
        .unwrap_or(selected)
}

/// The value of the `source_date_epoch=<n>` entry of a profile's determinism shims.
fn source_date_epoch_of(profile: &ProfileRecord) -> Option<&str> {
    profile
        .determinism_shims
        .iter()
        .find_map(|shim| shim.strip_prefix("source_date_epoch="))
}

/// Ultra's html build of one case, as both harnesses run it: quiet, its
/// warning stream written to `warnings_path`, and, like the reference
/// build, from the source directory, so cwd-relative paths in its output
/// are source-relative.
///
/// `Some(n)` sets `SOURCE_DATE_EPOCH=n` for the build; `None` removes it from the child's
/// environment, whatever the test process inherited. Callers pass `source_date_epoch_of` the
/// case's profile: a profile's references were built under the variable exactly when its
/// ledger lists the shim.
fn html_build_command(
    binary: &str,
    input_dir: &Path,
    output_dir: &Path,
    cache_dir: &Path,
    warnings_path: &Path,
    source_date_epoch: Option<&str>,
) -> Command {
    let mut command = Command::new(binary);
    command
        .current_dir(input_dir)
        .arg(input_dir)
        .arg(output_dir)
        .args(["-b", "html", "-d"])
        .arg(cache_dir)
        .arg("-q")
        .arg("-w")
        .arg(warnings_path);
    match source_date_epoch {
        Some(value) => command.env("SOURCE_DATE_EPOCH", value),
        None => command.env_remove("SOURCE_DATE_EPOCH"),
    };
    command
}

#[test]
fn the_build_command_exports_source_date_epoch_when_the_ledger_lists_the_shim() {
    let profile = |shims: &[&str]| -> ProfileRecord {
        serde_json::from_value(json!({
            "sphinx": "9.1.0", "docutils": "0.22.4", "platform": "linux", "needs_version": null,
            "needs_commit": null, "needs_tree": null, "lock_path": "tools/oracle_profiles/core/uv.lock",
            "lock_sha256": "0".repeat(64), "determinism_shims": shims,
        }))
        .unwrap()
    };
    assert_eq!(
        source_date_epoch_of(&profile(&[
            "uuid.uuid4=counter",
            "source_date_epoch=1700000000"
        ])),
        Some("1700000000")
    );
    assert_eq!(
        source_date_epoch_of(&profile(&["uuid.uuid4=counter"])),
        None
    );
    let exported = |epoch: Option<&str>| {
        let dir = Path::new("d");
        html_build_command("sphinx-ultra", dir, dir, dir, dir, epoch)
            .get_envs()
            .find(|(key, _)| key.to_str() == Some("SOURCE_DATE_EPOCH"))
            .map(|(_, value)| value.map(|value| value.to_string_lossy().into_owned()))
    };
    assert_eq!(
        exported(Some("1700000000")),
        Some(Some("1700000000".to_string()))
    );
    // Not listed: the variable is removed from the build, whatever the test process inherited.
    assert_eq!(exported(None), Some(None));
}

fn run_html_case(
    case: &CaseRecord,
    profile_root: &Path,
    run_root: &Path,
    keep: Keep,
    source_date_epoch: Option<&str>,
    allow: &AllowList<'_>,
) -> Result<CaseResult, String> {
    let run_dir = run_root
        .join(&case.profile)
        .join(&case.source_set)
        .join(&case.case_id);
    if run_dir.exists() {
        fs::remove_dir_all(&run_dir)
            .map_err(|error| format!("remove stale run {}: {error}", run_dir.display()))?;
    }
    let input_dir = run_dir.join("input");
    let expected_dir = run_dir.join("expected");
    let actual_dir = run_dir.join("actual");
    let cache_dir = run_dir.join("cache");
    let warnings_path = run_dir.join("actual-warnings.txt");
    let actual_needs_dir = run_dir.join("actual-needs");
    for directory in [
        &input_dir,
        &expected_dir,
        &actual_dir,
        &cache_dir,
        &actual_needs_dir,
    ] {
        fs::create_dir_all(directory)
            .map_err(|error| format!("create {}: {error}", directory.display()))?;
    }
    materialize_case_inputs(case, profile_root, &input_dir)?;
    let expected_tree = materialize_case_expected(case, profile_root, &expected_dir)?;
    fs::write(expected_dir.join("warnings.txt"), case.warnings.as_bytes())
        .map_err(|error| format!("write expected warnings: {error}"))?;

    let process = run_bounded(html_build_command(
        &selected_ultra_binary(),
        &input_dir,
        &actual_dir,
        &cache_dir,
        &warnings_path,
        source_date_epoch,
    ));
    let actual_status = process_status(&process);
    let mut diagnostics = if actual_status.is_some() {
        compare_trees(
            &expected_tree,
            &walk_tree(&actual_dir)?,
            Some(case.status),
            actual_status,
            Some(&input_dir),
        )
    } else {
        vec![process_diagnostic(&process)]
    };
    let actual_warnings = fs::read(&warnings_path).unwrap_or_default();
    diagnostics.extend(warning_diagnostics_with_roots(
        case.warnings.as_bytes(),
        &actual_warnings,
        None,
        Some(support::html_oracle::WarningRoots {
            source_root: Some(&input_dir),
            output_root: Some(&actual_dir),
            doctree_root: Some(&cache_dir),
            case_root: Some(&run_dir),
        }),
    ));
    let (needs_status, needs_diagnostics) = if case.needs_status.is_some() {
        run_needs_case(
            case,
            profile_root,
            &input_dir,
            &expected_dir,
            &actual_needs_dir,
            &run_dir,
        )?
    } else {
        (None, Vec::new())
    };
    diagnostics.extend(needs_diagnostics);
    diagnostics.sort_by(|left, right| {
        left.logical_path
            .cmp(&right.logical_path)
            .then_with(|| left.category.cmp(&right.category))
            .then_with(|| left.first_expected_line.cmp(&right.first_expected_line))
            .then_with(|| left.detail.cmp(&right.detail))
    });
    let outcome = allow.outcome(case, &diagnostics);
    let failed = matches!(outcome, CaseOutcome::Failed(_));
    let result = CaseResult {
        profile: case.profile.clone(),
        source_set: case.source_set.clone(),
        case_id: case.case_id.clone(),
        html_status: actual_status
            .map(status_name)
            .unwrap_or("io-error")
            .to_string(),
        exception_type: case.exception_type.clone(),
        needs_status: needs_status.map(status_name).map(str::to_string),
        outcome,
        run_dir: run_dir.to_string_lossy().into_owned(),
        rerun_filter: case_key(case),
        common_mismatch_count: 0,
        diagnostics,
    };
    fs::write(
        run_dir.join("result.json"),
        serde_json::to_vec_pretty(&result).map_err(|error| error.to_string())?,
    )
    .map_err(|error| format!("write result.json: {error}"))?;
    apply_retention(&run_dir, !failed, keep)?;
    Ok(result)
}

fn run_needs_case(
    case: &CaseRecord,
    profile_root: &Path,
    input_dir: &Path,
    expected_dir: &Path,
    actual_needs_dir: &Path,
    run_dir: &Path,
) -> Result<(Option<CaseStatus>, Vec<Diagnostic>), String> {
    let expected_status = case
        .needs_status
        .ok_or_else(|| format!("{} has no needs_status", case_key(case)))?;
    let mut expected_tree = BTreeMap::new();
    if let Some(record) = &case.needs_json {
        let bytes = read_record(record, profile_root)?;
        expected_tree.insert("needs.json".to_string(), bytes.clone());
        write_logical_file(&expected_dir.join("needs"), "needs.json", &bytes)?;
    }
    let needs_cache = run_dir.join("needs-cache");
    let needs_warnings = run_dir.join("actual-needs-warnings.txt");
    let mut command = Command::new(selected_ultra_binary());
    command
        .current_dir(input_dir)
        .arg(input_dir)
        .arg(actual_needs_dir)
        .args(["-b", "needs", "-D", "needs_reproducible_json=1", "-d"])
        .arg(&needs_cache)
        .arg("-q")
        .args(["-w"])
        .arg(&needs_warnings);
    let process = run_bounded(command);
    let actual_status = process_status(&process);
    let mut diagnostics = if let Some(actual_status) = actual_status {
        let actual_tree = walk_tree(actual_needs_dir)?;
        if let Some(diagnostic) = support::html_oracle::needs_builder_diagnostic(
            expected_status,
            actual_status,
            actual_tree.is_empty(),
        ) {
            vec![diagnostic]
        } else {
            compare_trees(
                &expected_tree,
                &actual_tree,
                Some(expected_status),
                Some(actual_status),
                Some(input_dir),
            )
        }
    } else {
        vec![process_diagnostic(&process)]
    };
    let actual_warnings = fs::read(&needs_warnings).unwrap_or_default();
    diagnostics.extend(warning_diagnostics_with_roots(
        case.needs_warnings
            .as_deref()
            .unwrap_or_default()
            .as_bytes(),
        &actual_warnings,
        None,
        Some(support::html_oracle::WarningRoots {
            source_root: Some(input_dir),
            output_root: Some(actual_needs_dir),
            doctree_root: Some(&needs_cache),
            case_root: Some(run_dir),
        }),
    ));
    Ok((actual_status, diagnostics))
}

#[test]
fn reference_crash_cases_run_in_the_aux_gate_and_stay_outside_r() {
    for status in [
        CaseStatus::Built,
        CaseStatus::BuildError,
        CaseStatus::ReferenceCrash,
    ] {
        assert!(status.runs_in_aux_gate(), "{status:?}");
    }
    for status in [CaseStatus::ExcludedNetwork, CaseStatus::ExcludedPlantuml] {
        assert!(!status.runs_in_aux_gate(), "{status:?}");
    }
    assert!(!CaseStatus::ReferenceCrash.is_runnable()); // R is unchanged
}

/// The ledger's `warnings` of the three reference-crash cases.
const DOCUTILS_0500: &str = "\n\n    ValueError: list.remove(x): x not in list\n";
const NUMFIG_RECORD: &str =
    "<SRCDIR>/a.rst:4: WARNING: image file not readable: pic.png [image.not_readable]\n";
const NUMFIG_REPORT: &str =
    "\n\n    TypeError: not all arguments converted during string formatting\n";
const TOCTREE_CIRCULAR: &str =
    "\nRecursion error!\n\n    RecursionError: maximum recursion depth exceeded\n";

#[test]
fn reference_crash_stream_rule() {
    let s = CRASH_SENTENCE;
    let numfig_on = format!("{NUMFIG_RECORD}{NUMFIG_REPORT}");
    for (reference, actual) in [
        (
            DOCUTILS_0500,
            format!("{DOCUTILS_0500}\n<SRCDIR>/index.rst:1: {s}"),
        ),
        (
            numfig_on.as_str(),
            format!("{numfig_on}\n<SRCDIR>/a.rst:7: {s}"),
        ),
        (TOCTREE_CIRCULAR, format!("{TOCTREE_CIRCULAR}\n{s}")), // no location: C24
    ] {
        assert!(
            reference_crash_stream_matches(reference, &actual),
            "{actual:?}"
        );
    }
    for (shape, reference, actual) in [
        (
            "no category line",
            TOCTREE_CIRCULAR,
            format!("\n\n    RecursionError: maximum recursion depth exceeded\n\n{s}"),
        ),
        ("no sentence", DOCUTILS_0500, DOCUTILS_0500.to_string()),
        (
            "one extra record",
            numfig_on.as_str(),
            format!(
                "{NUMFIG_RECORD}<SRCDIR>/b.rst:3: WARNING: extra\n{NUMFIG_REPORT}\n<SRCDIR>/a.rst:7: {s}"
            ),
        ),
        (
            "one record missing",
            numfig_on.as_str(),
            format!("{NUMFIG_REPORT}\n<SRCDIR>/a.rst:7: {s}"),
        ),
        (
            "the sentence twice",
            DOCUTILS_0500,
            format!("{DOCUTILS_0500}\n<SRCDIR>/index.rst:1: {s}{s}"),
        ),
        (
            "no empty line before the sentence",
            DOCUTILS_0500,
            format!("{DOCUTILS_0500}{s}"),
        ),
        (
            "an empty location",
            DOCUTILS_0500,
            format!("{DOCUTILS_0500}\n: {s}"),
        ),
        (
            "a line feed in the location",
            DOCUTILS_0500,
            format!("{DOCUTILS_0500}\na\nb: {s}"),
        ),
    ] {
        assert!(!reference_crash_stream_matches(reference, &actual), "{shape}");
    }
}

#[test]
fn reference_crash_diagnostics_hold_exit_status_and_stream() {
    let good = format!("{TOCTREE_CIRCULAR}\n{CRASH_SENTENCE}");
    assert!(
        reference_crash_diagnostics(TOCTREE_CIRCULAR, Some(2), Some(2), good.as_bytes(), None)
            .is_empty()
    );
    // Ultra builds the project: exit 0 and no report.
    let both = reference_crash_diagnostics(TOCTREE_CIRCULAR, Some(2), Some(0), b"", None);
    let shape: Vec<_> = both
        .iter()
        .map(|d| {
            (
                d.category.as_str(),
                d.logical_path.as_str(),
                aux_component_of(d),
            )
        })
        .collect();
    assert_eq!(
        shape,
        [
            ("status", "", Some(AuxComponent::ExitClass)),
            (
                "warning-crash-stream",
                "warnings",
                Some(AuxComponent::Warnings)
            ),
        ]
    );
    assert_eq!(both[1].expected, good);
    // Exit 1 is a failure too, and it is not the ledger's 2.
    let exit =
        reference_crash_diagnostics(TOCTREE_CIRCULAR, Some(2), Some(1), good.as_bytes(), None);
    assert_eq!(exit.len(), 1);
    assert_eq!(exit[0].category, "status");
}

#[test]
fn build_error_stream_forbids_the_crash_sentence() {
    let reference = "\nConfiguration error!\n\n    sphinx.errors.ConfigError: config directory doesn't contain a conf.py file (<SRCDIR>)\n";
    let with_sentence = format!("{reference}\n{CRASH_SENTENCE}");
    assert!(
        warning_diagnostics_with_roots(reference.as_bytes(), reference.as_bytes(), None, None)
            .is_empty()
    );
    assert!(!warning_diagnostics_with_roots(
        reference.as_bytes(),
        with_sentence.as_bytes(),
        None,
        None
    )
    .is_empty());
}

fn process_status(process: &ProcessOutput) -> Option<CaseStatus> {
    match process.status {
        ExitStatusKind::Success => Some(CaseStatus::Built),
        ExitStatusKind::BuildError(_) => Some(CaseStatus::BuildError),
        ExitStatusKind::Timeout | ExitStatusKind::SpawnError(_) | ExitStatusKind::IoError(_) => {
            None
        }
    }
}

fn process_diagnostic(process: &ProcessOutput) -> Diagnostic {
    let (category, detail) = match &process.status {
        ExitStatusKind::Timeout => ("timeout", "Ultra process exceeded the deadline".to_string()),
        ExitStatusKind::SpawnError(error) => ("spawn", error.clone()),
        ExitStatusKind::IoError(error) => ("io", error.clone()),
        ExitStatusKind::Success | ExitStatusKind::BuildError(_) => {
            ("process", "unexpected process status".to_string())
        }
    };
    Diagnostic {
        category: category.to_string(),
        logical_path: String::new(),
        first_expected_line: None,
        expected: String::new(),
        actual: format!("{}\n{}", process.stdout, process.stderr),
        detail,
    }
}

/// A page-gate diagnostic without its texts.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PageFinding {
    path: String,
    category: String,
    components: &'static [PageComponent],
    /// `first_differing_line` of the two texts, each line through `cap_line`.
    first_difference: Option<(usize, String, String)>,
    /// For a finding of `Body`: how the two bodies differ with their highlighted blocks blanked
    /// (`body_outside_highlighting`), as `difference_lines` prints it. `None` when they do not.
    outside_highlighting: Option<String>,
    /// For a finding of `Body`: how the two bodies differ with the highlighted blocks of every
    /// language without a ported lexer (`has_ported_lexer`) reduced to their text
    /// (`body_with_highlighted_text`), as `difference_lines` prints it. `None` when they do not.
    highlighted_text: Option<String>,
}

/// What the gates keep of one gate case's build.
#[derive(Debug)]
struct GateCase {
    case: CaseRecord,
    /// Every diagnostic `aux_component_of` claims, texts included.
    aux: Vec<Diagnostic>,
    /// One finding per diagnostic `page_component_of` claims.
    page: Vec<PageFinding>,
}

impl GateCase {
    /// What the gates keep of a build of `case` that ended with `diagnostics`.
    fn new(case: CaseRecord, diagnostics: Vec<Diagnostic>) -> Self {
        let page = page_findings(&diagnostics);
        let is_aux = |diagnostic: &Diagnostic| aux_component_of(diagnostic).is_some();
        let aux = diagnostics.into_iter().filter(is_aux).collect();
        Self { case, aux, page }
    }
}

/// The findings of the diagnostics `page_component_of` claims, in order.
fn page_findings(diagnostics: &[Diagnostic]) -> Vec<PageFinding> {
    diagnostics
        .iter()
        .filter_map(|diagnostic| {
            let components = page_component_of(diagnostic);
            let bodies_differ = |reduce: fn(&str) -> String| {
                components
                    .contains(&PageComponent::Body)
                    .then(|| reduced_difference(reduce, &diagnostic.expected, &diagnostic.actual))
                    .flatten()
            };
            (!components.is_empty()).then(|| PageFinding {
                path: diagnostic.logical_path.clone(),
                category: diagnostic.category.clone(),
                components,
                first_difference: capped_first_difference(&diagnostic.expected, &diagnostic.actual),
                outside_highlighting: bodies_differ(body_outside_highlighting),
                highlighted_text: bodies_differ(|page| {
                    body_with_highlighted_text(page, has_ported_lexer)
                }),
            })
        })
        .collect()
}

/// `first_differing_line`, each line through `cap_line`.
fn capped_first_difference(expected: &str, actual: &str) -> Option<(usize, String, String)> {
    first_differing_line(expected, actual)
        .map(|(line, expected, actual)| (line, cap_line(expected), cap_line(actual)))
}

/// How a failure message prints a first differing line.
fn difference_lines(difference: Option<&(usize, String, String)>) -> String {
    match difference {
        Some((line, expected, actual)) => format!(
            "        expected line {line}: {expected}\n        actual line {line}:   {actual}"
        ),
        None => "        only a final line break differs".to_string(),
    }
}

/// How the bodies of two pages differ under a reduction of their highlighted blocks; the line
/// numbers count from the body element's first line, a blanked block being one line.
fn reduced_difference(reduce: fn(&str) -> String, expected: &str, actual: &str) -> Option<String> {
    let expected = reduce(expected);
    let actual = reduce(actual);
    (expected != actual)
        .then(|| difference_lines(capped_first_difference(&expected, &actual).as_ref()))
}

/// The first finding of every mismatching `(case_key, component)`.
fn page_gate_observed(cases: &[GateCase]) -> BTreeMap<(String, PageComponent), &PageFinding> {
    let mut observed = BTreeMap::new();
    for gate_case in cases {
        let key = case_key(&gate_case.case);
        for finding in &gate_case.page {
            for &component in finding.components {
                observed.entry((key.clone(), component)).or_insert(finding);
            }
        }
    }
    observed
}

/// `target/html-oracle/<name>`, created and canonicalized: the binary prints
/// its canonicalized source directory, so the roots the warnings and
/// `searchindex.js` are normalized with must be canonical too.
fn canonical_run_root(name: &str) -> PathBuf {
    let run_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/html-oracle")
        .join(name);
    fs::create_dir_all(&run_root)
        .unwrap_or_else(|error| panic!("create {}: {error}", run_root.display()));
    run_root
        .canonicalize()
        .unwrap_or_else(|error| panic!("canonicalize {}: {error}", run_root.display()))
}

/// Every gate case, built once per test process, in ledger order (run root
/// `target/html-oracle/gate-runs`, P9): the core ledger's cases whose status
/// `runs_in_aux_gate`, on scoped worker threads. `html_oracle_aux_gate`,
/// `html_oracle_aux_census` and `html_oracle_page_gate` all read it, so a test
/// process builds each case once; a panic while building fails every reader.
fn gate_cases() -> &'static [GateCase] {
    static GATE_CASES: LazyLock<Vec<GateCase>> = LazyLock::new(run_gate_cases);
    &GATE_CASES
}

/// The cases the core ledger holds, by status: built, build-error and
/// reference-crash (T1b's ledger). A case the gates do not run differs from
/// nothing, so a case that leaves the ledger, or that is marked excluded,
/// must change these numbers.
const CORE_BUILT_CASES: usize = 1_687;
const CORE_BUILD_ERROR_CASES: usize = 1;
const CORE_REFERENCE_CRASH_CASES: usize = 3;

/// Checks the numbers of gate cases among the core ledger's.
fn check_gate_case_counts(cases: &[CaseRecord]) {
    let count = |status: CaseStatus| cases.iter().filter(|case| case.status == status).count();
    assert_eq!(
        [
            count(CaseStatus::Built),
            count(CaseStatus::BuildError),
            count(CaseStatus::ReferenceCrash),
        ],
        [
            CORE_BUILT_CASES,
            CORE_BUILD_ERROR_CASES,
            CORE_REFERENCE_CRASH_CASES,
        ],
        "the core ledger's built, build-error and reference-crash cases"
    );
}

/// The directory of the committed ledgers, one subdirectory per profile.
fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/html_oracle")
}

/// The directory of the core ledger, `index.json`, and its files.
fn core_profile_root() -> PathBuf {
    fixture_root().join("core")
}

/// The committed ledgers, loaded and validated once per test process: the
/// validation reads and hashes every file they name.
fn fixture_suite() -> &'static FixtureSuite {
    static SUITE: LazyLock<FixtureSuite> = LazyLock::new(|| {
        load_fixture_suite(&fixture_root())
            .unwrap_or_else(|error| panic!("committed HTML oracle ledgers must load: {error}"))
    });
    &SUITE
}

fn run_gate_cases() -> Vec<GateCase> {
    let profile_root = core_profile_root();
    let ledger = &fixture_suite().profiles["core"];
    let source_date_epoch = ledger
        .profiles
        .get("core")
        .and_then(source_date_epoch_of)
        .map(str::to_string);
    let cases = ledger
        .cases
        .iter()
        .filter(|case| case.status.runs_in_aux_gate())
        .cloned()
        .collect::<Vec<_>>();
    check_gate_case_counts(&cases);
    let run_root = canonical_run_root("gate-runs");
    let workers = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1)
        .min(cases.len().max(1));
    let next_case = AtomicUsize::new(0);
    let mut finished = std::thread::scope(|scope| {
        let handles = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut finished = Vec::new();
                    while let Some(case) = cases.get(next_case.fetch_add(1, Ordering::Relaxed)) {
                        let diagnostics = run_gate_case(
                            case,
                            &profile_root,
                            &run_root,
                            source_date_epoch.as_deref(),
                        )
                        .unwrap_or_else(|error| panic!("{}: {error}", case_key(case)));
                        // Texts are dropped here: only the aux diagnostics keep theirs.
                        finished.push((case_key(case), GateCase::new(case.clone(), diagnostics)));
                    }
                    finished
                })
            })
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("gate worker should not panic"))
            .collect::<BTreeMap<_, _>>()
    });
    cases
        .iter()
        .map(|case| {
            finished
                .remove(&case_key(case))
                .expect("every case was run")
        })
        .collect()
}

/// Runs one gate case under `run_root` and returns every diagnostic of its
/// build.
///
/// Leaner than `run_html_case`: only the case's inputs are materialized, the
/// expected files are read straight from the ledger's storage, no
/// `result.json` is written, and the case directory is deleted whatever the
/// outcome. It always runs the binary Cargo built for this test, never
/// `HTML_ORACLE_ULTRA_BIN`.
fn run_gate_case(
    case: &CaseRecord,
    profile_root: &Path,
    run_root: &Path,
    source_date_epoch: Option<&str>,
) -> Result<Vec<Diagnostic>, String> {
    let run_dir = run_root
        .join(&case.profile)
        .join(&case.source_set)
        .join(&case.case_id);
    if run_dir.exists() {
        fs::remove_dir_all(&run_dir)
            .map_err(|error| format!("remove stale run {}: {error}", run_dir.display()))?;
    }
    let outcome = build_gate_case(case, profile_root, &run_dir, source_date_epoch);
    let removed = fs::remove_dir_all(&run_dir)
        .map_err(|error| format!("remove {}: {error}", run_dir.display()));
    let diagnostics = outcome?;
    removed?;
    Ok(diagnostics)
}

/// Builds one gate case in `run_dir` and compares it with the ledger,
/// whatever the case's status: the exit code, the whole output tree (what a
/// build wrote before it ended) and the warning stream, a `reference-crash`
/// case's under the crash rule (O4). A build that times out, fails to spawn
/// or loses its pipes has no exit code and is its process diagnostic; its
/// tree is not read.
fn build_gate_case(
    case: &CaseRecord,
    profile_root: &Path,
    run_dir: &Path,
    source_date_epoch: Option<&str>,
) -> Result<Vec<Diagnostic>, String> {
    let input_dir = run_dir.join("input");
    let output_dir = run_dir.join("output");
    let cache_dir = run_dir.join("cache");
    let warnings_path = run_dir.join("warnings.txt");
    fs::create_dir_all(&input_dir)
        .map_err(|error| format!("create {}: {error}", input_dir.display()))?;
    materialize_case_inputs(case, profile_root, &input_dir)?;

    // The build `run_html_case` runs, so the two harnesses normalize the
    // same output.
    let process = run_bounded(html_build_command(
        env!("CARGO_BIN_EXE_sphinx-ultra"),
        &input_dir,
        &output_dir,
        &cache_dir,
        &warnings_path,
        source_date_epoch,
    ));
    let actual_exit_code = match process.status {
        ExitStatusKind::Success => Some(0),
        ExitStatusKind::BuildError(code) => Some(code),
        ExitStatusKind::Timeout | ExitStatusKind::SpawnError(_) | ExitStatusKind::IoError(_) => {
            None
        }
    };
    let roots = Some(support::html_oracle::WarningRoots {
        source_root: Some(&input_dir),
        output_root: Some(&output_dir),
        doctree_root: Some(&cache_dir),
        case_root: Some(run_dir),
    });
    // An absent warning file is an empty stream, as in `run_html_case`.
    let actual_warnings = read_if_present(&warnings_path)?.unwrap_or_default();
    let mut diagnostics = match actual_exit_code {
        Some(_) => {
            let expected = case
                .files
                .iter()
                .map(|record| {
                    Ok((
                        record.logical_path.clone(),
                        read_record(record, profile_root)?,
                    ))
                })
                .collect::<Result<BTreeMap<_, _>, String>>()?;
            compare_trees(
                &expected,
                &walk_tree(&output_dir)?,
                None,
                None,
                Some(&input_dir),
            )
        }
        None => vec![process_diagnostic(&process)],
    };
    if case.status == CaseStatus::ReferenceCrash {
        if actual_exit_code.is_some() {
            diagnostics.extend(reference_crash_diagnostics(
                &case.warnings,
                case.exit_code,
                actual_exit_code,
                &actual_warnings,
                roots,
            ));
        }
    } else {
        if actual_exit_code.is_some() {
            diagnostics.extend(exit_code_diagnostic(case.exit_code, actual_exit_code));
        }
        diagnostics.extend(warning_diagnostics_with_roots(
            case.warnings.as_bytes(),
            &actual_warnings,
            None,
            roots,
        ));
    }
    Ok(diagnostics)
}

fn read_if_present(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("read {}: {error}", path.display())),
    }
}

/// Holds the warning stream, exit code, `objects.inv` and `searchindex.js`
/// of every core case the aux gate runs (`CaseStatus::runs_in_aux_gate`) to
/// the oracle, strictly: the set of mismatching `(case_key, component)` pairs
/// must equal `KNOWN_AUX_GAPS`, and each row's reason must be the census's.
/// A reference-crash case's stream is held to the crash rule (O4). A task that
/// fixes a row deletes it; a new mismatch fails the gate.
#[test]
#[cfg_attr(
    windows,
    ignore = "oracle references are POSIX-spelled; Windows paths use backslashes"
)]
fn html_oracle_aux_gate() {
    let failures = aux_gate_failures(gate_cases(), KNOWN_AUX_GAPS);
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// The aux gate's two checks, a message for each that fails: the mismatching
/// `(case_key, component)` pairs are the rows of `table`, and each row's
/// reason is the census's.
fn aux_gate_failures(cases: &[GateCase], table: &[(&str, AuxComponent, &str)]) -> Vec<String> {
    let mut failures = Vec::new();
    let mut observed = BTreeMap::new();
    for gate_case in cases {
        for diagnostic in &gate_case.aux {
            let component = aux_component_of(diagnostic).expect("only aux diagnostics are kept");
            observed
                .entry((case_key(&gate_case.case), component))
                .or_insert_with(|| diagnostic.clone());
        }
    }
    let diff = aux_gate_diff(&observed.keys().cloned().collect(), table);
    if !diff.is_clean() {
        failures.push(aux_gate_failure(&diff, &observed, table));
    }
    let censuses = cases
        .iter()
        .flat_map(|gate_case| {
            aux_case_census(gate_case)
                .into_iter()
                .map(|(component, census)| {
                    ((case_key(&gate_case.case), component), census.reason())
                })
        })
        .collect::<BTreeMap<_, _>>();
    let wrong = rows_unlike_the_census(
        table
            .iter()
            .map(|(case, component, reason)| ((case.to_string(), *component), reason.to_string())),
        &censuses,
    );
    if !wrong.is_empty() {
        failures.push(format!(
            "KNOWN_AUX_GAPS is not what html_oracle_aux_census prints:\n{}",
            wrong.join("\n")
        ));
    }
    failures
}

/// Holds every output file of every core case the gates build to the oracle, strictly: the set
/// of mismatching `(case_key, component)` pairs must equal the rows of tests/html_page_gaps.tsv,
/// and each row's owner and features must be the census's. A `Body` row excuses nothing but the
/// `<span>` tags of highlighted blocks in a language without a ported lexer
/// (`page_gate_failures`). The gate reads the aux gate's builds (`gate_cases`); every output path
/// belongs to exactly one of the two gates (`page_component_of`).
#[test]
#[cfg_attr(
    windows,
    ignore = "oracle references are POSIX-spelled; Windows paths use backslashes"
)]
fn html_oracle_page_gate() {
    let rows = parse_page_gaps(PAGE_GAPS)
        .unwrap_or_else(|error| panic!("tests/html_page_gaps.tsv: {error}"));
    let failures = page_gate_failures(gate_cases(), &rows, KNOWN_HIGHLIGHT_TEXT_GAPS);
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));

    let profile_root = core_profile_root();
    let censuses = gate_cases()
        .iter()
        .flat_map(|gate_case| {
            page_case_census(gate_case, &profile_root)
                .into_iter()
                .map(|(component, census)| {
                    let row = format!("{}\t{}", census.owner(), census.features());
                    ((case_key(&gate_case.case), component), row)
                })
        })
        .collect::<BTreeMap<_, _>>();
    let wrong = rows_unlike_the_census(
        rows.iter().map(|row| {
            (
                (row.case.clone(), row.component),
                format!("{}\t{}", row.owner, row.features),
            )
        }),
        &censuses,
    );
    assert!(
        wrong.is_empty(),
        "tests/html_page_gaps.tsv is not what html_oracle_page_census writes:\n{}",
        wrong.join("\n")
    );
}

/// The page gate's three checks, a message for each that fails; none hides another's findings.
///
/// 1. The mismatching `(case_key, component)` pairs are the rows of the page table. A body no
///    row exempts is compared here, as a whole, and by neither of the other two.
/// 2. An exempted body equals the reference outside its highlighted blocks. No table excuses a
///    page from it.
/// 3. An exempted body equals the reference with the highlighted blocks of every language without
///    a ported lexer (`has_ported_lexer`) reduced to their text, except for the pages of
///    `text_rows` (`KNOWN_HIGHLIGHT_TEXT_GAPS`), which must be the pages that differ. This
///    reduction keeps the rest of the body, the other blocks with their spans too, so a page that
///    differs outside its blocks fails here as well, unless a row lists it: that row is why the
///    second check stands.
fn page_gate_failures(
    cases: &[GateCase],
    rows: &[PageGapRow],
    text_rows: &[(&str, &str, &str)],
) -> Vec<String> {
    let mut failures = Vec::new();
    let observed = page_gate_observed(cases);
    let diff = gate_diff(
        &observed.keys().cloned().collect(),
        rows.iter().map(|row| (row.case.clone(), row.component)),
    );
    if !diff.is_clean() {
        failures.push(page_gate_failure(&diff, &observed, rows));
    }
    let outside = pages_that_differ_outside_highlighting(cases, rows);
    if !outside.is_empty() {
        let mut message = "pages whose Body a row of tests/html_page_gaps.tsv exempts differ from \
             the reference outside their highlighted blocks, which no row excuses"
            .to_string();
        push_bounded_list(&mut message, "pages", outside.into_iter());
        failures.push(message);
    }
    let texts = pages_whose_highlighted_text_differs(cases, rows);
    let diff = gate_diff(
        &texts.keys().cloned().collect(),
        text_rows
            .iter()
            .map(|(case, page, _owner)| (case.to_string(), *page)),
    );
    if !diff.is_clean() {
        failures.push(text_gate_failure(&diff, &texts, text_rows));
    }
    failures
}

/// The findings of the cases whose `Body` a row exempts, each with its case's key.
fn findings_of_exempted_bodies<'a>(
    cases: &'a [GateCase],
    rows: &[PageGapRow],
) -> Vec<(String, &'a PageFinding)> {
    let exempt = rows
        .iter()
        .filter(|row| row.component == PageComponent::Body)
        .map(|row| row.case.as_str())
        .collect::<BTreeSet<_>>();
    cases
        .iter()
        .map(|gate_case| (case_key(&gate_case.case), &gate_case.page))
        .filter(|(key, _)| exempt.contains(key.as_str()))
        .flat_map(|(key, findings)| findings.iter().map(move |finding| (key.clone(), finding)))
        .collect()
}

/// The document pages whose `Body` a row exempts and whose bodies differ from the reference
/// outside their highlighted blocks, each with its case, its path and the first differing line.
fn pages_that_differ_outside_highlighting(cases: &[GateCase], rows: &[PageGapRow]) -> Vec<String> {
    findings_of_exempted_bodies(cases, rows)
        .into_iter()
        .filter_map(|(key, finding)| {
            let difference = finding.outside_highlighting.as_ref()?;
            Some(format!("    {key} {}\n{difference}", finding.path))
        })
        .collect()
}

/// The document pages whose `Body` a row exempts and whose bodies differ from the reference with
/// the highlighted blocks of languages without a ported lexer reduced to their text:
/// `(case_key, path)` and the first differing line.
fn pages_whose_highlighted_text_differs<'a>(
    cases: &'a [GateCase],
    rows: &[PageGapRow],
) -> BTreeMap<(String, &'a str), &'a str> {
    findings_of_exempted_bodies(cases, rows)
        .into_iter()
        .filter_map(|(key, finding)| {
            let difference = finding.highlighted_text.as_deref()?;
            Some(((key, finding.path.as_str()), difference))
        })
        .collect()
}

/// The rows of a gap table whose text besides the key (owner and features, or a reason) is not
/// the one the census gives, a line each. The keys themselves are `gate_diff`'s.
fn rows_unlike_the_census<C: Ord + std::fmt::Debug>(
    table: impl IntoIterator<Item = ((String, C), String)>,
    censuses: &BTreeMap<(String, C), String>,
) -> Vec<String> {
    table
        .into_iter()
        .filter_map(|(key, listed)| {
            let census = censuses.get(&key);
            let (case, component) = &key;
            (census != Some(&listed)).then(|| {
                format!("    {case} {component:?}: the table has {listed:?}, the census {census:?}")
            })
        })
        .collect()
}

/// The page gate's failure message: the counts, the regressions per
/// component, then three bounded lists, each regression with its first
/// finding, each fixed or duplicate pair with its table lines.
fn page_gate_failure(
    diff: &GateDiff<PageComponent>,
    first_findings: &BTreeMap<(String, PageComponent), &PageFinding>,
    rows: &[PageGapRow],
) -> String {
    let table_rows = |(case, component): &(String, PageComponent)| {
        rows.iter()
            .filter(|row| &row.case == case && row.component == *component)
            .map(|row| {
                format!(
                    "    {}\t{}\t{}\t{}",
                    row.case,
                    row.component.name(),
                    row.owner,
                    row.features
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut per_component = BTreeMap::<PageComponent, usize>::new();
    for (_, component) in &diff.regressions {
        *per_component.entry(*component).or_default() += 1;
    }
    let per_component = per_component
        .iter()
        .map(|(component, count)| format!("{} {count}", component.name()))
        .collect::<Vec<_>>();
    let mut message = format!(
        "the page mismatch set differs from tests/html_page_gaps.tsv: {} regressions, {} fixed \
         rows, {} duplicate rows\nregressions per component: {}",
        diff.regressions.len(),
        diff.fixed.len(),
        diff.duplicate_rows.len(),
        if per_component.is_empty() {
            "none".to_string()
        } else {
            per_component.join(", ")
        }
    );
    push_bounded_list(
        &mut message,
        "duplicate rows (list each case and component once)",
        diff.duplicate_rows.iter().map(table_rows),
    );
    push_bounded_list(
        &mut message,
        "regressions (not in tests/html_page_gaps.tsv)",
        diff.regressions.iter().map(|key| {
            let (case, component) = key;
            let finding = first_findings[key];
            let head = format!(
                "    {case} {}: {} {}",
                component.name(),
                finding.path,
                finding.category
            );
            format!(
                "{head}\n{}",
                difference_lines(finding.first_difference.as_ref())
            )
        }),
    );
    push_bounded_list(
        &mut message,
        "fixed (delete these rows)",
        diff.fixed.iter().map(table_rows),
    );
    message
}

/// The failure message of the page gate's text check: three bounded lists, each regression with
/// its first differing line, each fixed or duplicate page with its rows.
fn text_gate_failure(
    diff: &GateDiff<&str>,
    differences: &BTreeMap<(String, &str), &str>,
    table: &[(&str, &str, &str)],
) -> String {
    let table_rows = |(case, page): &(String, &str)| {
        table
            .iter()
            .filter(|(row_case, row_page, _)| row_case == case && row_page == page)
            .map(|(case, page, owner)| format!("    ({case:?}, {page:?}, {owner:?}),"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut message = format!(
        "of the pages whose Body a row of tests/html_page_gaps.tsv exempts, those that differ \
         from the reference with the highlighted blocks of languages without a ported lexer \
         reduced to their text are not KNOWN_HIGHLIGHT_TEXT_GAPS: {} regressions, {} fixed \
         rows, {} duplicate rows",
        diff.regressions.len(),
        diff.fixed.len(),
        diff.duplicate_rows.len()
    );
    push_bounded_list(
        &mut message,
        "duplicate rows (list each page once)",
        diff.duplicate_rows.iter().map(table_rows),
    );
    push_bounded_list(
        &mut message,
        "regressions (not in KNOWN_HIGHLIGHT_TEXT_GAPS)",
        diff.regressions
            .iter()
            .map(|key| format!("    {} {}\n{}", key.0, key.1, differences[key])),
    );
    push_bounded_list(
        &mut message,
        "fixed, or no Body row exempts the case (delete these rows)",
        diff.fixed.iter().map(table_rows),
    );
    message
}

/// The gate's failure message: three bounded lists, each regression with its
/// first diagnostic, each fixed or duplicate pair with its rows.
fn aux_gate_failure(
    diff: &AuxGateDiff,
    first_diagnostics: &BTreeMap<(String, AuxComponent), Diagnostic>,
    table: &[(&str, AuxComponent, &str)],
) -> String {
    let table_rows = |(case, component): &(String, AuxComponent)| {
        table
            .iter()
            .filter(|(row_case, row_component, _)| row_case == case && row_component == component)
            .map(|(case, component, reason)| {
                format!("    ({case:?}, AuxComponent::{component:?}, {reason:?}),")
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut message = format!(
        "the aux mismatch set differs from KNOWN_AUX_GAPS: {} regressions, {} fixed rows, \
         {} duplicate rows",
        diff.regressions.len(),
        diff.fixed.len(),
        diff.duplicate_rows.len()
    );
    push_bounded_list(
        &mut message,
        "duplicate rows (list each case and component once)",
        diff.duplicate_rows.iter().map(table_rows),
    );
    push_bounded_list(
        &mut message,
        "regressions (not in KNOWN_AUX_GAPS)",
        diff.regressions.iter().map(|key| {
            let (case, component) = key;
            let diagnostic = &first_diagnostics[key];
            let head = format!(
                "    {case} {component:?}: {} ({})",
                diagnostic.category, diagnostic.detail
            );
            let difference = capped_first_difference(&diagnostic.expected, &diagnostic.actual);
            format!("{head}\n{}", difference_lines(difference.as_ref()))
        }),
    );
    push_bounded_list(
        &mut message,
        "fixed (delete these rows)",
        diff.fixed.iter().map(table_rows),
    );
    message
}

fn push_bounded_list(
    message: &mut String,
    title: &str,
    items: impl ExactSizeIterator<Item = String>,
) {
    const MAX_ITEMS: usize = 60;
    let count = items.len();
    if count == 0 {
        return;
    }
    message.push_str(&format!("\n{title}: {count}"));
    for item in items.take(MAX_ITEMS) {
        message.push('\n');
        message.push_str(&item);
    }
    if count > MAX_ITEMS {
        message.push_str(&format!("\n    ... and {} more", count - MAX_ITEMS));
    }
}

fn cap_line(line: &str) -> String {
    const MAX_CHARS: usize = 240;
    if line.chars().count() <= MAX_CHARS {
        format!("{line:?}")
    } else {
        format!("{:?}...", line.chars().take(MAX_CHARS).collect::<String>())
    }
}

/// Prints the current aux mismatch set of every core case the aux gate runs
/// as `KNOWN_AUX_GAPS` rows, in table order. A row's reason lists the fix
/// families its diagnostics show and the latest task that fixes one of them;
/// both rows of a reference-crash case take the family of its crash
/// (`reference_crash_census`). A mismatch no family explains gets a
/// `?` family and a comment above its row, and fails the census once every
/// row is printed:
///
/// `cargo test --locked --test html_differential html_oracle_aux_census -- --ignored --nocapture`
#[test]
#[ignore]
fn html_oracle_aux_census() {
    let mut counts = BTreeMap::<AuxComponent, usize>::new();
    let mut unexplained_rows = 0;
    let mut table = String::new();
    for gate_case in gate_cases() {
        for (component, census) in aux_case_census(gate_case) {
            *counts.entry(component).or_default() += 1;
            if !census.unexplained.is_empty() {
                unexplained_rows += 1;
            }
            for note in &census.unexplained {
                for line in note.lines() {
                    table.push_str(&format!("    // ? {line}\n"));
                }
            }
            table.push_str(&format!(
                "    ({:?}, AuxComponent::{component:?}, {:?}),\n",
                case_key(&gate_case.case),
                census.reason()
            ));
        }
    }
    println!("    // Rows per component: {counts:?}\n{table}");
    assert_eq!(
        unexplained_rows, 0,
        "rows with a `?` family need a family the census does not know, \
         or a regression of a closed owner's work, to fix"
    );
}

/// The census of every component of one gate case that differs.
fn aux_case_census(gate_case: &GateCase) -> BTreeMap<AuxComponent, GapCensus> {
    let case = &gate_case.case;
    let mut by_component = BTreeMap::<AuxComponent, Vec<Diagnostic>>::new();
    for diagnostic in &gate_case.aux {
        let component = aux_component_of(diagnostic).expect("only aux diagnostics are kept");
        by_component
            .entry(component)
            .or_default()
            .push(diagnostic.clone());
    }
    by_component
        .into_iter()
        .map(|(component, diagnostics)| {
            let census = match component {
                AuxComponent::Warnings | AuxComponent::ExitClass
                    if case.status == CaseStatus::ReferenceCrash =>
                {
                    reference_crash_census(case)
                }
                AuxComponent::Warnings => warning_census(case, &diagnostics),
                AuxComponent::ExitClass => {
                    GapCensus::unattributed(diagnostics.iter().map(|diagnostic| {
                        format!("{}: {}", diagnostic.category, diagnostic.detail)
                    }))
                }
                AuxComponent::ObjectsInv => inventory_census(&diagnostics),
                AuxComponent::SearchIndex => searchindex_census(&diagnostics),
            };
            (component, census)
        })
        .collect()
}

/// Writes the page gate's table to target/html-oracle/page-census.tsv: one row per
/// mismatching `(case_key, component)` of a core case, its owner and features by
/// `page_census` (a finding of two components joins both rows). It prints the row count, the
/// rows per component and owner, the rows per owner and one `?` line per difference no rule
/// explains, then fails if there is one. tests/html_page_gaps.tsv is a copy of its output:
///
/// `cargo test --locked --test html_differential html_oracle_page_census -- --ignored --nocapture`
#[test]
#[ignore]
fn html_oracle_page_census() {
    let profile_root = core_profile_root();
    let mut rows = BTreeMap::<(String, PageComponent), PageCensus>::new();
    for gate_case in gate_cases() {
        for (component, census) in page_case_census(gate_case, &profile_root) {
            rows.insert((case_key(&gate_case.case), component), census);
        }
    }

    let mut table = format!("{PAGE_GAPS_HEADER}\n");
    // An unexplained row's owner "?" sorts after every name of GAP_OWNERS.
    let rank = |owner: &str| {
        GAP_OWNERS
            .iter()
            .position(|known| *known == owner)
            .unwrap_or(GAP_OWNERS.len())
    };
    let mut per_component = BTreeMap::<(PageComponent, usize), (&str, usize)>::new();
    let mut per_owner = BTreeMap::<usize, (&str, usize)>::new();
    let mut unexplained = Vec::new();
    for ((case, component), census) in &rows {
        let owner = census.owner();
        table.push_str(&format!(
            "{case}\t{}\t{owner}\t{}\n",
            component.name(),
            census.features()
        ));
        per_component
            .entry((*component, rank(owner)))
            .or_insert((owner, 0))
            .1 += 1;
        per_owner.entry(rank(owner)).or_insert((owner, 0)).1 += 1;
        for note in &census.unexplained {
            unexplained.push(format!("? {case} {}: {note}", component.name()));
        }
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("html-oracle")
        .join("page-census.tsv");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .unwrap_or_else(|error| panic!("create {}: {error}", parent.display()));
    }
    fs::write(&path, &table).unwrap_or_else(|error| panic!("write {}: {error}", path.display()));

    println!("rows: {}", rows.len());
    for ((component, _), (owner, count)) in &per_component {
        println!("{} {owner} {count}", component.name());
    }
    for (owner, count) in per_owner.values() {
        println!("owner {owner} {count}");
    }
    for line in &unexplained {
        println!("{line}");
    }
    assert!(
        unexplained.is_empty(),
        "{} differences no census rule explains; the controller rules their tag and owner, \
         or a regression of a closed owner's work, to fix",
        unexplained.len()
    );
}

/// The census of every page component of one gate case that differs. The references are read
/// only for a case with a finding.
fn page_case_census(
    gate_case: &GateCase,
    profile_root: &Path,
) -> BTreeMap<PageComponent, PageCensus> {
    if gate_case.page.is_empty() {
        return BTreeMap::new();
    }
    let inputs =
        census_inputs(&gate_case.case, profile_root).unwrap_or_else(|error| panic!("{error}"));
    let mut by_component = BTreeMap::<PageComponent, Vec<&PageFinding>>::new();
    for finding in &gate_case.page {
        for &component in finding.components {
            by_component.entry(component).or_default().push(finding);
        }
    }
    by_component
        .into_iter()
        .map(|(component, findings)| (component, page_census(component, &findings, &inputs)))
        .collect()
}

/// The page gate's table: one row per mismatching `(case_key, component)` of
/// a core case. `html_oracle_page_census` writes it; a change that fixes a row
/// deletes its line.
const PAGE_GAPS: &str = include_str!("html_page_gaps.tsv");

/// The header line of tests/html_page_gaps.tsv.
const PAGE_GAPS_HEADER: &str = "case\tcomponent\towner\tfeatures";

/// One row of tests/html_page_gaps.tsv.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PageGapRow {
    case: String,
    component: PageComponent,
    owner: String,
    features: String,
}

/// Reads tests/html_page_gaps.tsv: the header line, then rows of exactly four
/// non-empty tab-separated fields, the component a `PageComponent` name and
/// the owner a name of `GAP_OWNERS` that is open. An error names the 1-based
/// line.
fn parse_page_gaps(text: &str) -> Result<Vec<PageGapRow>, String> {
    let mut lines = text.lines();
    match lines.next() {
        Some(header) if header == PAGE_GAPS_HEADER => {}
        Some(header) => {
            return Err(format!(
                "line 1: the header is {header:?}, not {PAGE_GAPS_HEADER:?}"
            ))
        }
        None => return Err(format!("the header {PAGE_GAPS_HEADER:?} is missing")),
    }
    lines
        .enumerate()
        .map(|(index, line)| {
            let number = index + 2;
            let fields = line.split('\t').collect::<Vec<_>>();
            let [case, component, owner, features] = fields[..] else {
                return Err(format!(
                    "line {number}: {} fields, not 4: {line:?}",
                    fields.len()
                ));
            };
            if [case, component, owner, features]
                .iter()
                .any(|field| field.is_empty())
            {
                return Err(format!("line {number}: an empty field: {line:?}"));
            }
            let component = PageComponent::parse(component)
                .ok_or_else(|| format!("line {number}: unknown component {component:?}"))?;
            if !GAP_OWNERS.contains(&owner) {
                return Err(format!("line {number}: unknown owner {owner:?}"));
            }
            if is_closed(owner) {
                return Err(format!(
                    "line {number}: {case} {}: {}",
                    component.name(),
                    closed_owner_error(owner)
                ));
            }
            Ok(PageGapRow {
                case: case.to_string(),
                component,
                owner: owner.to_string(),
                features: features.to_string(),
            })
        })
        .collect()
}

/// The owners of gap rows in the order their tasks land: a row is owned by
/// the latest task that fixes one of its families. The owners before
/// `FIRST_OPEN_OWNER` are closed; their names stay for the order.
const GAP_OWNERS: &[&str] = &[
    "5a-T3",
    "5a-T4",
    "5a-T5a",
    "5a-T5b",
    "5a-T5c",
    "5a-T6",
    "5a-T7",
    "5a-T8",
    "5a-T9a",
    "5a-T9b",
    "5a-T9c",
    "5a-T10",
    "5a-T11",
    "5a-T12",
    "5a-T13a",
    "5a-T13b",
    "5a-T14",
    "5a-T15",
    "5a-T16a",
    "5a-T16b",
    "5a-T17a",
    "5a-T17b",
    "5a-T17c",
    "5a-T18a",
    "5a-T18b",
    "5a-T18c",
    "5b-T1a",
    "5b-T1b",
    "5b-T1c",
    "5b-T1d",
    "5b-T2a",
    "5b-T2b",
    "5b-T3",
    "5b-T4",
    "5b-T5",
    "5b-T6",
    "5b-T7",
    "5b-T8a",
    "5b-T8b",
    "5b-T9",
    "5b-T10a",
    "5b-T10b",
    "5b-T10c",
    "5b-T11",
    "5b-T12a",
    "5b-T12b",
    "5b-T12b2",
    "5b-T12c",
    "5b-T13",
    "5b-T14",
    "5b-T15a",
    "5b-T15b",
    "5b-T16a",
    "5b-T16b",
    "5b-T17",
    "5b-T18a",
    "5b-T18b",
    "5b-T19",
    "5b-T30a",
    "5b-T20",
    "5b-T21",
    "5b-T22",
    "5b-T23",
    "5b-T24",
    "5b-T25b",
    "5b-T25a",
    "5b-T25c",
    "5b-T26",
    "5b-T27",
    "5b-T28",
    "5b-T29",
    "5b-T30b",
    "5b-T31",
    "5b-T32",
    "5b-T33",
    "5b-T34",
    "5b-T35",
    "5b-T36",
    "5b-T37",
    "5b-T38",
    "5b-T39",
    "5b-T41",
    "5b-T42",
    "M5 (c/cpp domains)",
    "5c",
    "post-5b (lexers)",
];

/// The first owner of `GAP_OWNERS` whose task is open: every owner before it
/// is closed. A row of a gap table with a closed owner would list a
/// regression of finished work, so the tables refuse it and the censuses
/// leave such a difference unexplained. The pull request that closes tasks
/// moves this name on.
const FIRST_OPEN_OWNER: &str = "M5 (c/cpp domains)";

/// The place of `owner` in `GAP_OWNERS`.
fn owner_rank(owner: &str) -> usize {
    GAP_OWNERS
        .iter()
        .position(|known| *known == owner)
        .unwrap_or_else(|| panic!("unknown gap owner {owner:?}"))
}

/// Whether the task of `owner` is done.
fn is_closed(owner: &str) -> bool {
    owner_rank(owner) < owner_rank(FIRST_OPEN_OWNER)
}

/// The error of a table row whose owner is closed, after the row's name.
fn closed_owner_error(owner: &str) -> String {
    format!(
        "the owner {owner:?} is closed: its work is done, so this difference is a regression to \
         fix, not a row to list"
    )
}

/// The note of a difference that a closed owner's rule matches.
fn closed_rule_note(difference: &str, fix: GapFix) -> String {
    format!(
        "{difference} (the rule {} names the closed owner {})",
        fix.family, fix.owner
    )
}

/// Checks the owner of every row of `KNOWN_AUX_GAPS`: a name of
/// `GAP_OWNERS` that is open, and no `?` family, which the census prints for
/// a row it explains in part. An error names the row.
fn check_aux_owners(table: &[(&str, AuxComponent, &str)]) -> Result<(), String> {
    for (case, component, reason) in table {
        let (families, owner) = reason
            .rsplit_once(": ")
            .ok_or_else(|| format!("{case} {component:?}: no owner in {reason:?}"))?;
        if !GAP_OWNERS.contains(&owner) {
            return Err(format!("{case} {component:?}: unknown owner {owner:?}"));
        }
        if is_closed(owner) {
            return Err(format!(
                "{case} {component:?}: {}",
                closed_owner_error(owner)
            ));
        }
        if families.split('+').any(|family| family == "?") {
            return Err(format!(
                "{case} {component:?}: an unexplained difference in {reason:?}"
            ));
        }
    }
    Ok(())
}

/// One fix family of a gap row and the task that fixes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct GapFix {
    family: &'static str,
    owner: &'static str,
}

const fn gap_fix(family: &'static str, owner: &'static str) -> GapFix {
    GapFix { family, owner }
}

/// What the census learned about one `(case, component)` mismatch.
#[derive(Debug, Default)]
struct GapCensus {
    fixes: BTreeSet<GapFix>,
    /// Differences no family explains, printed above the row.
    unexplained: Vec<String>,
}

impl GapCensus {
    /// A census that attributes these differences to no family.
    fn unattributed(notes: impl IntoIterator<Item = String>) -> Self {
        Self {
            fixes: BTreeSet::new(),
            unexplained: notes.into_iter().collect(),
        }
    }

    /// Gives `difference` to the rule `fix`, or leaves it unexplained when the
    /// rule's owner is closed.
    fn explain(&mut self, fix: GapFix, difference: &str) {
        if is_closed(fix.owner) {
            self.unexplained.push(closed_rule_note(difference, fix));
        } else {
            self.fixes.insert(fix);
        }
    }

    /// `"<families>: <owner>"`, the families in `F1`…`F19`, `INV:`, `SI:`
    /// order, a `?` family for anything unexplained.
    fn reason(&self) -> String {
        let mut families = self.fixes.iter().map(|fix| fix.family).collect::<Vec<_>>();
        if !self.unexplained.is_empty() {
            families.push("?");
        }
        families.sort_by_key(|family| family_sort_key(family));
        families.dedup();
        let owner = self
            .fixes
            .iter()
            .map(|fix| fix.owner)
            .max_by_key(|owner| owner_rank(owner))
            .unwrap_or("?");
        format!("{}: {owner}", families.join("+"))
    }
}

/// Sorts `F2` before `F10` and `F8` before `F8b`, and the `F` families
/// before `INV:` and `SI:` causes.
fn family_sort_key(family: &str) -> (bool, u32, &str) {
    let numbered = family
        .strip_prefix('F')
        .map(|rest| {
            rest.split_at(
                rest.find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(rest.len()),
            )
        })
        .and_then(|(number, suffix)| Some((number.parse().ok()?, suffix)));
    match numbered {
        Some((number, suffix)) => (false, number, suffix),
        None => (true, 0, family),
    }
}

/// `[docutils]` records that the HTML writer creates, by message, with that
/// family. The writer prints them since 5b-T25c; the rule stays so that the
/// census names a regression of it. Every other `[docutils]` record is one the
/// parser creates, which the reporter channel prints since T8 (F1), or one a
/// ported transform creates (`Transitions`' since T9c, F7; the
/// hyperlink-target transforms' since T10, F4's `Unknown target name`,
/// `Anonymous hyperlink mismatch` and `Indirect hyperlink target`;
/// Substitutions' and Footnotes' since T11, F4's `Undefined substitution
/// referenced` and `Too many … footnote references`): a record one side alone
/// prints is unexplained.
const REPORTER_MESSAGE_FIXES: &[(&str, GapFix)] =
    &[("Cannot scale image!", gap_fix("F8", "5b-T25c"))];

/// Logger records by message, each with its family and the task that prints
/// it. Ultra does not print one family: the c and cpp domains' `resolve_xref`
/// records of a cross-reference their declaration parsers reject (F19), with
/// the parsers' error trees; both domains are M5's. The others it prints, and
/// their rules stay so that the census names a regression: the configuration
/// error (F9), the image size's (F8), the highlighter's (F13), the static and
/// extra path checks' (F14), the theme option check's (F15), the sidebar
/// pattern check's (F16), the sidebar toctree's per-page copies of an untitled
/// entry's record (F17; the multiset diff of `warning_record_diff` leaves them
/// on the expected side) and the `epub_copyright` type check a list `copyright`
/// meets under `SOURCE_DATE_EPOCH` (F18). Records without a rule: the
/// unreferenced-footnote warning (`[ref.footnote]`, F6) is printed since
/// T11, the image collector's `image file not readable` (F3) since T13a,
/// and the citation and math domains' `Citation [X] is not referenced.`
/// and `citation not found` (F6) and `equation not found` (F10) since
/// T13b.
const MISSING_LOGGER_FIXES: &[(&str, GapFix)] = &[
    ("Configuration error!", gap_fix("F9", "5a-T3")),
    ("Could not obtain image size. ", gap_fix("F8", "5b-T25c")),
    ("[misc.highlighting_failure]", gap_fix("F13", "5b-T38")),
    ("html_extra_path entry ", gap_fix("F14", "5b-T12c")),
    ("html_static_path entry ", gap_fix("F14", "5b-T12c")),
    ("unsupported theme option ", gap_fix("F15", "5b-T12b")),
    (
        " matches two patterns in html_sidebars: ",
        gap_fix("F16", "5b-T18b"),
    ),
    (
        "that doesn't have a title: no link will be generated",
        gap_fix("F17", "5b-T28"),
    ),
    (
        "The config value `epub_copyright' has type ",
        gap_fix("F18", "5b-T10c"),
    ),
    (
        "Unparseable C cross-reference: ",
        gap_fix("F19", "M5 (c/cpp domains)"),
    ),
    (
        "Unparseable C++ cross-reference: ",
        gap_fix("F19", "M5 (c/cpp domains)"),
    ),
];

/// The messages of the M1 directive and role validators
/// (`src/directives/validation/`), which Sphinx never prints (F2).
const M1_VALIDATION_MESSAGES: &[&str] = &[
    r"Unknown option '.*'( for \S+ directive)?",
    r"\S+ option should not have a value",
    r"\S+ is not a valid length: '.*'",
    r"Invalid alignment: .*",
    r"Unusual image extension: .*",
    r"Scale must be a number",
    r"(Image|Include file|Literalinclude file) path cannot be empty",
    r"Unmatched braces in math (content|expression)",
    r"\S+ directive (requires .*|has no content|is empty)",
    r"\S+( \S+)? role (requires .*|should .*)",
    r"Abbreviations typically contain uppercase letters",
    r"Command contains potentially dangerous characters",
    r"Document reference should not include file extension",
    r"Download target has no file extension",
    r"File path contains invalid characters",
    r"Unusual file type for download: .*",
    r"Use &amp; for literal ampersand in GUI labels",
];

/// The families of a `Warnings` mismatch, record by record: each record only
/// one side prints is matched against the message families. A node-located
/// record printed with its included file's relative path (`part.rst:6` for
/// `<SRCDIR>/part.rst:6`, F8b) is fixed since T14, so one now is unexplained.
fn warning_census(case: &CaseRecord, diagnostics: &[Diagnostic]) -> GapCensus {
    static M1: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!("^({})$", M1_VALIDATION_MESSAGES.join("|"))).expect("valid pattern")
    });

    let (expected_only, actual_only) = match warning_record_diff(case, diagnostics) {
        Ok(records) => records,
        Err(note) => return GapCensus::unattributed([note]),
    };
    let mut census = GapCensus::default();
    for record in &expected_only {
        let message = warning_record_message(record).unwrap_or(record);
        let difference = format!("expected only: {message}");
        match expected_only_fix(record) {
            Some(fix) => census.explain(fix, &difference),
            None => census.unexplained.push(difference),
        }
    }
    for record in &actual_only {
        let message = warning_record_message(record).unwrap_or(record);
        let difference = format!("actual only: {record}");
        if M1.is_match(message) {
            census.explain(gap_fix("F2", "5a-T3"), &difference);
        } else {
            census.unexplained.push(difference);
        }
    }
    census
}

/// The family of a record only the reference prints: a `[docutils]` record by
/// `REPORTER_MESSAGE_FIXES`, then any record by `MISSING_LOGGER_FIXES`, each
/// by the first pattern the record contains.
fn expected_only_fix(record: &str) -> Option<GapFix> {
    REPORTER_MESSAGE_FIXES
        .iter()
        .find(|(pattern, _)| record.ends_with(" [docutils]") && record.contains(pattern))
        .or_else(|| {
            MISSING_LOGGER_FIXES
                .iter()
                .find(|(pattern, _)| record.contains(pattern))
        })
        .map(|(_, fix)| *fix)
}

/// The warning records only one side prints, `(expected_only, actual_only)`.
///
/// The actual stream is rebuilt from the case's expected stream and its
/// positional `warning-*-line` diagnostics; it splits into records at every
/// line that opens one (`[<location>: ]WARNING|ERROR|CRITICAL: …`), and the
/// lines before the first such line (a fatal report) form one record.
fn warning_record_diff(
    case: &CaseRecord,
    diagnostics: &[Diagnostic],
) -> Result<(Vec<String>, Vec<String>), String> {
    let normalized = case.warnings.replace("\r\n", "\n").replace('\r', "\n");
    let expected = normalized.lines().collect::<Vec<_>>();
    let mut at_line = BTreeMap::new();
    for diagnostic in diagnostics {
        let line = diagnostic
            .first_expected_line
            .filter(|_| diagnostic.category.starts_with("warning-"))
            .ok_or_else(|| format!("{} is not a line diagnostic", diagnostic.category))?;
        if diagnostic.category != "warning-extra-line"
            && expected.get(line - 1) != Some(&diagnostic.expected.as_str())
        {
            return Err(format!("expected line {line} is not the ledger's"));
        }
        at_line.insert(line, diagnostic);
    }
    let lines_of = |category: &str| {
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.category == category)
            .count()
    };
    let actual_len =
        expected.len() + lines_of("warning-extra-line") - lines_of("warning-missing-line");
    let actual = (1..=actual_len)
        .map(|line| match at_line.get(&line) {
            Some(diagnostic) => Ok(diagnostic.actual.as_str()),
            None => expected
                .get(line - 1)
                .copied()
                .ok_or_else(|| format!("actual line {line} cannot be rebuilt")),
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut balance = BTreeMap::<String, isize>::new();
    for record in warning_records(&expected) {
        *balance.entry(record).or_default() += 1;
    }
    for record in warning_records(&actual) {
        *balance.entry(record).or_default() -= 1;
    }
    let mut expected_only = Vec::new();
    let mut actual_only = Vec::new();
    for (record, count) in balance {
        let side = if count > 0 {
            &mut expected_only
        } else {
            &mut actual_only
        };
        side.extend(std::iter::repeat_n(record, count.unsigned_abs()));
    }
    if expected_only.is_empty() && actual_only.is_empty() {
        return Err("both streams hold the same records in another order".to_string());
    }
    Ok((expected_only, actual_only))
}

/// Splits a warning stream into records, each a line that opens one and its
/// continuation lines; lines before the first record (a fatal report) form
/// one record.
fn warning_records(lines: &[&str]) -> Vec<String> {
    let mut records = Vec::<Vec<&str>>::new();
    for &line in lines {
        match records.last_mut() {
            Some(record) if warning_record_message(line).is_none() => record.push(line),
            _ => records.push(vec![line]),
        }
    }
    records
        .into_iter()
        .map(|record| record.join("\n"))
        .collect()
}

/// The message of a line that opens a warning record,
/// `[<location>: ]WARNING|ERROR|CRITICAL: <message>`.
fn warning_record_message(line: &str) -> Option<&str> {
    static RECORD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:\S+?(?::\d*)?: )?(?:WARNING|ERROR|CRITICAL): (.*)").expect("valid pattern")
    });
    RECORD
        .captures(line)
        .and_then(|captures| captures.get(1))
        .map(|message| message.as_str())
}

/// The causes of an `objects.inv` mismatch, told by each record
/// only one side holds or holds differently. The two the census knew, a
/// title's dangling reference kept as its raw source (`INV:word_`) and a
/// label PropagateTargets or IndirectHyperlinks changes
/// (`INV:target-transforms`), are fixed since T10. Two causes are known
/// now: an inventory whose differing lines are all its `# Project: ` header
/// (`INV:project`, the project name a build without `project` gets, 5b-T10b),
/// and an anonymous label only the reference lists (`INV:anon-label`, a
/// `std:label` record whose display name is `-`: the label of a target its
/// directive dropped, which Sphinx's standard domain still collects from the
/// document's names at read time, 5b-T1c). That cause reads only the
/// display name, so it has a limit: a titled label whose title equals its
/// name also prints the display name `-`, and its missing record is taken for
/// this cause. Both owners are closed, so a mismatch of either cause is
/// unexplained too, with a note that names the cause: a regression to fix.
/// Every other mismatch is unexplained without one.
fn inventory_census(diagnostics: &[Diagnostic]) -> GapCensus {
    let mut census = GapCensus::default();
    for diagnostic in diagnostics {
        let difference = format!(
            "{}: expected {:?}, actual {:?}",
            diagnostic.category, diagnostic.expected, diagnostic.actual
        );
        if only_project_lines_differ(&diagnostic.expected, &diagnostic.actual) {
            census.explain(gap_fix("INV:project", "5b-T10b"), &difference);
        } else if diagnostic.category == "inventory-missing-record"
            && diagnostic
                .expected
                .split_once(" std:label ")
                .is_some_and(|(_, rest)| rest.ends_with(" -"))
        {
            census.explain(gap_fix("INV:anon-label", "5b-T1c"), &difference);
        } else {
            census.unexplained.push(difference);
        }
    }
    census
}

/// Whether two inventory texts differ, and every line that differs, on both
/// sides, starts with `# Project: `.
fn only_project_lines_differ(expected: &str, actual: &str) -> bool {
    let expected = expected.lines().collect::<Vec<_>>();
    let actual = actual.lines().collect::<Vec<_>>();
    let mut differing = (0..expected.len().max(actual.len()))
        .filter(|&line| expected.get(line) != actual.get(line))
        .peekable();
    differing.peek().is_some()
        && differing.all(|line| {
            [expected.get(line), actual.get(line)]
                .iter()
                .all(|side| side.is_some_and(|text| text.starts_with("# Project: ")))
        })
}

/// The reference-crash cases the aux gate runs since 5b-T2a, by the ledger's `exception_type`:
/// the task that models each crash (C8 rows 1 and 3).
const REFERENCE_CRASH_FIXES: &[(&str, GapFix)] = &[
    (
        "builtins.RecursionError",
        gap_fix("CRASH:toctree-cycle", "5b-T18a"),
    ),
    (
        "builtins.TypeError",
        gap_fix("CRASH:numfig-format", "5b-T26"),
    ),
];

/// The census of both components of a reference-crash case: the family of
/// its crash by `REFERENCE_CRASH_FIXES`; a crash no row names is unexplained.
fn reference_crash_census(case: &CaseRecord) -> GapCensus {
    let exception_type = case.exception_type.as_deref().unwrap_or_default();
    let difference = format!("reference crash {exception_type}");
    match REFERENCE_CRASH_FIXES
        .iter()
        .find(|(known, _)| *known == exception_type)
    {
        Some((_, fix)) => {
            let mut census = GapCensus::default();
            census.explain(*fix, &difference);
            census
        }
        None => GapCensus::unattributed([difference]),
    }
}

/// The causes of a `searchindex.js` mismatch. The ones
/// the census knew are fixed: a section anchor the label PropagateTargets
/// moves onto it (`SI:propagate-targets`) and a reference the 440, 460 or
/// 850 transforms keep as its raw source (`SI:word_`) since T10, a
/// substitution reference indexed by its name (`SI:substitutions`) and a
/// footnote reference kept as its raw source (`SI:footnote-refs`) since
/// T11: every mismatch is now unexplained.
fn searchindex_census(diagnostics: &[Diagnostic]) -> GapCensus {
    GapCensus::unattributed(diagnostics.iter().map(|diagnostic| {
        format!(
            "{}: {}: expected {:?}, actual {:?}",
            diagnostic.category, diagnostic.detail, diagnostic.expected, diagnostic.actual
        )
    }))
}

/// The 15 files of alabaster's static set; basic's 12 are among them.
const THEME_STATIC_FILES: [&str; 15] = [
    "alabaster.css",
    "base-stemmer.js",
    "basic.css",
    "custom.css",
    "doctools.js",
    "documentation_options.js",
    "english-stemmer.js",
    "file.png",
    "github-banner.svg",
    "language_data.js",
    "minus.png",
    "plus.png",
    "pygments.css",
    "searchtools.js",
    "sphinx_highlight.js",
];

/// (tag, pattern over CensusInputs.body, owner), in the order of the owners.
const BODY_FEATURES: &[(&str, &str, &str)] = &[
    (
        "lists",
        r#"<ul|<ol|<dl class="simple[^"]*">|<dl>|<dl class="[^"]*details|field-list|option-list|line-block|<blockquote"#,
        "5b-T19",
    ),
    (
        "containers",
        r#"class="[^"]*admonition|<aside class="[^"]*(?:topic|sidebar)|<nav class="[^"]*contents|class="topic |class="[^"]*rubric|class="[^"]*(?:compound|docutils container)"|toctree-wrapper|class="version(?:added|changed|removed)"|class="deprecated"|class="[^"]*glossary|<pre>\n|class="centered"|<table class="hlist"|<pre class="[^"]*literal-block"#,
        "5b-T20",
    ),
    (
        "signatures",
        r#"sig sig-object|<dl class="describe"|<dl class="[a-z]+ [a-z:_-]+">\n<dt class="sig"#,
        "5b-T21",
    ),
    ("tables", r#"<table class="[^"]*docutils"#, "5b-T22"),
    (
        "footnotes",
        r#"footnote-list|class="footnote-reference|footnote brackets|citation-list|class="citation"#,
        "5b-T23",
    ),
    ("math", r#"class="[^"]*math notranslate"#, "5b-T24"),
    ("images", r#"<img |<video |<object |<figure"#, "5b-T25a"),
    ("messages", r#"system-message"#, "5b-T25c"),
    (
        "numbering",
        r#"section-number|caption-number|reference download"#,
        "5b-T26",
    ),
    ("code-inline", r#"<code class="[^"]*highlight-"#, "5b-T38"),
];

/// The language of a highlighted block's wrapper: `<div class="[doctest ]highlight-<language>
/// notranslate">`.
const HIGHLIGHT_WRAPPER: &str = r#"<div class="(?:[^" ]+ )*?highlight-([^" ]+)"#;

/// (language, tag, owner): the languages whose code Sphinx writes without tokens, those of the
/// ported lexers, and one without a ported lexer.
const HIGHLIGHT_LANGUAGES: &[(&str, &str, &str)] = &[
    ("text", "code-plain", "5b-T20"),
    ("none", "code-plain", "5b-T20"),
    ("default", "code", "5b-T38"),
    ("python", "code", "5b-T38"),
    ("python3", "code", "5b-T38"),
    ("py", "code", "5b-T38"),
    ("pycon", "code", "5b-T38"),
    ("pytb", "code", "5b-T38"),
    ("c", "code", "5b-T38"),
    ("ruby", "lexer:ruby", "post-5b (lexers)"),
];

/// Whether the spans Sphinx gives code in `language` are the port's to give: a language
/// `HIGHLIGHT_LANGUAGES` lacks counts as such, so that nothing excuses its spans.
fn has_ported_lexer(language: &str) -> bool {
    !HIGHLIGHT_LANGUAGES
        .iter()
        .any(|(known, _, owner)| *known == language && !is_closed(owner))
}

/// (tag, pattern over CensusInputs.chrome, owner).
const CHROME_FEATURES: &[(&str, &str, &str)] = &[
    ("mathjax", r#"(?i)<script[^>]*mathjax"#, "5b-T24"),
    // Two hashes: the pattern holds `"#`. The page's own entry of `{{ toc }}` (basic's
    // localtoc.html).
    (
        "local-toc",
        r##"<li><a class="reference internal" href="#"##,
        "5b-T27",
    ),
    // A toctree() item; alabaster's `extra_nav_links` items have the class and no `reference`
    // link.
    (
        "sidebar-toctree",
        r#"<li class="toctree-l\d[^"]*"><a class="[^"]*reference"#,
        "5b-T28",
    ),
    ("relations", r#"<link rel="(?:next|prev)""#, "5b-T28"),
];

/// (tag, pattern over CensusInputs.index_pages, owner).
const INDEX_FEATURES: &[(&str, &str, &str)] = &[(
    "sidebar-toctree",
    r#"<li class="toctree-l\d[^"]*"><a class="[^"]*reference"#,
    "5b-T28",
)];

/// (tag, multi-line pattern over CensusInputs.conf_py, whether the feature needs a match or
/// its absence, owner): the causes of a `.buildinfo` difference.
const BUILDINFO_CONF_FEATURES: &[(&str, &str, bool, &str)] = &[
    (
        "buildinfo:project-default",
        r"(?m)^project\s*=",
        false,
        "5b-T10b",
    ),
    (
        "buildinfo:validated-paths",
        r"(?m)^html_(?:static|extra)_path\s*=",
        true,
        "5b-T12c",
    ),
    (
        "buildinfo:copyright",
        r"(?m)^(?:project_)?copyright\s*=",
        true,
        "5b-T10c",
    ),
];

/// What the census reads of one built case besides its findings.
#[derive(Debug, Default)]
struct CensusInputs {
    /// The case's input conf.py; "" when it has none.
    conf_py: String,
    /// The reference's `_static/` logical paths.
    static_paths: Vec<String>,
    /// The body regions of the reference's document pages, joined with "\n".
    body: String,
    /// Their chrome regions, joined with "\n".
    chrome: String,
    /// The reference's index pages, joined with "\n".
    index_pages: String,
}

/// What the page census learned about one `(case, component)` row: the features of the
/// reference its differences need, each a tag and the task that renders it.
#[derive(Debug, Default)]
struct PageCensus {
    features: BTreeSet<GapFix>,
    /// Differences no rule explains.
    unexplained: Vec<String>,
}

impl PageCensus {
    /// Gives `finding` to `causes`, the features that may each be its cause.
    /// While the owner of one of them is open the finding may be that
    /// owner's; when all of them are closed it is unexplained.
    fn explain(&mut self, causes: &[GapFix], finding: &PageFinding) {
        if causes.iter().any(|cause| !is_closed(cause.owner)) {
            self.features.extend(causes);
            return;
        }
        let difference = format!("{} {}", finding.category, finding.path);
        self.unexplained.extend(
            causes
                .iter()
                .map(|&cause| closed_rule_note(&difference, cause)),
        );
    }

    /// The feature owner that comes last in GAP_OWNERS; "?" when a difference is unexplained
    /// or no feature was found.
    fn owner(&self) -> &'static str {
        let owner = self
            .features
            .iter()
            .map(|feature| feature.owner)
            .max_by_key(|owner| owner_rank(owner));
        match owner {
            Some(owner) if self.unexplained.is_empty() => owner,
            _ => "?",
        }
    }

    /// The tags, sorted, joined with ","; a final "?" when a difference is unexplained.
    fn features(&self) -> String {
        let mut tags = self
            .features
            .iter()
            .map(|feature| feature.family)
            .collect::<Vec<_>>();
        tags.sort_unstable();
        tags.dedup();
        if !self.unexplained.is_empty() {
            tags.push("?");
        }
        tags.join(",")
    }
}

/// A feature table with its patterns compiled.
fn compiled_features(table: &[(&'static str, &str, &'static str)]) -> Vec<(GapFix, Regex)> {
    table
        .iter()
        .map(|&(tag, pattern, owner)| {
            let pattern =
                Regex::new(pattern).unwrap_or_else(|error| panic!("pattern of {tag}: {error}"));
            (gap_fix(tag, owner), pattern)
        })
        .collect()
}

/// The features of `table` whose pattern matches `text`.
fn matching_features<'a>(
    table: &'a [(GapFix, Regex)],
    text: &'a str,
) -> impl Iterator<Item = GapFix> + 'a {
    table
        .iter()
        .filter(move |(_, pattern)| pattern.is_match(text))
        .map(|(feature, _)| *feature)
}

/// The census of one page-gate row: the features of the reference that the row's component
/// needs, by the rules of T2b (the feature tables above). A finding of `Media` or `Other` no
/// rule names, a highlight language `HIGHLIGHT_LANGUAGES` lacks, a `.buildinfo` difference
/// without a conf feature, a body that differs outside its highlighted blocks (every row that
/// is left is highlighting's) and a difference only rules of closed owners match are unexplained.
/// `findings` holds one or more.
fn page_census(
    component: PageComponent,
    findings: &[&PageFinding],
    inputs: &CensusInputs,
) -> PageCensus {
    static BODY: LazyLock<Vec<(GapFix, Regex)>> =
        LazyLock::new(|| compiled_features(BODY_FEATURES));
    static WRAPPER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(HIGHLIGHT_WRAPPER).expect("valid pattern"));
    static CHROME: LazyLock<Vec<(GapFix, Regex)>> =
        LazyLock::new(|| compiled_features(CHROME_FEATURES));
    static INDEX: LazyLock<Vec<(GapFix, Regex)>> =
        LazyLock::new(|| compiled_features(INDEX_FEATURES));
    static BUILDINFO: LazyLock<Vec<(GapFix, Regex, bool)>> = LazyLock::new(|| {
        BUILDINFO_CONF_FEATURES
            .iter()
            .map(|&(tag, pattern, matches, owner)| {
                let pattern = Regex::new(pattern).expect("valid pattern");
                (gap_fix(tag, owner), pattern, matches)
            })
            .collect()
    });

    let mut census = PageCensus::default();
    // The rules that read the reference alone speak of the whole row: its first finding stands
    // for it.
    let first = findings[0];
    match component {
        PageComponent::Body => {
            let mut causes = vec![gap_fix("page", "5b-T18b")];
            causes.extend(matching_features(&BODY, &inputs.body));
            let languages = WRAPPER
                .captures_iter(&inputs.body)
                .map(|captures| captures.get(1).expect("one group").as_str())
                .collect::<BTreeSet<_>>();
            for language in languages {
                match HIGHLIGHT_LANGUAGES
                    .iter()
                    .find(|(known, _, _)| *known == language)
                {
                    Some(&(_, tag, owner)) => causes.push(gap_fix(tag, owner)),
                    None => census
                        .unexplained
                        .push(format!("highlight language {language}")),
                }
            }
            for finding in findings {
                if let Some(difference) = &finding.outside_highlighting {
                    census.unexplained.push(format!(
                        "{} differs outside its highlighted blocks\n{difference}",
                        finding.path
                    ));
                }
            }
            census.explain(&causes, first);
        }
        PageComponent::Chrome => {
            let mut causes = vec![gap_fix("page", "5b-T18b")];
            causes.extend(matching_features(&CHROME, &inputs.chrome));
            census.explain(&causes, first);
        }
        PageComponent::IndexPages => {
            let mut causes = vec![gap_fix("index-pages", "5b-T17")];
            causes.extend(matching_features(&INDEX, &inputs.index_pages));
            census.explain(&causes, first);
        }
        PageComponent::Static => {
            let mut causes = vec![gap_fix("theme-static", "5b-T12b2")];
            let theme_file = |path: &str| {
                path.strip_prefix("_static/")
                    .is_some_and(|name| THEME_STATIC_FILES.contains(&name))
            };
            if inputs.static_paths.iter().any(|path| !theme_file(path)) {
                causes.push(gap_fix("project-static", "5b-T12c"));
            }
            census.explain(&causes, first);
        }
        PageComponent::Sources => {
            census.explain(&[gap_fix("sources", "5b-T18b")], first);
        }
        PageComponent::Media => {
            for finding in findings {
                if finding.path.starts_with("_images/") {
                    census.explain(&[gap_fix("images", "5b-T25a")], finding);
                } else if finding.path.starts_with("_downloads/") {
                    census.explain(&[gap_fix("downloads", "5b-T26")], finding);
                } else {
                    census
                        .unexplained
                        .push(format!("{} {}", finding.category, finding.path));
                }
            }
        }
        PageComponent::Other => {
            for finding in findings {
                if finding.path == ".buildinfo" {
                    let causes = BUILDINFO
                        .iter()
                        .filter(|(_, pattern, matches)| {
                            pattern.is_match(&inputs.conf_py) == *matches
                        })
                        .map(|(feature, _, _)| *feature)
                        .collect::<Vec<_>>();
                    if causes.is_empty() {
                        census
                            .unexplained
                            .push(".buildinfo differs and no rule names the cause".to_string());
                    }
                    census.explain(&causes, finding);
                } else if finding.category == "unexpected-file"
                    && finding.path.starts_with("_templates/")
                {
                    // M1's template copy copied the project's templates.
                    census.explain(&[gap_fix("m1-templates-copy", "5b-T3")], finding);
                } else if finding.category == "missing-file" {
                    census.explain(&[gap_fix("extra-path", "5b-T12c")], finding);
                } else {
                    census
                        .unexplained
                        .push(format!("{} {}", finding.category, finding.path));
                }
            }
        }
    }
    census
}

/// What `page_census` reads of a built case's reference: its input conf.py, its `_static/`
/// paths, the body and chrome regions of its document pages and its index pages. A document
/// page without Sphinx's body element is an error naming the case and the page.
fn census_inputs(case: &CaseRecord, profile_root: &Path) -> Result<CensusInputs, String> {
    let conf_py = match case
        .input_files
        .iter()
        .find(|record| record.logical_path == "conf.py")
    {
        Some(record) => String::from_utf8_lossy(&read_record(record, profile_root)?).into_owned(),
        None => String::new(),
    };
    let static_paths = case
        .files
        .iter()
        .filter(|record| record.logical_path.starts_with("_static/"))
        .map(|record| record.logical_path.clone())
        .collect();
    let (mut body, mut chrome, mut index_pages) = (Vec::new(), Vec::new(), Vec::new());
    for record in &case.files {
        let path = record.logical_path.as_str();
        if INDEX_PAGE_PATHS.contains(&path) {
            index_pages
                .push(String::from_utf8_lossy(&read_record(record, profile_root)?).into_owned());
        } else if is_document_page(path) {
            let page = String::from_utf8_lossy(&read_record(record, profile_root)?).into_owned();
            let (page_body, page_chrome) = reference_html_regions(&page).ok_or_else(|| {
                format!(
                    "{}: the reference page {path} has no body element to split at",
                    case_key(case)
                )
            })?;
            body.push(page_body);
            chrome.push(page_chrome);
        }
    }
    Ok(CensusInputs {
        conf_py,
        static_paths,
        body: body.join("\n"),
        chrome: chrome.join("\n"),
        index_pages: index_pages.join("\n"),
    })
}

/// The verdict of a strict gate: the observed `(case_key, component)`
/// mismatches against the rows of its gap table (`KNOWN_AUX_GAPS`,
/// tests/html_page_gaps.tsv).
#[derive(Debug, PartialEq, Eq)]
struct GateDiff<C> {
    /// Observed mismatches that no row lists.
    regressions: Vec<(String, C)>,
    /// Rows whose mismatch is gone; the task that fixed them deletes them.
    fixed: Vec<(String, C)>,
    /// `(case_key, component)` pairs that more than one row lists.
    duplicate_rows: Vec<(String, C)>,
}

type AuxGateDiff = GateDiff<AuxComponent>;

impl<C> GateDiff<C> {
    fn is_clean(&self) -> bool {
        self.regressions.is_empty() && self.fixed.is_empty() && self.duplicate_rows.is_empty()
    }
}

/// Compares the observed mismatch set with the keys a gap table lists, each
/// list sorted.
fn gate_diff<C: Ord + Copy>(
    observed: &BTreeSet<(String, C)>,
    listed: impl IntoIterator<Item = (String, C)>,
) -> GateDiff<C> {
    let mut unique = BTreeSet::new();
    let mut duplicate_rows = BTreeSet::new();
    for key in listed {
        if !unique.insert(key.clone()) {
            duplicate_rows.insert(key);
        }
    }
    GateDiff {
        regressions: observed.difference(&unique).cloned().collect(),
        fixed: unique.difference(observed).cloned().collect(),
        duplicate_rows: duplicate_rows.into_iter().collect(),
    }
}

/// Compares the observed mismatch set with `KNOWN_AUX_GAPS`, each list sorted.
fn aux_gate_diff(
    observed: &BTreeSet<(String, AuxComponent)>,
    table: &[(&str, AuxComponent, &str)],
) -> AuxGateDiff {
    gate_diff(
        observed,
        table
            .iter()
            .map(|(case, component, _reason)| (case.to_string(), *component)),
    )
}

fn aux_diagnostic(category: &str, logical_path: &str) -> Diagnostic {
    Diagnostic {
        category: category.to_string(),
        logical_path: logical_path.to_string(),
        first_expected_line: None,
        expected: String::new(),
        actual: String::new(),
        detail: "synthetic".to_string(),
    }
}

#[test]
fn aux_component_of_maps_harness_categories() {
    // A case that hangs, fails to spawn or loses its pipes has no exit class
    // to compare, so it must never pass silently.
    for category in ["timeout", "status", "spawn", "io", "process"] {
        assert_eq!(
            aux_component_of(&aux_diagnostic(category, "")),
            Some(AuxComponent::ExitClass),
            "{category}"
        );
    }
    for (category, logical_path, component) in [
        (
            "warning-missing-line",
            "warnings",
            Some(AuxComponent::Warnings),
        ),
        (
            "warning-changed-line",
            "warnings",
            Some(AuxComponent::Warnings),
        ),
        (
            "objects-inventory-value",
            "objects.inv",
            Some(AuxComponent::ObjectsInv),
        ),
        (
            "inventory-missing-record",
            "objects.inv",
            Some(AuxComponent::ObjectsInv),
        ),
        (
            "missing-file",
            "objects.inv",
            Some(AuxComponent::ObjectsInv),
        ),
        (
            "searchindex-changed-key",
            "searchindex.js",
            Some(AuxComponent::SearchIndex),
        ),
        (
            "unexpected-file",
            "searchindex.js",
            Some(AuxComponent::SearchIndex),
        ),
        ("html-body", "index.html", None),
        ("missing-file", "genindex.html", None),
        ("missing-file", "search.html", None),
        ("text-value", "_static/doctools.js", None),
        ("missing-file", "_sources/index.rst.txt", None),
    ] {
        assert_eq!(
            aux_component_of(&aux_diagnostic(category, logical_path)),
            component,
            "{category} {logical_path}"
        );
    }
}

#[test]
fn reference_html_regions_split_at_the_body_element() {
    let page = "<html><div class=\"document\"><div class=\"body\" role=\"main\">\n<div class=\"x\">b</div>\n</div>\
                <div class=\"sphinxsidebar\">s</div></div></html>";
    let (body, chrome) = reference_html_regions(page).unwrap();
    assert_eq!(
        body,
        "<div class=\"body\" role=\"main\">\n<div class=\"x\">b</div>\n</div>"
    );
    assert_eq!(
        chrome,
        "<html><div class=\"document\"><div class=\"sphinxsidebar\">s</div></div></html>"
    );
    assert_eq!(
        reference_html_regions("<html><body>placeholder</body></html>"),
        None
    );
}

#[test]
fn page_component_names_round_trip() {
    use PageComponent::*;
    let all = [Body, Chrome, IndexPages, Static, Sources, Media, Other];
    let names = [
        "Body",
        "Chrome",
        "IndexPages",
        "Static",
        "Sources",
        "Media",
        "Other",
    ];
    for (component, name) in all.into_iter().zip(names) {
        assert_eq!(component.name(), name);
        assert_eq!(PageComponent::parse(name), Some(component));
    }
    assert!(all.is_sorted()); // the table's row order is the enum's
    assert_eq!(PageComponent::parse("body"), None);
    assert_eq!(PageComponent::parse("Warnings"), None);
}

#[test]
fn page_component_of_places_every_path_in_one_gate() {
    use PageComponent::*;
    const PAGES: [&str; 21] = [
        "index.html",
        "appendix.html",
        "guide/index.html",
        "guide/install.html",
        "guide/usage.html",
        "intro.html",
        "reference.html",
        "second.html",
        "third.html",
        "sub/page.html",
        "bare.html",
        "guide.html",
        "notes/extra.html",
        "about.html",
        "copyright.html",
        "topics/alpha.html",
        "topics/beta.html",
        "topics/detail.html",
        "topics/index.html",
        "sub/deep.html",
        "svg.html",
    ];
    const STATIC: [&str; 29] = [
        "alabaster.css",
        "base-stemmer.js",
        "basic.css",
        "custom.css",
        "doctools.js",
        "documentation_options.js",
        "english-stemmer.js",
        "file.png",
        "github-banner.svg",
        "language_data.js",
        "minus.png",
        "plus.png",
        "pygments.css",
        "searchtools.js",
        "sphinx_highlight.js",
        "logo.png",
        "touch.png",
        "deferred.js",
        "early.css",
        "extra.css",
        "favicon.ico",
        "late.css",
        "module.js",
        "nested/deep.txt",
        "print.css",
        "rendered.css",
        "site.css",
        "site.js",
        "skip-me.css",
    ];
    let mut rows: Vec<(String, &[PageComponent])> = Vec::new();
    for page in PAGES {
        rows.push((page.to_string(), &[Body, Chrome]));
        rows.push((
            format!("_sources/{}.rst.txt", page.trim_end_matches(".html")),
            &[Sources],
        ));
    }
    rows.extend(
        STATIC
            .iter()
            .map(|name| (format!("_static/{name}"), &[Static][..])),
    );
    for path in [
        "_images/chart.svg",
        "_images/dot.png",
        "_images/dot1.png",
        "_images/logo.svg",
        "_images/photo.jpg",
        "_images/wide.gif",
        "_downloads/0f1e2d3c/data.csv",
    ] {
        rows.push((path.to_string(), &[Media]));
    }
    for path in INDEX_PAGE_PATHS {
        rows.push((path.to_string(), &[IndexPages]));
    }
    for path in [
        ".buildinfo",
        ".htaccess",
        "downloads/data.csv",
        "nested/kept.txt",
        "robots.txt",
        "skip-me.txt",
        "verbatim.css_t",
        "_templates/layout.html",
    ] {
        rows.push((path.to_string(), &[Other]));
    }
    for path in ["objects.inv", "searchindex.js"] {
        rows.push((path.to_string(), &[]));
    }
    for (path, components) in &rows {
        for category in ["missing-file", "unexpected-file"] {
            let diagnostic = aux_diagnostic(category, path);
            assert_eq!(
                page_component_of(&diagnostic),
                *components,
                "{category} {path}"
            );
            assert_ne!(
                aux_component_of(&diagnostic).is_some(),
                !components.is_empty(),
                "{path}"
            );
        }
        assert_eq!(
            is_document_page(path),
            *components == [Body, Chrome],
            "{path}"
        );
    }
    for (category, components) in [
        ("html-body", &[Body][..]),
        ("html-chrome", &[Chrome][..]),
        ("html-both", &[Body, Chrome][..]),
        ("html-body-fallback", &[Body, Chrome][..]),
        ("html-unstructured", &[Body, Chrome][..]),
        ("text-value", &[Body, Chrome][..]),
    ] {
        assert_eq!(
            page_component_of(&aux_diagnostic(category, "guide/index.html")),
            components,
            "{category}"
        );
    }
    assert_eq!(
        page_component_of(&aux_diagnostic("html-chrome", "genindex.html")),
        [IndexPages]
    );
    for category in ["warning-missing-line", "warning-crash-stream"] {
        assert!(
            page_component_of(&aux_diagnostic(category, "warnings")).is_empty(),
            "{category}"
        );
    }
    for category in ["status", "timeout", "spawn", "io", "process"] {
        assert!(
            page_component_of(&aux_diagnostic(category, "")).is_empty(),
            "{category}"
        );
    }
    assert_eq!(
        page_component_of(&aux_diagnostic("bytes-value", "")),
        [Other]
    );
}

#[test]
fn page_gap_table_parser_reads_rows_and_rejects_bad_ones() {
    const HEADER: &str = "case\tcomponent\towner\tfeatures\n";
    assert_eq!(parse_page_gaps(HEADER), Ok(Vec::new()));
    let text = format!(
        "{HEADER}core/s/a\tBody\tM5 (c/cpp domains)\tlists,page\ncore/s/a\tOther\tpost-5b (lexers)\tx\n"
    );
    let rows = parse_page_gaps(&text).unwrap();
    assert_eq!(
        rows,
        [
            PageGapRow {
                case: "core/s/a".into(),
                component: PageComponent::Body,
                owner: "M5 (c/cpp domains)".into(),
                features: "lists,page".into()
            },
            PageGapRow {
                case: "core/s/a".into(),
                component: PageComponent::Other,
                owner: "post-5b (lexers)".into(),
                features: "x".into()
            },
        ]
    );
    assert_eq!(parse_page_gaps(&text.replace('\n', "\r\n")).unwrap(), rows); // a CRLF checkout
    for (bad, needle) in [
        (String::new(), "header"),
        ("case\tcomponent\towner\n".to_string(), "header"),
        (format!("{HEADER}core/s/a\tBody\t5c\n"), "line 2"), // three fields
        (format!("{HEADER}core/s/a\tBody\t5c\tx\ty\n"), "line 2"), // five fields
        (format!("{HEADER}core/s/a\tHead\t5c\tx\n"), "component"),
        (format!("{HEADER}core/s/a\tBody\t5b\tx\n"), "owner"), // the retired bare owner
        (format!("{HEADER}core/s/a\tBody\t5a-T3\tx\n"), "owner"), // no 5a task owns a page row
        // Closed owners.
        (
            format!("{HEADER}core/s/a\tBody\t5b-T19\tx\n"),
            "line 2: core/s/a Body: the owner \"5b-T19\" is closed",
        ),
        (
            format!("{HEADER}core/s/a\tStatic\t5b-T13\tx\n"),
            "line 2: core/s/a Static: the owner \"5b-T13\" is closed",
        ),
        (
            format!("{HEADER}core/s/a\tOther\t5b-T1a\tx\n"),
            "line 2: core/s/a Other: the owner \"5b-T1a\" is closed",
        ),
        (
            format!("{HEADER}core/s/a\tBody\t5b-T38\tcode,page\n"),
            "line 2: core/s/a Body: the owner \"5b-T38\" is closed",
        ),
        (format!("{HEADER}core/s/a\tBody\t?\tx\n"), "owner"),
        (format!("{HEADER}\tBody\t5c\tx\n"), "line 2"), // an empty case
        (format!("{HEADER}core/s/a\tBody\t5c\t\n"), "line 2"), // empty features
        (format!("{HEADER}\n"), "line 2"),              // a blank line
    ] {
        let error = parse_page_gaps(&bad).unwrap_err();
        assert!(error.contains(needle), "{bad:?}: {error}");
    }
}

#[test]
fn committed_page_gap_table_is_well_formed() {
    let rows = parse_page_gaps(PAGE_GAPS)
        .unwrap_or_else(|error| panic!("tests/html_page_gaps.tsv: {error}"));
    let keys: Vec<_> = rows
        .iter()
        .map(|row| (row.case.as_str(), row.component))
        .collect();
    assert!(
        keys.windows(2).all(|pair| pair[0] < pair[1]),
        "rows are sorted by case, then component, each once"
    );
}

#[test]
fn page_gate_diff_reports_regressions_fixed_and_duplicate_rows() {
    use PageComponent::{Body, Chrome, Static};
    let key = |case: &str, component| (case.to_string(), component);
    let observed = BTreeSet::from([
        key("core/s/red", Body),
        key("core/s/red", Chrome),
        key("core/s/new", Static),
    ]);
    let listed = [
        key("core/s/red", Body),
        key("core/s/fixed", Static),
        key("core/s/red", Chrome),
        key("core/s/red", Body),
    ];
    let diff = gate_diff(&observed, listed);
    assert_eq!(diff.regressions, [key("core/s/new", Static)]);
    assert_eq!(diff.fixed, [key("core/s/fixed", Static)]);
    assert_eq!(diff.duplicate_rows, [key("core/s/red", Body)]);
    assert!(!diff.is_clean());
    assert!(gate_diff(&observed, observed.iter().cloned()).is_clean());
}

/// A synthetic page whose body holds `content`.
fn page_with_body(content: &str) -> String {
    format!(
        "<html><div class=\"body\" role=\"main\">\n{content}\n</div><footer>f</footer></html>\n"
    )
}

/// What the blanked comparison lets a `Body` row excuse. Each row is (what it shows, the
/// reference's content, sphinx-ultra's, whether the page passes).
#[test]
fn a_body_row_excuses_the_content_of_highlighted_blocks_only() {
    let block = |content: &str| {
        format!(
            "<p>a</p>\n<div class=\"highlight-ruby notranslate\"><div class=\"highlight\">\
             {content}</div>\n</div>\n<p>b</p>"
        )
    };
    let tokens = block("<pre><span></span><span class=\"n\">x</span> &lt; 1\n</pre>");
    let plain = block("<pre><span></span>x &lt; 1\n</pre>");
    let table = block(
        "<table class=\"highlighttable\"><tr><td class=\"linenos\"><div class=\"linenodiv\">\
         <pre><span class=\"normal\">1</span></pre></div></td><td class=\"code\"><div><pre>\
         <span></span><span class=\"n\">x</span>\n</pre></div></td></tr></table>",
    );
    let inline =
        |class: &str, content: &str| format!("<p><code class=\"{class}\">{content}</code></p>");
    let role = "code highlight x python3 docutils literal highlight-python3";
    let changed = |page: &str, from: &str, to: &str| {
        assert!(page.contains(from), "{from:?} in {page}");
        page.replacen(from, to, 1)
    };
    let rows = [
        ("inside a block", tokens.clone(), plain.clone(), true),
        (
            "line numbers in a table",
            table.clone(),
            plain.clone(),
            true,
        ),
        (
            "inside an inline literal",
            inline(role, "<span class=\"n\">x</span>"),
            inline(role, "x"),
            true,
        ),
        (
            "before a block",
            tokens.clone(),
            changed(&plain, "<p>a", "<p>c"),
            false,
        ),
        (
            "after a block",
            tokens.clone(),
            changed(&plain, "<p>b", "<p>c"),
            false,
        ),
        (
            "the wrapper's class",
            tokens.clone(),
            changed(&plain, "highlight-ruby", "highlight-default"),
            false,
        ),
        (
            "an attribute of the wrapper",
            tokens.clone(),
            changed(&plain, "notranslate\">", "notranslate\" id=\"i\">"),
            false,
        ),
        (
            "the inline literal's class",
            inline(role, "x"),
            inline(&role.replace(" x ", " y "), "x"),
            false,
        ),
        // No role `code`: a literal with a class of its own is no block.
        (
            "a literal that is not highlighted",
            inline("docutils literal highlight-x", "a"),
            inline("docutils literal highlight-x", "b"),
            false,
        ),
        // A block left open in one place or another hides nothing.
        (
            "no </pre>",
            tokens.clone(),
            changed(&plain, "</pre>", ""),
            false,
        ),
        (
            "no </div>",
            tokens.clone(),
            changed(&plain, "</pre></div>", "</pre>"),
            false,
        ),
        (
            "no end at all, and a change after it",
            tokens.clone(),
            changed(&changed(&plain, "</pre></div>\n</div>", ""), "<p>b", "<p>c"),
            false,
        ),
        (
            "both sides open, and a change after it",
            changed(&tokens, "</pre>", ""),
            changed(&changed(&tokens, "</pre>", ""), "<p>b", "<p>c"),
            false,
        ),
        (
            "text between the end of the <pre> and of the block",
            tokens.clone(),
            changed(&plain, "</pre></div>", "</pre><p>x</p></div>"),
            false,
        ),
        (
            "a tag that is no token",
            tokens.clone(),
            changed(&plain, "x &lt;", "<b>x</b> &lt;"),
            false,
        ),
        (
            "a block of the reference missing",
            tokens.clone(),
            "<p>a</p>\n<p>b</p>".to_string(),
            false,
        ),
    ];
    for (shape, expected, actual, passes) in &rows {
        let cases = [gate_case_with_bodies("index.html", expected, actual)];
        let body_row = page_row(PageComponent::Body);
        let failing = pages_that_differ_outside_highlighting(&cases, &[body_row]);
        assert_eq!(failing.is_empty(), *passes, "{shape}: {failing:?}");
        // The table's own check does not see it: the row covers the finding.
        let observed = page_gate_observed(&cases);
        assert!(
            observed.contains_key(&(case_key(&cases[0].case), PageComponent::Body)),
            "{shape}"
        );
        // Without a `Body` row the finding is a regression of the table's check.
        assert!(
            pages_that_differ_outside_highlighting(&cases, &[page_row(PageComponent::Chrome)])
                .is_empty()
        );
        // The census gives such a difference to nobody, the owner of the Ruby block on the page
        // least.
        let inputs = CensusInputs {
            body: format!("{expected}{tokens}"),
            ..CensusInputs::default()
        };
        let findings = cases[0].page.iter().collect::<Vec<_>>();
        let census = page_census(PageComponent::Body, &findings, &inputs);
        assert_eq!(census.unexplained.is_empty(), *passes, "{shape}");
        assert_eq!(census.owner() == "?", !passes, "{shape}");
    }

    // A page that is not there has no body to split at: it is taken whole.
    let missing = Diagnostic {
        expected: page_with_body(&tokens),
        ..aux_diagnostic("missing-file", "index.html")
    };
    assert!(page_findings(&[missing])[0].outside_highlighting.is_some());
}

#[test]
fn a_page_that_differs_outside_highlighting_is_named_with_its_line() {
    let content = "<div class=\"highlight\"><pre>{}</pre></div>\n<p>b</p>";
    let cases = [gate_case_with_bodies(
        "sub/a.html",
        &content.replace("{}", "<span></span>x\ny\n"),
        &content
            .replace("{}", "x\ny\n")
            .replace("<p>b", "<p class=\"c\">b"),
    )];
    assert_eq!(
        pages_that_differ_outside_highlighting(&cases, &[page_row(PageComponent::Body)]),
        ["    core/synthetic/case-1 sub/a.html
        expected line 3: \"<p>b</p>\"
        actual line 3:   \"<p class=\\\"c\\\">b</p>\""]
    );
}

/// A gate case of one page, `path`, whose reference and output have these bodies.
fn gate_case_with_bodies(path: &str, expected: &str, actual: &str) -> GateCase {
    let diagnostic = Diagnostic {
        logical_path: path.to_string(),
        ..diagnose_html(&page_with_body(expected), &page_with_body(actual))
    };
    GateCase {
        case: serde_json::from_value(minimal_case()).unwrap(),
        aux: Vec::new(),
        page: page_findings(&[diagnostic]),
    }
}

/// A row of the page table that exempts `component` of the synthetic case.
fn page_row(component: PageComponent) -> PageGapRow {
    PageGapRow {
        case: "core/synthetic/case-1".to_string(),
        component,
        owner: "post-5b (lexers)".to_string(),
        features: "lexer:ruby,page".to_string(),
    }
}

/// The exhaustive run allows a listed case that differs as its rows say, and nothing else: a
/// difference in another component, a row that allows nothing and a row whose residual check
/// fails each make the case fail, and so the run.
#[test]
fn the_exhaustive_allow_list_is_exact() {
    const CROSS_REFERENCE: &str = "<SRCDIR>/index.rst:1: WARNING: Unparseable C cross-reference: \
                                   ''";
    const OTHER: &str = "<SRCDIR>/index.rst:3: WARNING: unknown document: 'x' [ref.doc]";
    let page_case: CaseRecord = serde_json::from_value(minimal_case()).unwrap();
    let aux_case = case_with_warnings(&format!("{OTHER}\n{CROSS_REFERENCE}\n"));
    let mut unlisted = aux_case.clone();
    unlisted.case_id = "unlisted".to_string();
    let allow = AllowList {
        page: vec![page_row(PageComponent::Body)],
        aux: &[(
            "core/s/c",
            AuxComponent::Warnings,
            "F19: M5 (c/cpp domains)",
        )],
    };

    let content = |paragraph: &str, code: &str| {
        page_with_body(&format!(
            "<p>{paragraph}</p>\n<div class=\"highlight-ruby notranslate\">\
             <div class=\"highlight\"><pre>{code}</pre></div>\n</div>"
        ))
    };
    let body = |paragraph: &str, code: &str| Diagnostic {
        logical_path: "index.html".to_string(),
        ..diagnose_html(
            &content("a", "<span></span><span class=\"n\">x</span>\n"),
            &content(paragraph, code),
        )
    };
    let spans = body("a", "<span></span>x\n");
    let missing =
        |line: usize, record: &str| line_diagnostic("warning-missing-line", line, record, "");
    let other_text = body("a", "<span></span>y\n");
    let other_paragraph = body("b", "<span></span>x\n");
    let record = missing(2, CROSS_REFERENCE);
    let other_record = missing(1, OTHER);
    let no_inventory = aux_diagnostic("missing-file", "objects.inv");
    let no_index = aux_diagnostic("missing-file", "genindex.html");
    let exit = aux_diagnostic("status", "");

    // What an outcome holds: the rows that allow the case, or a part of each check that fails.
    type Expected<'a> = Result<&'a [&'a str], Vec<&'a str>>;
    let page_rows = &["tests/html_page_gaps.tsv: Body, post-5b (lexers), lexer:ruby,page"][..];
    let aux_rows = &["KNOWN_AUX_GAPS: Warnings, F19: M5 (c/cpp domains)"][..];
    let page_set = "the page mismatch set differs from tests/html_page_gaps.tsv: ";
    let aux_set = "the aux mismatch set differs from KNOWN_AUX_GAPS: ";
    let more_page = format!("{page_set}1 regressions, 0 fixed rows");
    let fixed_page = format!("{page_set}0 regressions, 1 fixed rows");
    let more_aux = format!("{aux_set}1 regressions, 0 fixed rows");
    let fixed_aux = format!("{aux_set}0 regressions, 1 fixed rows");
    let not_the_census = "KNOWN_AUX_GAPS is not what html_oracle_aux_census prints";
    let rows: Vec<(&str, &CaseRecord, Vec<&Diagnostic>, Expected)> = vec![
        ("Body as listed", &page_case, vec![&spans], Ok(page_rows)),
        ("Warnings as listed", &aux_case, vec![&record], Ok(aux_rows)),
        // Outside the components of the rows.
        (
            "Body and an index page",
            &page_case,
            vec![&spans, &no_index],
            Err(vec![&more_page]),
        ),
        (
            "Body and the inventory",
            &page_case,
            vec![&spans, &no_inventory],
            Err(vec![&more_aux]),
        ),
        (
            "Body and the exit status",
            &page_case,
            vec![&exit, &spans],
            Err(vec![&more_aux]),
        ),
        (
            "Warnings and a page",
            &aux_case,
            vec![&spans, &record],
            Err(vec![&more_page]),
        ),
        (
            "Warnings and the exit status",
            &aux_case,
            vec![&exit, &record],
            Err(vec![&more_aux]),
        ),
        // Rows that allow nothing.
        (
            "Body listed, the case equal",
            &page_case,
            vec![],
            Err(vec![&fixed_page]),
        ),
        (
            "Warnings listed, the case equal",
            &aux_case,
            vec![],
            Err(vec![&fixed_aux, not_the_census]),
        ),
        // The residual checks.
        (
            "the text of a block",
            &page_case,
            vec![&other_text],
            Err(vec!["are not KNOWN_HIGHLIGHT_TEXT_GAPS: 1 regressions"]),
        ),
        (
            "outside the blocks",
            &page_case,
            vec![&other_paragraph],
            Err(vec![
                "outside their highlighted blocks",
                "are not KNOWN_HIGHLIGHT_TEXT_GAPS: 1 regressions",
            ]),
        ),
        (
            "a record of another family",
            &aux_case,
            vec![&record, &other_record],
            Err(vec![not_the_census]),
        ),
        // No row names the case.
        ("unlisted and equal", &unlisted, vec![], Ok(&[])),
        ("unlisted", &unlisted, vec![&record], Err(vec![])),
    ];
    for (what, case, diagnostics, expected) in rows {
        let diagnostics = diagnostics.into_iter().cloned().collect::<Vec<_>>();
        let outcome = allow.outcome(case, &diagnostics);
        match (&outcome, &expected) {
            (CaseOutcome::Passed, Ok([])) => {}
            (CaseOutcome::Allowed(found), Ok(rows)) if !rows.is_empty() => {
                assert_eq!(found, rows, "{what}");
            }
            (CaseOutcome::Failed(found), Err(checks)) => {
                assert_eq!(found.len(), checks.len(), "{what}: {found:#?}");
                for (found, check) in found.iter().zip(checks) {
                    assert!(found.contains(check), "{what}: {found}");
                }
            }
            _ => panic!("{what}: {outcome:#?}, not {expected:?}"),
        }
    }

    // A row must name a case the gates run.
    assert!(allow
        .rows_of_no_case(&[page_case.clone(), aux_case.clone()])
        .is_empty());
    let mut excluded = aux_case.clone();
    excluded.status = CaseStatus::ExcludedNetwork;
    for cases in [vec![page_case.clone()], vec![page_case.clone(), excluded]] {
        assert_eq!(
            allow.rows_of_no_case(&cases),
            ["core/s/c KNOWN_AUX_GAPS: Warnings, F19: M5 (c/cpp domains)"]
        );
    }
}

/// What the text comparison adds to the blanked one: of a highlighted block in a language without
/// a ported lexer, a `Body` row excuses the `<span>` tags and nothing else; of any other block it
/// excuses nothing. Each row is (what it shows, the reference's content, sphinx-ultra's, whether
/// the two are equal).
#[test]
fn a_body_row_excuses_the_spans_of_highlighted_blocks_only() {
    let block = |content: &str| {
        format!(
            "<p>a</p>\n<div class=\"highlight-ruby notranslate\"><div class=\"highlight\">\
             {content}</div>\n</div>\n<p>b</p>"
        )
    };
    let pre = |code: &str| block(&format!("<pre>{code}</pre>"));
    let table = |numbers: &str, code: &str| {
        block(&format!(
            "<table class=\"highlighttable\"><tr><td class=\"linenos\"><div class=\"linenodiv\">\
             <pre>{numbers}</pre></div></td><td class=\"code\"><div><pre>{code}</pre></div></td>\
             </tr></table>"
        ))
    };
    let inline = |code: &str| {
        format!(
            "<p><code class=\"code highlight ruby docutils literal highlight-ruby\">{code}</code></p>"
        )
    };
    let tokens = "<span></span><span class=\"n\">x</span> &lt; 1\n<span class=\"n\">y</span>\n";
    let numbers = "<span class=\"normal\">1</span>\n<span class=\"normal\">2</span>";
    let rows = [
        (
            "other spans",
            pre(tokens),
            pre("<span></span><span class=\"k\">x</span> <span class=\"o\">&lt;</span> 1\ny\n"),
            true,
        ),
        ("no spans", pre(tokens), pre("x &lt; 1\ny\n"), true),
        (
            "an emphasized line",
            pre("<span></span><span class=\"hll\">x\n</span>y\n"),
            pre("<span></span>x\ny\n"),
            true,
        ),
        (
            "other spans in a table",
            table(numbers, tokens),
            table("1\n2", "<span></span>x &lt; 1\ny\n"),
            true,
        ),
        (
            "other spans in an inline literal",
            inline("<span class=\"n\">x</span> &lt; 1"),
            inline("x &lt; 1"),
            true,
        ),
        (
            "a missing line of code",
            pre(tokens),
            pre("x &lt; 1\n"),
            false,
        ),
        (
            "a changed character",
            pre(tokens),
            pre("x &lt; 1\nz\n"),
            false,
        ),
        (
            "a character spelled as another entity",
            pre(tokens),
            pre("x &#60; 1\ny\n"),
            false,
        ),
        (
            "a missing blank at the end of a line",
            pre("x \n"),
            pre("x\n"),
            false,
        ),
        (
            "a missing line break at the end",
            pre("x\n\n"),
            pre("x\n"),
            false,
        ),
        (
            "a changed character in a table",
            table(numbers, tokens),
            table(numbers, "x &lt; 2\ny\n"),
            false,
        ),
        (
            "a changed character in an inline literal",
            inline("<span class=\"n\">x</span>"),
            inline("y"),
            false,
        ),
        (
            "a missing line number of a table",
            table(numbers, tokens),
            table("<span class=\"normal\">1</span>\n", tokens),
            false,
        ),
        (
            "a missing line number before a line",
            pre("<span></span><span class=\"linenos\">1</span>x\n"),
            pre("<span></span>x\n"),
            false,
        ),
        (
            "line numbers on one side only",
            table(numbers, tokens),
            pre(tokens),
            false,
        ),
        (
            "a second <pre>",
            pre(tokens),
            block(&format!("<pre>{tokens}</pre><pre>{tokens}</pre>")),
            false,
        ),
        (
            "a line of one block in the next",
            format!("{}{}", pre("x\ny\n"), pre("z\n")),
            format!("{}{}", pre("x\n"), pre("y\nz\n")),
            false,
        ),
        // The spans of a block the reduction does not recognise are compared.
        (
            "other spans in a block with another tag",
            pre("<b>x</b> <span class=\"n\">y</span>\n"),
            pre("<b>x</b> y\n"),
            false,
        ),
        (
            "other spans outside of a block",
            pre(tokens).replace("<p>a", "<p><span class=\"n\">a</span>"),
            pre(tokens),
            false,
        ),
        // The spans of a language with a ported lexer are compared, beside a Ruby block too.
        (
            "other spans in Python",
            pre(tokens).replace("highlight-ruby", "highlight-python"),
            pre("x &lt; 1\ny\n").replace("highlight-ruby", "highlight-python"),
            false,
        ),
        (
            "another class of a span in Python",
            pre(tokens).replace("highlight-ruby", "highlight-python"),
            pre(&tokens.replace("\"n\"", "\"k\"")).replace("highlight-ruby", "highlight-python"),
            false,
        ),
        (
            "other spans in a Python table",
            table(numbers, tokens).replace("highlight-ruby", "highlight-python"),
            table("1\n2", tokens).replace("highlight-ruby", "highlight-python"),
            false,
        ),
        (
            "other spans in an inline C literal",
            inline("<span class=\"n\">x</span>").replace("ruby", "c"),
            inline("x").replace("ruby", "c"),
            false,
        ),
        (
            "other spans in the C block after a Ruby one",
            format!("{}{}", pre(tokens), pre(tokens).replace("ruby", "c")),
            format!(
                "{}{}",
                pre(tokens),
                pre("x &lt; 1\ny\n").replace("ruby", "c")
            ),
            false,
        ),
        (
            "other spans in the Ruby block after a C one",
            format!("{}{}", pre(tokens).replace("ruby", "c"), pre(tokens)),
            format!(
                "{}{}",
                pre(tokens).replace("ruby", "c"),
                pre("x &lt; 1\ny\n")
            ),
            true,
        ),
        // The class before `notranslate` names the language, not a class of the document's.
        (
            "other spans in a Python block of the class highlight-ruby",
            pre(tokens).replace("highlight-ruby", "highlight-ruby highlight-python"),
            pre("x &lt; 1\ny\n").replace("highlight-ruby", "highlight-ruby highlight-python"),
            false,
        ),
        (
            "other spans in a Ruby block with an id",
            pre(tokens).replace("notranslate\"", "notranslate\" id=\"i\""),
            pre("x &lt; 1\ny\n").replace("notranslate\"", "notranslate\" id=\"i\""),
            true,
        ),
        // Nothing says that these are of a language without a ported lexer.
        (
            "other spans in a language the census does not know",
            pre(tokens).replace("highlight-ruby", "highlight-rust"),
            pre("x &lt; 1\ny\n").replace("highlight-ruby", "highlight-rust"),
            false,
        ),
        (
            "other spans in a block without a wrapper",
            pre(tokens).replace("highlight-ruby notranslate", "x"),
            pre("x &lt; 1\ny\n").replace("highlight-ruby notranslate", "x"),
            false,
        ),
    ];
    for (shape, expected, actual, equal) in &rows {
        let cases = [gate_case_with_bodies("index.html", expected, actual)];
        let body_row = page_row(PageComponent::Body);
        let differing = pages_whose_highlighted_text_differs(&cases, &[body_row]);
        assert_eq!(differing.is_empty(), *equal, "{shape}: {differing:?}");
        // Without a `Body` row the finding is a regression of the table's check.
        let chrome_row = page_row(PageComponent::Chrome);
        assert!(
            pages_whose_highlighted_text_differs(&cases, &[chrome_row]).is_empty(),
            "{shape}"
        );
    }

    // A page that is not there has no block to reduce: it is taken whole.
    let missing = Diagnostic {
        expected: page_with_body(&pre(tokens)),
        ..aux_diagnostic("missing-file", "index.html")
    };
    assert!(page_findings(&[missing])[0].highlighted_text.is_some());
}

/// Bodies built to slip through the two comparisons of an exempted page. Each row is (what it
/// tries, the reference's content, sphinx-ultra's, whether the blanked bodies differ, whether
/// the bodies with highlighted text do). The blanked column is what the first comparison said
/// when it stood alone; it called a block that lost its code equal.
#[test]
fn the_text_comparison_survives_the_attack_list() {
    const WRAPPER: &str = "<div class=\"highlight-python notranslate\">";
    const OPEN: &str = "<div class=\"highlight\">";
    const CLOSE: &str = "</div>\n</div>";
    const TABLE: &str = "<table class=\"highlighttable\"><tr><td class=\"linenos\">\
                         <div class=\"linenodiv\"><pre>1</pre></div></td><td class=\"code\"><div>\
                         <pre>x\n</pre></div></td></tr></table>";
    let block = |content: &str| format!("{WRAPPER}{OPEN}{content}{CLOSE}");
    let captioned = |caption: &str| {
        format!(
            "{WRAPPER}<div class=\"code-block-caption\">{caption}</div>{OPEN}<pre>x</pre>{CLOSE}"
        )
    };
    let ok = block("<pre><span></span>x\n</pre>");
    let changed = |from: &str, to: &str| {
        assert!(ok.contains(from), "{from:?} in {ok}");
        ok.replace(from, to)
    };
    let owned = |expected: &str, actual: &str| (expected.to_string(), actual.to_string());
    let rows = [
        (
            "two on one line, a change between them",
            (format!("{ok}A{ok}"), format!("{ok}B{ok}")),
            true,
            true,
        ),
        (
            "a table for a <pre>",
            (block(TABLE), ok.clone()),
            false,
            true,
        ),
        (
            "a class on the table's inner div",
            (
                block(&TABLE.replace(
                    "<td class=\"code\"><div>",
                    "<td class=\"code\"><div class=\"z\">",
                )),
                ok.clone(),
            ),
            true,
            true,
        ),
        (
            "</div> as entities, a change after the block",
            (
                format!("{}A", block("<pre>&lt;/div&gt;</pre>")),
                format!("{}B", block("<pre>&lt;/div&gt;</pre>")),
            ),
            true,
            true,
        ),
        (
            "> in an attribute of a span",
            (block("<pre><span class=\"a>b\">x</span></pre>"), ok.clone()),
            false,
            true,
        ),
        (
            "</div> in an attribute of a span",
            (
                block("<pre><span title=\"</div>\">x</span></pre>"),
                ok.clone(),
            ),
            true,
            true,
        ),
        (
            "a block of the reference only",
            (ok.clone(), format!("{WRAPPER}x</div>")),
            true,
            true,
        ),
        (
            "no notranslate",
            (ok.clone(), changed(" notranslate", "")),
            true,
            true,
        ),
        (
            "the language of the wrapper",
            (ok.clone(), changed("python", "default")),
            true,
            true,
        ),
        (
            "an id on the wrapper",
            (changed("late\">", "late\" id=\"a\">"), ok.clone()),
            true,
            true,
        ),
        ("a caption", (captioned("A"), captioned("B")), true, true),
        (
            "a class on the inner div",
            (ok.clone(), changed("\"highlight\"", "\"highlight z\"")),
            true,
            true,
        ),
        (
            "a <pre> without a highlighter",
            owned(
                "<pre class=\"literal-block\">x</pre>",
                "<pre class=\"literal-block\">y</pre>",
            ),
            true,
            true,
        ),
        (
            "markup inside of a block",
            (
                block("<pre><em>x</em></pre>"),
                block("<pre><em>y</em></pre>"),
            ),
            true,
            true,
        ),
        (
            "the wrapper of a doctest block",
            (
                changed("highlight-python", "doctest highlight-default"),
                changed("highlight-python", "highlight-default"),
            ),
            true,
            true,
        ),
        (
            "an emphasized line",
            (
                block("<pre><span class=\"hll\">x\n</span></pre>"),
                ok.clone(),
            ),
            false,
            false,
        ),
        (
            "an inline literal",
            owned(
                "<code class=\"code highlight docutils literal highlight-py\">\
                 <span>x</span></code>",
                "<code class=\"code highlight docutils literal highlight-py\">x</code>",
            ),
            false,
            false,
        ),
        (
            "the class of an inline literal",
            owned(
                "<code class=\"code highlight docutils literal highlight-py\">x</code>",
                "<code class=\"code highlight docutils literal highlight-c\">x</code>",
            ),
            true,
            true,
        ),
        (
            "a tag inside of an inline literal",
            owned(
                "<code class=\"code highlight highlight-py\"><a>x</a></code>",
                "<code class=\"code highlight highlight-py\"><a>y</a></code>",
            ),
            true,
            true,
        ),
        ("no block", owned("<p>x</p>", "<p>y</p>"), true, true),
        (
            "the code is lost",
            (ok.clone(), block("<pre></pre>")),
            false,
            true,
        ),
        (
            "the code is wrong",
            (ok.clone(), block("<pre>y</pre>")),
            false,
            true,
        ),
        (
            "spans that do not pair",
            (ok.clone(), block("<pre></span><span>x</pre>")),
            false,
            true,
        ),
    ];
    assert_eq!(rows.len(), 23);
    for (attack, (expected, actual), blanked_differs, text_differs) in &rows {
        let (expected, actual) = (page_with_body(expected), page_with_body(actual));
        assert_eq!(
            body_outside_highlighting(&expected) != body_outside_highlighting(&actual),
            *blanked_differs,
            "{attack}: the blanked bodies"
        );
        let text = |page: &str| body_with_highlighted_text(page, |_language| false);
        assert_eq!(
            text(&expected) != text(&actual),
            *text_differs,
            "{attack}: the bodies with highlighted text"
        );
    }
}

#[test]
fn the_text_table_is_well_formed() {
    let exempt = parse_page_gaps(PAGE_GAPS)
        .unwrap_or_else(|error| panic!("tests/html_page_gaps.tsv: {error}"))
        .into_iter()
        .filter(|row| row.component == PageComponent::Body)
        .map(|row| row.case)
        .collect::<BTreeSet<_>>();
    let cases = &fixture_suite().profiles["core"].cases;
    for (key, page, owner) in KNOWN_HIGHLIGHT_TEXT_GAPS {
        assert!(
            exempt.contains(*key),
            "{key}: no Body row of tests/html_page_gaps.tsv exempts the case"
        );
        let case = cases
            .iter()
            .find(|case| case_key(case) == *key)
            .unwrap_or_else(|| panic!("{key}: the core ledger has no such case"));
        assert!(
            is_document_page(page) && case.files.iter().any(|file| file.logical_path == *page),
            "{key}: the reference has no document page {page:?}"
        );
        assert!(
            !is_closed(owner),
            "{key} {page}: {}",
            closed_owner_error(owner)
        );
    }
    let keys = KNOWN_HIGHLIGHT_TEXT_GAPS
        .iter()
        .map(|(key, page, _owner)| (*key, *page))
        .collect::<Vec<_>>();
    assert!(
        keys.windows(2).all(|pair| pair[0] < pair[1]),
        "rows are sorted by case, then page, each once"
    );
}

/// Which checks of the page gate fail for one case, with and without a row of either table:
/// code whose text differs fails in every state but the one its text row lists, so an empty
/// text table compares more, not less. "table" is the check of tests/html_page_gaps.tsv,
/// "outside" the blanked comparison, "text" the one of highlighted text.
#[test]
fn an_empty_text_table_does_not_switch_the_text_comparison_off() {
    let content = |paragraph: &str, code: &str| {
        format!(
            "<p>{paragraph}</p>\n<div class=\"highlight-ruby notranslate\">\
             <div class=\"highlight\"><pre>{code}</pre></div></div>"
        )
    };
    let reference = content("a", "<span></span><span class=\"n\">x</span>\n");
    let other_spans = content("a", "<span></span>x\n");
    let other_text = content("a", "<span></span>y\n");
    let other_paragraph = content("b", "<span></span>x\n");
    let text_rows: &[(&str, &str, &str)] =
        &[("core/synthetic/case-1", "sub/a.html", "post-5b (lexers)")];
    let checks_that_fail = |actual: &str, body_row: bool, text_rows: &[(&str, &str, &str)]| {
        let cases = [gate_case_with_bodies("sub/a.html", &reference, actual)];
        let rows = if body_row {
            vec![page_row(PageComponent::Body)]
        } else {
            Vec::new()
        };
        page_gate_failures(&cases, &rows, text_rows)
            .iter()
            .map(|message| match message {
                message if message.starts_with("the page mismatch set") => "table",
                message if message.contains("outside their highlighted blocks") => "outside",
                message if message.contains("KNOWN_HIGHLIGHT_TEXT_GAPS") => "text",
                message => panic!("{message}"),
            })
            .collect::<Vec<_>>()
    };

    // Exempted, the text table empty.
    assert_eq!(checks_that_fail(&other_text, true, &[]), ["text"]);
    assert!(checks_that_fail(&other_spans, true, &[]).is_empty());
    // The blanked comparison sees the paragraph, and so does the text one: it keeps the page.
    assert_eq!(
        checks_that_fail(&other_paragraph, true, &[]),
        ["outside", "text"]
    );
    // Not exempted, the text table empty: the whole body is the table's check, spans included.
    for actual in [&other_text, &other_spans, &other_paragraph] {
        assert_eq!(checks_that_fail(actual, false, &[]), ["table"]);
    }
    // Listed: the row excuses the text, not what stands outside, and it must be needed.
    assert!(checks_that_fail(&other_text, true, text_rows).is_empty());
    assert_eq!(
        checks_that_fail(&other_paragraph, true, text_rows),
        ["outside"]
    );
    assert_eq!(checks_that_fail(&other_spans, true, text_rows), ["text"]);
    // A text row does not stand in for the `Body` row.
    assert_eq!(
        checks_that_fail(&other_text, false, text_rows),
        ["table", "text"]
    );
}

#[test]
fn a_page_whose_highlighted_text_differs_is_named_with_its_line() {
    let content = "<div class=\"highlight-ruby notranslate\"><div class=\"highlight\"><pre>{}</pre></div></div>";
    let cases = [gate_case_with_bodies(
        "sub/a.html",
        &content.replace("{}", "<span></span><span class=\"n\">x</span>\ny\n"),
        &content.replace("{}", "<span></span>x\n"),
    )];
    let table = [
        ("core/s/dup", "index.html", "post-5b (lexers)"),
        ("core/s/dup", "index.html", "post-5b (lexers)"),
        ("core/synthetic/case-1", "b.html", "post-5b (lexers)"),
    ];
    assert_eq!(
        page_gate_failures(&cases, &[page_row(PageComponent::Body)], &table),
        [
            "of the pages whose Body a row of tests/html_page_gaps.tsv exempts, those that differ \
             from the reference with the highlighted blocks of languages without a ported lexer \
             reduced to their text are not KNOWN_HIGHLIGHT_TEXT_GAPS: 1 regressions, 2 fixed rows, 1 duplicate rows
duplicate rows (list each page once): 1
    (\"core/s/dup\", \"index.html\", \"post-5b (lexers)\"),
    (\"core/s/dup\", \"index.html\", \"post-5b (lexers)\"),
regressions (not in KNOWN_HIGHLIGHT_TEXT_GAPS): 1
    core/synthetic/case-1 sub/a.html
        expected line 3: \"y\"
        actual line 3:   \"</pre></div></div>\"
fixed, or no Body row exempts the case (delete these rows): 2
    (\"core/s/dup\", \"index.html\", \"post-5b (lexers)\"),
    (\"core/s/dup\", \"index.html\", \"post-5b (lexers)\"),
    (\"core/synthetic/case-1\", \"b.html\", \"post-5b (lexers)\"),"
        ]
    );
}

#[test]
fn a_row_with_another_owner_or_features_than_the_census_is_reported() {
    use PageComponent::{Body, Chrome};
    let key = |case: &str, component| (case.to_string(), component);
    let row = |case: &str, component, text: &str| (key(case, component), text.to_string());
    let censuses = BTreeMap::from([
        row("core/s/a", Body, "post-5b (lexers)\tcode,page"),
        row("core/s/a", Chrome, "post-5b (lexers)\tpage"),
        row("core/s/b", Body, "?\tcode,page,?"),
    ]);
    assert!(rows_unlike_the_census(censuses.clone(), &censuses).is_empty());
    let table = [
        row("core/s/a", Body, "post-5b (lexers)\tcode"),
        row("core/s/a", Chrome, "5c\tpage"),
        row("core/s/b", Body, "post-5b (lexers)\tcode,page"),
    ];
    assert_eq!(
        rows_unlike_the_census(table, &censuses),
        [
            r#"    core/s/a Body: the table has "post-5b (lexers)\tcode", the census Some("post-5b (lexers)\tcode,page")"#,
            r#"    core/s/a Chrome: the table has "5c\tpage", the census Some("post-5b (lexers)\tpage")"#,
            r#"    core/s/b Body: the table has "post-5b (lexers)\tcode,page", the census Some("?\tcode,page,?")"#,
        ]
    );
}

/// The gates hold the exit code and the output tree of a build that ends
/// with an error, whatever the case's status: a ledger that says otherwise
/// than the build is a difference.
#[test]
#[cfg_attr(
    windows,
    ignore = "it reads the gates' cases, which do not run on Windows"
)]
fn the_exit_code_and_the_tree_of_a_build_that_fails_are_compared() {
    let case_of = |key: &str| {
        let found = gate_cases()
            .iter()
            .find(|gate_case| case_key(&gate_case.case) == key);
        found
            .unwrap_or_else(|| panic!("no case {key}"))
            .case
            .clone()
    };
    let run_root = canonical_run_root("gate-tests");
    let run = |case: &CaseRecord| {
        run_gate_case(case, &core_profile_root(), &run_root, Some("1700000000"))
            .unwrap()
            .iter()
            .map(|diagnostic| {
                (
                    diagnostic.category.clone(),
                    diagnostic.logical_path.clone(),
                    diagnostic.expected.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    let status = |expected: &str| ("status".to_string(), String::new(), expected.to_string());

    let mut build_error = case_of("core/html_projects/literalinclude");
    assert_eq!(run(&build_error), []);
    build_error.exit_code = Some(1); // the same status class
    assert_eq!(run(&build_error), [status("exit 1")]);

    let mut crash = case_of("core/environment_projects/numfig_on");
    assert_eq!(crash.files.len(), 15);
    assert_eq!(run(&crash), []);
    let gone = crash.files.remove(0).logical_path;
    crash.exit_code = Some(1);
    assert_eq!(
        run(&crash),
        [
            ("unexpected-file".to_string(), gone, String::new()),
            status("exit 1")
        ]
    );
}

/// One gate case fewer, of whichever status, fails the check.
#[test]
fn a_gate_case_that_is_gone_fails_the_count_check() {
    let case: CaseRecord = serde_json::from_value(minimal_case()).unwrap();
    let cases = |status: CaseStatus, count: usize| {
        let mut case = case.clone();
        case.status = status;
        std::iter::repeat_n(case, count)
    };
    let ledger = |built: usize, build_errors: usize, crashes: usize| {
        cases(CaseStatus::Built, built)
            .chain(cases(CaseStatus::BuildError, build_errors))
            .chain(cases(CaseStatus::ReferenceCrash, crashes))
            .collect::<Vec<_>>()
    };
    check_gate_case_counts(&ledger(1_687, 1, 3));
    for (built, build_errors, crashes) in [(1_686, 1, 3), (1_687, 0, 3), (1_687, 1, 2)] {
        let cases = ledger(built, build_errors, crashes);
        let check = std::panic::catch_unwind(|| check_gate_case_counts(&cases));
        assert!(check.is_err(), "{built} {build_errors} {crashes}");
    }
}

#[test]
fn page_gate_observes_one_row_per_case_and_component() {
    use PageComponent::{Body, Chrome, Static};
    let case: CaseRecord = serde_json::from_value(minimal_case()).unwrap();
    let diagnostics = [
        aux_diagnostic("html-body-fallback", "index.html"), // a page without Sphinx's body element
        aux_diagnostic("missing-file", "_static/basic.css"),
        aux_diagnostic("text-value", "_static/doctools.js"),
        aux_diagnostic("missing-file", "objects.inv"), // the aux gate's
        aux_diagnostic("status", ""),                  // the aux gate's
    ];
    let cases = [GateCase {
        case,
        aux: Vec::new(),
        page: page_findings(&diagnostics),
    }];
    assert_eq!(cases[0].page.len(), 3);
    let observed = page_gate_observed(&cases);
    let key = |component| ("core/synthetic/case-1".to_string(), component);
    assert_eq!(
        observed.keys().cloned().collect::<Vec<_>>(),
        [key(Body), key(Chrome), key(Static)]
    );
    assert_eq!(observed[&key(Static)].path, "_static/basic.css"); // the row's first finding
}

#[test]
fn reference_crash_census_names_the_task_that_models_the_crash() {
    let crash_case = |exception_type: &str| -> CaseRecord {
        let mut case = minimal_case();
        case["status"] = json!("reference-crash");
        case["exit_code"] = json!(2);
        case["exception_type"] = json!(exception_type);
        serde_json::from_value(case).unwrap()
    };
    // Both tasks are done: a crash case that differs is a regression of the task its rule names.
    for (exception_type, note) in [
        (
            "builtins.RecursionError",
            "reference crash builtins.RecursionError (the rule CRASH:toctree-cycle names the \
             closed owner 5b-T18a)",
        ),
        (
            "builtins.TypeError",
            "reference crash builtins.TypeError (the rule CRASH:numfig-format names the closed \
             owner 5b-T26)",
        ),
    ] {
        let census = reference_crash_census(&crash_case(exception_type));
        assert!(census.fixes.is_empty(), "{exception_type}");
        assert_eq!(census.unexplained, [note]);
    }
    let unknown = reference_crash_census(&crash_case("builtins.ValueError"));
    assert!(unknown.fixes.is_empty());
    assert_eq!(unknown.unexplained, ["reference crash builtins.ValueError"]);
}

#[test]
fn page_census_gives_each_row_to_its_last_task() {
    use PageComponent::*;
    let finding = |category: &str, path: &str| -> PageFinding {
        let findings = page_findings(&[aux_diagnostic(category, path)]);
        let [finding] = &findings[..] else {
            panic!("one finding for {category} {path}, not {findings:?}");
        };
        finding.clone()
    };
    let page = finding("html-body-fallback", "index.html");
    let genindex = finding("missing-file", "genindex.html");
    let sources = finding("missing-file", "_sources/index.rst.txt");
    let basic_css = finding("missing-file", "_static/basic.css");
    let image = finding("missing-file", "_images/dot.png");
    let download = finding("missing-file", "_downloads/0f1e2d3c/data.csv");
    let buildinfo = finding("bytes-value", ".buildinfo");
    let robots = finding("missing-file", "robots.txt");
    let layout = finding("unexpected-file", "_templates/layout.html");
    let stray = finding("unexpected-file", "stray.bin");
    let body = |body: &str| CensusInputs {
        body: body.to_string(),
        ..CensusInputs::default()
    };
    let chrome = |chrome: &str| CensusInputs {
        chrome: chrome.to_string(),
        ..CensusInputs::default()
    };
    let index_pages = |index_pages: &str| CensusInputs {
        index_pages: index_pages.to_string(),
        ..CensusInputs::default()
    };
    let static_paths = |paths: &[&str]| CensusInputs {
        static_paths: paths.iter().map(|path| path.to_string()).collect(),
        ..CensusInputs::default()
    };
    let conf_py = |conf_py: &str| CensusInputs {
        conf_py: conf_py.to_string(),
        ..CensusInputs::default()
    };
    let none = CensusInputs::default;
    let rows: Vec<(PageComponent, Vec<&PageFinding>, CensusInputs, &str, &str)> = vec![
        (
            Body,
            vec![&page],
            body(
                "<table class=\"docutils align-default\">\n\
                 <div class=\"highlight-ruby notranslate\">",
            ),
            "post-5b (lexers)",
            "lexer:ruby,page,tables",
        ),
        (
            Other,
            vec![&buildinfo],
            conf_py("project = 'P'\n"),
            "?",
            "?",
        ),
        (Other, vec![&stray], none(), "?", "?"),
    ];
    for (component, findings, inputs, owner, features) in rows {
        let census = page_census(component, &findings, &inputs);
        assert_eq!(
            (census.owner(), census.features().as_str()),
            (owner, features),
            "{} {:?} {inputs:?}",
            component.name(),
            findings
                .iter()
                .map(|finding| format!("{} {}", finding.category, finding.path))
                .collect::<Vec<_>>()
        );
    }

    // The rules of closed owners: a difference one matches is unexplained,
    // and its note names the rule.
    let rows: Vec<(PageComponent, Vec<&PageFinding>, CensusInputs, &[&str])> = vec![
        (
            Body,
            vec![&page],
            body("<p>x</p>"),
            &[
                "html-body-fallback index.html (the rule page names the closed owner 5b-T18b)",
            ],
        ),
        (
            Body,
            vec![&page],
            body("<ul class=\"simple\">"),
            &[
                "html-body-fallback index.html (the rule page names the closed owner 5b-T18b)",
                "html-body-fallback index.html (the rule lists names the closed owner 5b-T19)",
            ],
        ),
        (
            Body,
            vec![&page],
            body("<div class=\"highlight-text notranslate\">"),
            &[
                "html-body-fallback index.html (the rule page names the closed owner 5b-T18b)",
                "html-body-fallback index.html (the rule code-plain names the closed owner 5b-T20)",
            ],
        ),
        (
            Body,
            vec![&page],
            body("<div class=\"doctest highlight-default notranslate\">"),
            &[
                "html-body-fallback index.html (the rule page names the closed owner 5b-T18b)",
                "html-body-fallback index.html (the rule code names the closed owner 5b-T38)",
            ],
        ),
        (
            Body,
            vec![&page],
            body("<div class=\"highlight-rest notranslate\">"),
            &[
                "highlight language rest",
                "html-body-fallback index.html (the rule page names the closed owner 5b-T18b)",
            ],
        ),
        (
            Chrome,
            vec![&page],
            chrome("<p>x</p>"),
            &[
                "html-body-fallback index.html (the rule page names the closed owner 5b-T18b)",
            ],
        ),
        (
            Chrome,
            vec![&page],
            chrome(
                "<script defer=\"defer\" \
                 src=\"https://cdn.jsdelivr.net/npm/mathjax@3/es5/tex-mml-chtml.js\"></script>",
            ),
            &[
                "html-body-fallback index.html (the rule page names the closed owner 5b-T18b)",
                "html-body-fallback index.html (the rule mathjax names the closed owner 5b-T24)",
            ],
        ),
        (
            Chrome,
            vec![&page],
            chrome("<li><a class=\"reference internal\" href=\"#\">T</a>"),
            &[
                "html-body-fallback index.html (the rule page names the closed owner 5b-T18b)",
                "html-body-fallback index.html (the rule local-toc names the closed owner 5b-T27)",
            ],
        ),
        (
            Chrome,
            vec![&page],
            chrome("<link rel=\"next\" title=\"B\" href=\"b.html\" />"),
            &[
                "html-body-fallback index.html (the rule page names the closed owner 5b-T18b)",
                "html-body-fallback index.html (the rule relations names the closed owner 5b-T28)",
            ],
        ),
        // alabaster's `extra_nav_links`: the class, no `reference` link.
        (
            Chrome,
            vec![&page],
            chrome("<li class=\"toctree-l1\"><a href=\"https://example.org\">x</a></li>"),
            &[
                "html-body-fallback index.html (the rule page names the closed owner 5b-T18b)",
            ],
        ),
        (
            IndexPages,
            vec![&genindex],
            index_pages("<h1>Index</h1>"),
            &[
                "missing-file genindex.html (the rule index-pages names the closed owner 5b-T17)",
            ],
        ),
        (
            IndexPages,
            vec![&genindex],
            index_pages(
                "<li class=\"toctree-l1 current\">\
                 <a class=\"current reference internal\" href=\"#\">A</a>",
            ),
            &[
                "missing-file genindex.html (the rule index-pages names the closed owner 5b-T17)",
                "missing-file genindex.html (the rule sidebar-toctree names the closed owner 5b-T28)",
            ],
        ),
        (
            Sources,
            vec![&sources],
            none(),
            &[
                "missing-file _sources/index.rst.txt (the rule sources names the closed owner 5b-T18b)",
            ],
        ),
        (
            Media,
            vec![&image],
            none(),
            &[
                "missing-file _images/dot.png (the rule images names the closed owner 5b-T25a)",
            ],
        ),
        (
            Media,
            vec![&image, &download],
            none(),
            &[
                "missing-file _images/dot.png (the rule images names the closed owner 5b-T25a)",
                "missing-file _downloads/0f1e2d3c/data.csv (the rule downloads names the closed owner 5b-T26)",
            ],
        ),
        (
            Static,
            vec![&basic_css],
            static_paths(&["_static/basic.css", "_static/pygments.css"]),
            &["missing-file _static/basic.css (the rule theme-static names the closed owner 5b-T12b2)"],
        ),
        (
            Static,
            vec![&basic_css],
            static_paths(&["_static/basic.css", "_static/logo.png"]),
            &[
                "missing-file _static/basic.css (the rule theme-static names the closed owner 5b-T12b2)",
                "missing-file _static/basic.css (the rule project-static names the closed owner 5b-T12c)",
            ],
        ),
        (
            Other,
            vec![&buildinfo],
            conf_py(""),
            &["bytes-value .buildinfo (the rule buildinfo:project-default names the closed owner 5b-T10b)"],
        ),
        (
            Other,
            vec![&buildinfo],
            conf_py("project = 'L'\ncopyright = '2001-%Y, The Authors'\n"),
            &["bytes-value .buildinfo (the rule buildinfo:copyright names the closed owner 5b-T10c)"],
        ),
        (
            Other,
            vec![&buildinfo, &robots],
            conf_py(
                "project = 'S'\nhtml_static_path = ['_static']\nhtml_extra_path = ['_extra']\n",
            ),
            &[
                "bytes-value .buildinfo (the rule buildinfo:validated-paths names the closed owner 5b-T12c)",
                "missing-file robots.txt (the rule extra-path names the closed owner 5b-T12c)",
            ],
        ),
        (
            Other,
            vec![&layout],
            none(),
            &["unexpected-file _templates/layout.html (the rule m1-templates-copy names the closed owner 5b-T3)"],
        ),
    ];
    for (component, findings, inputs, notes) in rows {
        let census = page_census(component, &findings, &inputs);
        assert_eq!(census.unexplained, notes, "{} {inputs:?}", component.name());
        assert_eq!((census.owner(), census.features().as_str()), ("?", "?"));
    }
}

/// The features of a page are the causes its difference may have, not the
/// ones it has: a closed one beside an open one explains nothing away.
#[test]
fn a_page_difference_is_unexplained_when_every_cause_is_closed() {
    let findings = page_findings(&[aux_diagnostic("missing-file", "_static/a.css")]);
    let closed = [gap_fix("a", "5b-T3"), gap_fix("b", "5b-T12c")];
    let mut census = PageCensus::default();
    census.explain(&closed, &findings[0]);
    assert_eq!((census.owner(), census.features().as_str()), ("?", "?"));
    assert_eq!(census.unexplained.len(), 2);

    let mut census = PageCensus::default();
    census.explain(&[closed[0], gap_fix("c", "post-5b (lexers)")], &findings[0]);
    assert_eq!(
        (census.owner(), census.features().as_str()),
        ("post-5b (lexers)", "a,c")
    );
    assert!(census.unexplained.is_empty());
}

#[test]
fn page_gate_failure_counts_regressions_per_component_and_prints_table_lines() {
    use PageComponent::{Body, Chrome, Static};
    let key = |case: &str, component| (case.to_string(), component);
    let row = |case: &str, component, owner: &str| PageGapRow {
        case: case.to_string(),
        component,
        owner: owner.to_string(),
        features: "page".to_string(),
    };
    let rows = [
        row("core/s/dup", Body, "5b-T19"),
        row("core/s/dup", Body, "5b-T20"),
        row("core/s/fixed", Static, "5b-T12b2"),
    ];
    let page = Diagnostic {
        expected: "<p>a</p>\n".to_string(),
        actual: "<p>b</p>\n".to_string(),
        ..aux_diagnostic("html-body-fallback", "index.html")
    };
    let findings = page_findings(&[page]);
    let observed = BTreeMap::from([
        (key("core/s/new", Body), &findings[0]),
        (key("core/s/new", Chrome), &findings[0]),
    ]);
    let diff = GateDiff {
        regressions: vec![key("core/s/new", Body), key("core/s/new", Chrome)],
        fixed: vec![key("core/s/fixed", Static)],
        duplicate_rows: vec![key("core/s/dup", Body)],
    };
    assert_eq!(
        page_gate_failure(&diff, &observed, &rows),
        "the page mismatch set differs from tests/html_page_gaps.tsv: 2 regressions, 1 fixed \
         rows, 1 duplicate rows
regressions per component: Body 1, Chrome 1
duplicate rows (list each case and component once): 1
    core/s/dup\tBody\t5b-T19\tpage
    core/s/dup\tBody\t5b-T20\tpage
regressions (not in tests/html_page_gaps.tsv): 2
    core/s/new Body: index.html html-body-fallback
        expected line 1: \"<p>a</p>\"
        actual line 1:   \"<p>b</p>\"
    core/s/new Chrome: index.html html-body-fallback
        expected line 1: \"<p>a</p>\"
        actual line 1:   \"<p>b</p>\"
fixed (delete these rows): 1
    core/s/fixed\tStatic\t5b-T12b2\tpage"
    );
}

#[test]
fn aux_gate_diff_reports_regressions_and_fixed_rows() {
    use AuxComponent::{ObjectsInv, SearchIndex, Warnings};
    let key = |case: &str, component| (case.to_string(), component);
    let table: &[(&str, AuxComponent, &str)] = &[
        ("core/s/still-failing", Warnings, "F1: 5a-T8"),
        ("core/s/fixed", SearchIndex, "SI:word_: 5a-T10"),
        ("core/s/still-failing", SearchIndex, "SI:word_: 5a-T10"),
    ];
    let observed = BTreeSet::from([
        key("core/s/still-failing", Warnings),
        key("core/s/still-failing", SearchIndex),
        key("core/s/new", ObjectsInv),
    ]);
    let diff = aux_gate_diff(&observed, table);
    assert_eq!(diff.regressions, [key("core/s/new", ObjectsInv)]);
    assert_eq!(diff.fixed, [key("core/s/fixed", SearchIndex)]);
    assert!(diff.duplicate_rows.is_empty());
    assert!(!diff.is_clean());

    // A table listing exactly the observed set, each pair once, is clean.
    let exact: &[(&str, AuxComponent, &str)] = &[
        ("core/s/new", ObjectsInv, "INV:x: 5a-T10"),
        ("core/s/still-failing", Warnings, "F1: 5a-T8"),
        ("core/s/still-failing", SearchIndex, "SI:word_: 5a-T10"),
    ];
    assert!(aux_gate_diff(&observed, exact).is_clean());

    // A case and component listed twice is an error, whatever the reasons say,
    // even when the set comparison alone would pass.
    let duplicated: &[(&str, AuxComponent, &str)] = &[
        ("core/s/new", ObjectsInv, "INV:x: 5a-T10"),
        ("core/s/still-failing", Warnings, "F1: 5a-T8"),
        ("core/s/still-failing", SearchIndex, "SI:word_: 5a-T10"),
        ("core/s/still-failing", Warnings, "F1+F3: 5a-T13a"),
    ];
    let diff = aux_gate_diff(&observed, duplicated);
    assert!(diff.regressions.is_empty());
    assert!(diff.fixed.is_empty());
    assert_eq!(diff.duplicate_rows, [key("core/s/still-failing", Warnings)]);
    assert!(!diff.is_clean());
}

#[test]
fn the_census_attributes_the_5b_records() {
    for (record, family, owner) in [
        ("<SRCDIR>/index.rst:1: WARNING: Cannot scale image!\n  Could not get size from \"x.png\":\n  Requires Python Imaging Library. [docutils]", "F8", "5b-T25c"),
        ("<SRCDIR>/index.rst:1: WARNING: Could not obtain image size. :scale: option is ignored.", "F8", "5b-T25c"),
        ("<SRCDIR>/index.rst:4: WARNING: Pygments lexer name 'python   ' is not known [misc.highlighting_failure]", "F13", "5b-T38"),
        ("<SRCDIR>/index.rst:1: WARNING: Lexing literal_block 'int price = 3 @ 4;' as \"c\" resulted in an error at token: '@'. Retrying in relaxed mode. [misc.highlighting_failure]", "F13", "5b-T38"),
        ("WARNING: html_extra_path entry 'missing_extra' does not exist", "F14", "5b-T12c"),
        ("WARNING: html_static_path entry 'missing_static' does not exist", "F14", "5b-T12c"),
        ("WARNING: unsupported theme option 'no_such_option' given", "F15", "5b-T12b"),
        ("WARNING: page notes/extra matches two patterns in html_sidebars: '**' and 'notes/*'", "F16", "5b-T18b"),
        ("<SRCDIR>/index.rst:6: WARNING: toctree contains reference to document 'untitled' that doesn't have a title: no link will be generated [toc.no_title]", "F17", "5b-T28"),
        ("WARNING: The config value `epub_copyright' has type `list'; expected `str'.", "F18", "5b-T10c"),
        ("<SRCDIR>/index.rst:1: WARNING: Unparseable C cross-reference: 'int ('\nInvalid C declaration: …", "F19", "M5 (c/cpp domains)"),
        ("<SRCDIR>/index.rst:1: WARNING: Unparseable C++ cross-reference: 'int ('\nError when parsing (type) expression.\n…", "F19", "M5 (c/cpp domains)"),
    ] {
        assert_eq!(expected_only_fix(record), Some(gap_fix(family, owner)), "{record}");
    }
    assert_eq!(
        expected_only_fix("WARNING: no family knows this record"),
        None
    );
    let header = |project: &str| {
        format!("# Sphinx inventory version 2\n# Project: {project}\n# Version: \n# The remainder of this file is compressed using zlib.\nindex std:doc -1 index.html Title\n")
    };
    let mut diagnostic = aux_diagnostic("objects-inventory-value", "objects.inv");
    diagnostic.expected = header("Project name not set");
    diagnostic.actual = header("Sphinx Ultra Project");
    let census = inventory_census(&[diagnostic.clone()]);
    assert_eq!(census.reason(), "?: ?");
    let [note] = &census.unexplained[..] else {
        panic!("one note: {:?}", census.unexplained);
    };
    assert!(
        note.ends_with("(the rule INV:project names the closed owner 5b-T10b)"),
        "{note}"
    );
    diagnostic.actual = header("Sphinx Ultra Project").replace("Title", "Other");
    assert_eq!(inventory_census(&[diagnostic]).reason(), "?: ?");
}

#[test]
fn the_census_gives_an_anonymous_label_only_the_reference_lists_to_t1c() {
    let mut diagnostic = aux_diagnostic("inventory-missing-record", "objects.inv");
    diagnostic.expected = "t std:label -1 index.html#$ -".to_string();
    let rule = "(the rule INV:anon-label names the closed owner 5b-T1c)";
    let census = inventory_census(&[diagnostic.clone()]);
    assert_eq!(census.reason(), "?: ?");
    assert!(
        census.unexplained[0].ends_with(rule),
        "{:?}",
        census.unexplained
    );
    // A titled label, or an anonymous one only Ultra lists, is not that cause.
    let no_rule = |diagnostic: &Diagnostic| {
        let census = inventory_census(std::slice::from_ref(diagnostic));
        assert_eq!(census.reason(), "?: ?");
        assert!(
            !census.unexplained[0].contains("the rule"),
            "{:?}",
            census.unexplained
        );
    };
    diagnostic.expected = "t std:label -1 index.html#$ Title".to_string();
    no_rule(&diagnostic);
    diagnostic.category = "inventory-extra-record".to_string();
    diagnostic.actual = std::mem::take(&mut diagnostic.expected).replace("Title", "-");
    no_rule(&diagnostic);
}

#[test]
fn the_aux_table_names_known_owners_and_the_list_is_in_plan_order() {
    check_aux_owners(KNOWN_AUX_GAPS).unwrap_or_else(|error| panic!("KNOWN_AUX_GAPS: {error}"));
    let at = |name: &str| {
        GAP_OWNERS
            .iter()
            .position(|owner| *owner == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    assert_eq!(
        GAP_OWNERS
            .iter()
            .filter(|owner| owner.starts_with("5b-T"))
            .count(),
        57
    );
    assert!(
        at("5a-T18c") < at("5b-T1a")
            && at("5b-T30a") < at("5b-T20")
            && at("5b-T25b") < at("5b-T25a")
    );
    assert_eq!(
        &GAP_OWNERS[GAP_OWNERS.len() - 2..],
        ["5c", "post-5b (lexers)"]
    );
    assert!(at("5b-T42") < at("M5 (c/cpp domains)") && at("M5 (c/cpp domains)") < at("5c"));
    // No bare wave name is left: every owner is a task, the c/cpp milestone, `5c` or the lexer carve-out.
    assert!(GAP_OWNERS.iter().all(|owner| owner.starts_with("5a-T")
        || owner.starts_with("5b-T")
        || matches!(*owner, "M5 (c/cpp domains)" | "5c" | "post-5b (lexers)")));
}

#[test]
fn the_aux_table_refuses_a_closed_owner() {
    use AuxComponent::{ObjectsInv, Warnings};
    let row = |component, reason| check_aux_owners(&[("core/s/a", component, reason)]);
    for (component, reason, error) in [
        (Warnings, "F19: M5 (c/cpp domains)", None),
        (Warnings, "F13: post-5b (lexers)", None),
        (
            Warnings,
            "F13: 5b-T38",
            Some("core/s/a Warnings: the owner \"5b-T38\" is closed"),
        ),
        (
            Warnings,
            "F8: 5b-T25c",
            Some("core/s/a Warnings: the owner \"5b-T25c\" is closed"),
        ),
        (
            Warnings,
            "F14: 5b-T12c",
            Some("core/s/a Warnings: the owner \"5b-T12c\" is closed"),
        ),
        (
            ObjectsInv,
            "INV:project: 5b-T10b",
            Some("core/s/a ObjectsInv: the owner \"5b-T10b\" is closed"),
        ),
        (
            Warnings,
            "F2: 5a-T3",
            Some("core/s/a Warnings: the owner \"5a-T3\" is closed"),
        ),
        (
            Warnings,
            "F8: 5z",
            Some("core/s/a Warnings: unknown owner \"5z\""),
        ),
        // What the census prints for a row it explains in part.
        (
            Warnings,
            "F19+?: M5 (c/cpp domains)",
            Some("core/s/a Warnings: an unexplained difference"),
        ),
    ] {
        match (row(component, reason), error) {
            (Ok(()), None) => {}
            (Err(found), Some(error)) => assert!(found.starts_with(error), "{reason}: {found}"),
            (found, _) => panic!("{reason}: {found:?}"),
        }
    }
}

/// The closed owners are those before `FIRST_OPEN_OWNER`.
#[test]
fn every_owner_before_the_first_open_one_is_closed() {
    for owner in [
        "5a-T3", "5a-T18c", "5b-T1a", "5b-T13", "5b-T14", "5b-T30a", "5b-T28", "5b-T29", "5b-T30b",
        "5b-T38", "5b-T42",
    ] {
        assert!(is_closed(owner), "{owner}");
    }
    for owner in ["M5 (c/cpp domains)", "5c", "post-5b (lexers)"] {
        assert!(!is_closed(owner), "{owner}");
    }
}

/// A difference only a closed owner's rule matches is a regression of
/// finished work: unexplained, beside what an open owner's rule explains.
#[test]
fn the_aux_censuses_leave_a_closed_owners_difference_unexplained() {
    let expected = [
        "<SRCDIR>/index.rst:1: WARNING: Unparseable C cross-reference: ''",
        "<SRCDIR>/index.rst:4: WARNING: Pygments lexer name 'python   ' is not known \
         [misc.highlighting_failure]",
        "WARNING: Could not obtain image size. :scale: option is ignored.",
        "WARNING: html_static_path entry 'gone' does not exist",
    ];
    let case = case_with_warnings(&format!("{}\n", expected.join("\n")));
    let missing =
        |line: usize| line_diagnostic("warning-missing-line", line, expected[line - 1], "");
    let census = warning_census(&case, &[missing(1), missing(2), missing(3), missing(4)]);
    assert_eq!(
        census.fixes,
        BTreeSet::from([gap_fix("F19", "M5 (c/cpp domains)")])
    );
    assert_eq!(
        census.unexplained,
        [
            "expected only: Pygments lexer name 'python   ' is not known \
             [misc.highlighting_failure] (the rule F13 names the closed owner 5b-T38)",
            "expected only: Could not obtain image size. :scale: option is ignored. (the rule F8 \
             names the closed owner 5b-T25c)",
            "expected only: html_static_path entry 'gone' does not exist (the rule F14 names the \
             closed owner 5b-T12c)"
        ]
    );
    assert_eq!(census.reason(), "F19+?: M5 (c/cpp domains)");

    let case = case_with_warnings("");
    let extra = line_diagnostic(
        "warning-extra-line",
        1,
        "",
        "WARNING: Scale must be a number",
    );
    let census = warning_census(&case, &[extra]);
    assert_eq!(census.reason(), "?: ?");
    assert_eq!(
        census.unexplained,
        [
            "actual only: WARNING: Scale must be a number (the rule F2 names the closed owner \
             5a-T3)"
        ]
    );
}

#[test]
fn gap_census_reason_lists_families_in_order_and_the_latest_owner() {
    let census = |fixes: &[(&'static str, &'static str)], unexplained: &[&str]| GapCensus {
        fixes: fixes
            .iter()
            .map(|&(family, owner)| gap_fix(family, owner))
            .collect(),
        unexplained: unexplained.iter().map(|note| note.to_string()).collect(),
    };
    for (fixes, unexplained, reason) in [
        (
            &[
                ("F10", "5a-T13b"),
                ("F2", "5a-T3"),
                ("F8b", "5b-T25c"),
                ("F8", "5a-T14"),
            ][..],
            &[][..],
            "F2+F8+F8b+F10: 5b-T25c",
        ),
        // A family two tasks fix is listed once, under the later owner.
        (
            &[("F1", "5a-T8"), ("F1", "5a-T13a")][..],
            &[][..],
            "F1: 5a-T13a",
        ),
        // `INV:` and `SI:` causes come after the `F` families.
        (
            &[
                ("SI:word_", "5a-T10"),
                ("F4", "5a-T11"),
                ("INV:x", "5a-T10"),
            ][..],
            &[][..],
            "F4+INV:x+SI:word_: 5a-T11",
        ),
        // An unexplained difference adds a `?` family, after the others.
        (
            &[("F1", "5a-T8")][..],
            &["actual only: x"][..],
            "F1+?: 5a-T8",
        ),
        (&[][..], &[][..], ": ?"),
    ] {
        assert_eq!(census(fixes, unexplained).reason(), reason, "{fixes:?}");
    }
    assert_eq!(
        GapCensus::unattributed(["expected only: y".to_string()]).reason(),
        "?: ?"
    );
}

#[test]
#[should_panic(expected = "unknown gap owner \"5z\"")]
fn gap_census_reason_rejects_an_unknown_owner() {
    let census = GapCensus {
        fixes: BTreeSet::from([gap_fix("F1", "5z")]),
        unexplained: Vec::new(),
    };
    census.reason();
}

#[test]
fn family_sort_key_orders_numbers_then_suffixes_then_causes() {
    for (family, key) in [
        ("F2", (false, 2, "")),
        ("F10", (false, 10, "")),
        ("F8b", (false, 8, "b")),
        ("INV:x", (true, 0, "INV:x")),
        ("SI:word_", (true, 0, "SI:word_")),
        ("F", (true, 0, "F")),
        ("Fx", (true, 0, "Fx")),
        ("?", (true, 0, "?")),
    ] {
        assert_eq!(family_sort_key(family), key, "{family}");
    }
    let mut families = ["SI:a", "F10", "F8b", "?", "F2", "F8", "INV:b"];
    families.sort_by_key(|family| family_sort_key(family));
    assert_eq!(families, ["F2", "F8", "F8b", "F10", "?", "INV:b", "SI:a"]);
}

#[test]
fn warning_record_message_reads_the_lines_that_open_a_record() {
    for (line, message) in [
        ("WARNING: plain", Some("plain")),
        ("CRITICAL: boom", Some("boom")),
        (
            "<SRCDIR>/index.rst:3: ERROR: Unknown target name: \"bad\". [docutils]",
            Some("Unknown target name: \"bad\". [docutils]"),
        ),
        ("<SRCDIR>/index.rst: WARNING: no line", Some("no line")),
        ("<SRCDIR>/index.rst:: ERROR: empty line", Some("empty line")),
        ("  line 1", None),
        ("INFO: not a record", None),
        ("WARNING:no space", None),
        ("a path with spaces: WARNING: x", None),
        ("", None),
    ] {
        assert_eq!(warning_record_message(line), message, "{line:?}");
    }
}

#[test]
fn warning_records_split_at_record_lines_and_keep_continuations() {
    assert!(warning_records(&[]).is_empty());
    assert_eq!(
        warning_records(&[
            "Traceback",
            "fatal",
            "a.rst:1: WARNING: one",
            "  line 1",
            "WARNING: two",
            "b.rst:2: ERROR: three",
        ]),
        [
            "Traceback\nfatal",
            "a.rst:1: WARNING: one\n  line 1",
            "WARNING: two",
            "b.rst:2: ERROR: three",
        ]
    );
}

/// A core case whose expected warning stream is `warnings`.
fn case_with_warnings(warnings: &str) -> CaseRecord {
    CaseRecord {
        profile: "core".to_string(),
        source_set: "s".to_string(),
        case_id: "c".to_string(),
        status: CaseStatus::Built,
        exception_type: None,
        exit_code: Some(0),
        warnings: warnings.to_string(),
        excluded_reason: None,
        origin: support::html_oracle::OriginRecord {
            source_set: "s".to_string(),
            origin_path: String::new(),
            pytest_node_ids: Vec::new(),
            variants_not_captured: false,
        },
        input_files: Vec::new(),
        input_sha256: String::new(),
        tree_sha256: String::new(),
        files: Vec::new(),
        needs_json: None,
        needs_status: None,
        needs_exit_code: None,
        needs_warnings: None,
    }
}

/// A positional warning diagnostic at expected line `line`.
fn line_diagnostic(category: &str, line: usize, expected: &str, actual: &str) -> Diagnostic {
    Diagnostic {
        first_expected_line: Some(line),
        expected: expected.to_string(),
        actual: actual.to_string(),
        ..aux_diagnostic(category, "warnings")
    }
}

#[test]
fn warning_record_diff_rebuilds_the_actual_stream_from_line_diagnostics() {
    let case = case_with_warnings("a.rst:1: WARNING: one\r\n  line 1\r\na.rst:3: WARNING: two\r\n");
    let changed = line_diagnostic(
        "warning-changed-line",
        3,
        "a.rst:3: WARNING: two",
        "a.rst:3: WARNING: deux",
    );
    assert_eq!(
        warning_record_diff(&case, &[changed]),
        Ok((
            vec!["a.rst:3: WARNING: two".to_string()],
            vec!["a.rst:3: WARNING: deux".to_string()]
        ))
    );
    let extra = line_diagnostic("warning-extra-line", 4, "", "WARNING: extra");
    assert_eq!(
        warning_record_diff(&case, &[extra]),
        Ok((Vec::new(), vec!["WARNING: extra".to_string()]))
    );
}

#[test]
fn warning_record_diff_explains_what_it_cannot_rebuild() {
    let case = case_with_warnings("a.rst:1: WARNING: one\na.rst:2: WARNING: two\n");
    for (diagnostics, error) in [
        (
            vec![aux_diagnostic("objects-inventory-value", "objects.inv")],
            "objects-inventory-value is not a line diagnostic",
        ),
        (
            vec![aux_diagnostic("warning-changed-line", "warnings")],
            "warning-changed-line is not a line diagnostic",
        ),
        (
            vec![line_diagnostic(
                "warning-changed-line",
                2,
                "a.rst:2: WARNING: other",
                "x",
            )],
            "expected line 2 is not the ledger's",
        ),
        (
            vec![line_diagnostic("warning-extra-line", 5, "", "WARNING: far")],
            "actual line 3 cannot be rebuilt",
        ),
        (
            vec![
                line_diagnostic(
                    "warning-changed-line",
                    1,
                    "a.rst:1: WARNING: one",
                    "a.rst:2: WARNING: two",
                ),
                line_diagnostic(
                    "warning-changed-line",
                    2,
                    "a.rst:2: WARNING: two",
                    "a.rst:1: WARNING: one",
                ),
            ],
            "both streams hold the same records in another order",
        ),
    ] {
        assert_eq!(
            warning_record_diff(&case, &diagnostics),
            Err(error.to_string()),
            "{error}"
        );
    }
}

#[test]
fn aux_gate_failure_lists_duplicates_regressions_and_fixed_rows() {
    use AuxComponent::{ObjectsInv, SearchIndex, Warnings};
    let key = |case: &str, component| (case.to_string(), component);
    let table: &[(&str, AuxComponent, &str)] = &[
        ("core/s/dup", Warnings, "F1: 5a-T8"),
        ("core/s/dup", Warnings, "F3: 5a-T13a"),
        ("core/s/fixed", SearchIndex, "SI:x: 5b-T25c"),
    ];
    let diff = AuxGateDiff {
        regressions: vec![key("core/s/new", Warnings), key("core/s/eol", ObjectsInv)],
        fixed: vec![key("core/s/fixed", SearchIndex)],
        duplicate_rows: vec![key("core/s/dup", Warnings)],
    };
    let first_diagnostics = BTreeMap::from([
        (
            key("core/s/new", Warnings),
            Diagnostic {
                expected: "same\nexpected".to_string(),
                actual: "same\nactual".to_string(),
                detail: "line 2".to_string(),
                ..aux_diagnostic("warning-changed-line", "warnings")
            },
        ),
        (
            key("core/s/eol", ObjectsInv),
            Diagnostic {
                expected: "same\n".to_string(),
                actual: "same".to_string(),
                ..aux_diagnostic("objects-inventory-value", "objects.inv")
            },
        ),
    ]);
    assert_eq!(
        aux_gate_failure(&diff, &first_diagnostics, table),
        "the aux mismatch set differs from KNOWN_AUX_GAPS: 2 regressions, 1 fixed rows, \
         1 duplicate rows
duplicate rows (list each case and component once): 1
    (\"core/s/dup\", AuxComponent::Warnings, \"F1: 5a-T8\"),
    (\"core/s/dup\", AuxComponent::Warnings, \"F3: 5a-T13a\"),
regressions (not in KNOWN_AUX_GAPS): 2
    core/s/new Warnings: warning-changed-line (line 2)
        expected line 2: \"expected\"
        actual line 2:   \"actual\"
    core/s/eol ObjectsInv: objects-inventory-value (synthetic)
        only a final line break differs
fixed (delete these rows): 1
    (\"core/s/fixed\", AuxComponent::SearchIndex, \"SI:x: 5b-T25c\"),"
    );
}

/// Every `(case_key, component)` pair of every core case the aux gate runs
/// whose output differs from the oracle today, checked strictly by
/// `html_oracle_aux_gate`; `html_oracle_aux_census` prints the current set as
/// rows. A row's reason is `"<families>: <owner>"`:
/// every fix family its mismatch holds (`F1`…`F19` for the warning stream,
/// F13 to F19 being the records of `MISSING_LOGGER_FIXES` past wave 5a:
/// highlighting, the static and extra paths, theme options, sidebar
/// patterns, the sidebar toctree's untitled entries, `epub_copyright`, the
/// c and cpp domains' unparseable cross-references;
/// `SI:<cause>` for `searchindex.js`, `INV:<cause>` for `objects.inv`,
/// `CRASH:<cause>` for both rows of a reference-crash case, the crash the
/// owner models, by `REFERENCE_CRASH_FIXES`) and
/// the latest task that fixes one of them. Rows stay one per line, as the
/// census prints them, so a task deletes or re-attributes a row by editing
/// one line and a grep for an owner shows whole rows.
#[rustfmt::skip]
const KNOWN_AUX_GAPS: &[(&str, AuxComponent, &str)] = &[
    ("core/sphinx_read_snippets/sphinx_read-0758", AuxComponent::Warnings, "F19: M5 (c/cpp domains)"),
    ("core/sphinx_read_snippets/sphinx_read-0759", AuxComponent::Warnings, "F19: M5 (c/cpp domains)"),
    ("core/sphinx_read_snippets/sphinx_read-0761", AuxComponent::Warnings, "F19: M5 (c/cpp domains)"),
];

/// Every page of a case with a `Body` row in tests/html_page_gaps.tsv whose body differs from the
/// reference even with the highlighted blocks of languages without a ported lexer reduced to
/// their text (`body_with_highlighted_text`), as `(case_key, page, owner)`, checked strictly by
/// `html_oracle_page_gate`. A row excuses the page's highlighted blocks, their line numbers
/// included; what stands outside the blocks stays compared. The comparison does not depend on the
/// table: with no row in it, every exempted page must have its code right to the character. The
/// exhaustive run reads no row of it.
#[rustfmt::skip]
const KNOWN_HIGHLIGHT_TEXT_GAPS: &[(&str, &str, &str)] = &[];
