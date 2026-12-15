//! Every intersphinx test is offline: inventories come from the committed
//! `tests/fixtures/inventories/*.inv` bytes or are built in-process, and the
//! remote half is exercised through an injected [`InventoryFetcher`] — the
//! same approach Sphinx's own suite takes (research spec §5).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use super::*;

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/inventories")
}

fn fixture_bytes(name: &str) -> Vec<u8> {
    std::fs::read(fixtures_dir().join(name))
        .unwrap_or_else(|e| panic!("fixture {name} must be readable: {e}"))
}

/// A version-2 inventory built from entry lines, framed exactly as
/// `InventoryFile.dump` frames one.
fn inventory_bytes(project: &str, version: &str, entries: &[&str]) -> Vec<u8> {
    let mut out = format!(
        "# Sphinx inventory version 2\n\
         # Project: {project}\n\
         # Version: {version}\n\
         # The remainder of this file is compressed using zlib.\n"
    )
    .into_bytes();
    let mut body = String::new();
    for entry in entries {
        body.push_str(entry);
        body.push('\n');
    }
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(9));
    encoder.write_all(body.as_bytes()).unwrap();
    out.extend_from_slice(&encoder.finish().unwrap());
    out
}

#[derive(Default)]
struct MockFetcher {
    routes: BTreeMap<String, Vec<u8>>,
    calls: RefCell<Vec<String>>,
}

impl MockFetcher {
    fn with(url: &str, body: Vec<u8>) -> Self {
        Self {
            routes: BTreeMap::from([(url.to_string(), body)]),
            calls: RefCell::new(Vec::new()),
        }
    }
}

impl InventoryFetcher for MockFetcher {
    fn fetch(&self, url: &str, _http: &HttpConfig) -> anyhow::Result<Vec<u8>> {
        self.calls.borrow_mut().push(url.to_string());
        self.routes
            .get(url)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("mock has no route for {url}"))
    }
}

/// A fetcher that refuses every call — proof that a code path never went to
/// the network.
struct NoNetwork;

impl InventoryFetcher for NoNetwork {
    fn fetch(&self, url: &str, _http: &HttpConfig) -> anyhow::Result<Vec<u8>> {
        panic!("the network must not be reached; something asked for {url}")
    }
}

fn mapping(entries: &[(&str, &str, &[Option<&str>])]) -> IntersphinxMapping {
    entries
        .iter()
        .map(|(name, uri, locations)| {
            (
                (*name).to_string(),
                (
                    (*uri).to_string(),
                    locations
                        .iter()
                        .map(|l| l.map(str::to_string))
                        .collect::<Vec<_>>(),
                ),
            )
        })
        .collect()
}

fn load(
    mapping: &IntersphinxMapping,
    srcdir: &Path,
    fetcher: &dyn InventoryFetcher,
) -> LoadOutcome {
    let http = HttpConfig::default();
    load_mappings(
        &LoadRequest {
            mapping,
            srcdir,
            cache_dir: None,
            cache_limit: 5,
            now: 1_700_000_000,
            http: &http,
        },
        fetcher,
    )
    .expect("these mappings all satisfy the project invariants")
}

/// A `conf.py` dict literal, through the real conf.py literal parser — the
/// only thing that ever feeds [`validate_mapping`] in a build.
fn conf_value(literal: &str) -> JsonValue {
    crate::python_config::parse_python_literal(literal)
        .unwrap_or_else(|e| panic!("the conf.py literal must parse: {e}"))
}

fn query<'a>(reftype: &'a str, reftarget: &'a str) -> XrefQuery<'a> {
    XrefQuery {
        refdomain: "std",
        reftype,
        reftarget,
        refexplicit: false,
        refdoc: "index",
        contnode_text: reftarget,
    }
}

fn isx_from(inventories: &[(&str, Vec<u8>, &str)]) -> Intersphinx {
    let mut data = IntersphinxData::default();
    for (name, bytes, uri) in inventories {
        let inventory = InventoryFile::loads(bytes, uri).expect("fixture inventory parses");
        for (objtype, objects) in &inventory.data {
            data.main
                .data
                .entry(objtype.clone())
                .or_default()
                .extend(objects.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        data.named.insert((*name).to_string(), inventory);
    }
    Intersphinx {
        data,
        disabled_reftypes: BTreeSet::from(["std:doc".to_string()]),
        resolve_self: String::new(),
    }
}

// ---------------------------------------------------------------------------
// 1. mapping validation — the eight exact texts
// ---------------------------------------------------------------------------

#[test]
fn a_well_formed_mapping_normalises_to_uri_and_locations() {
    let raw = conf_value(
        "{\n\
         'python': ('https://docs.python.org/3', None),\n\
         'local': ('https://example.org/', 'local.inv'),\n\
         'pair': ('https://two.example/', ('a.inv', None)),\n\
         }\n",
    );
    let (mapping, errors) = validate_mapping(&raw);

    assert!(errors.is_empty(), "unexpected errors: {errors:?}");
    assert_eq!(
        mapping["python"],
        ("https://docs.python.org/3".to_string(), vec![None])
    );
    assert_eq!(
        mapping["local"],
        (
            "https://example.org/".to_string(),
            vec![Some("local.inv".to_string())]
        ),
        "a bare string location is wrapped into a one-element tuple"
    );
    assert_eq!(
        mapping["pair"],
        (
            "https://two.example/".to_string(),
            vec![Some("a.inv".to_string()), None]
        )
    );
}

#[test]
fn mapping_validation_reports_sphinxs_exact_error_texts() {
    // 1: empty project identifier.
    let (_, errors) = validate_mapping(&conf_value("{'': ('https://x/', None)}\n"));
    assert_eq!(
        errors,
        vec![
            "Invalid intersphinx project identifier `''` in intersphinx_mapping. \
             Project identifiers must be non-empty strings."
        ]
    );

    // 2: value is not a two-element sequence at all.
    let (_, errors) = validate_mapping(&conf_value("{'p': 'https://x/'}\n"));
    assert_eq!(
        errors,
        vec![
            "Invalid value `'https://x/'` in intersphinx_mapping['p']. \
             Expected a two-element tuple or list."
        ]
    );

    // 3: a sequence of the wrong arity.
    let (_, errors) = validate_mapping(&conf_value("{'p': ['https://x/', None, 'extra']}\n"));
    assert_eq!(
        errors,
        vec![
            "Invalid value `['https://x/', None, 'extra']` in intersphinx_mapping['p']. \
             Values must be a (target URI, inventory locations) pair."
        ]
    );

    // 4: an empty or non-string target URI.
    let (_, errors) = validate_mapping(&conf_value("{'p': ('', None)}\n"));
    assert_eq!(
        errors,
        vec![
            "Invalid target URI value `''` in intersphinx_mapping['p'][0]. \
             Target URIs must be unique non-empty strings."
        ]
    );
    let (_, errors) = validate_mapping(&conf_value("{'p': (None, None)}\n"));
    assert_eq!(
        errors,
        vec![
            "Invalid target URI value `None` in intersphinx_mapping['p'][0]. \
             Target URIs must be unique non-empty strings."
        ]
    );

    // 5: two projects claiming the same target URI. Entries are visited in
    // key order, so 'aaa' is the one that claims it first.
    let (mapping, errors) = validate_mapping(&conf_value(
        "{'zzz': ('https://x/', None), 'aaa': ('https://x/', None)}\n",
    ));
    assert_eq!(
        errors,
        vec![
            "Invalid target URI value `'https://x/'` in intersphinx_mapping['zzz'][0]. \
             Target URIs must be unique (other instance in intersphinx_mapping['aaa'])."
        ]
    );
    assert!(mapping.contains_key("aaa") && !mapping.contains_key("zzz"));

    // 6: an inventory location that is neither None nor a non-empty string.
    let (_, errors) = validate_mapping(&conf_value("{'p': ('https://x/', ('', 'ok.inv'))}\n"));
    assert_eq!(
        errors,
        vec![
            "Invalid inventory location value `''` in intersphinx_mapping['p'][1]. \
             Inventory locations must be non-empty strings or None."
        ]
    );
    let (_, errors) = validate_mapping(&conf_value("{'p': ('https://x/', 42)}\n"));
    assert_eq!(
        errors,
        vec![
            "Invalid inventory location value `42` in intersphinx_mapping['p'][1]. \
             Inventory locations must be non-empty strings or None."
        ]
    );

    // `%r` of a float is its `repr()`. Sphinx 9.1.0's stream, probed.
    let (_, errors) = validate_mapping(&conf_value(
        "{'p': ('https://x/', 0.00001), 'q': 0.0000001, 'r': (1e16, None)}\n",
    ));
    assert_eq!(
        errors,
        vec![
            "Invalid inventory location value `1e-05` in intersphinx_mapping['p'][1]. \
             Inventory locations must be non-empty strings or None.",
            "Invalid value `1e-07` in intersphinx_mapping['q']. \
             Expected a two-element tuple or list.",
            "Invalid target URI value `1e+16` in intersphinx_mapping['r'][0]. \
             Target URIs must be unique non-empty strings.",
        ]
    );
}

#[test]
fn the_config_error_counts_its_errors_the_way_sphinx_does() {
    assert_eq!(
        mapping_config_error(1),
        "Invalid `intersphinx_mapping` configuration (1 error)."
    );
    assert_eq!(
        mapping_config_error(3),
        "Invalid `intersphinx_mapping` configuration (3 errors)."
    );
}

// ---------------------------------------------------------------------------
// 2. loading
// ---------------------------------------------------------------------------

#[test]
fn a_local_inventory_location_is_read_relative_to_the_source_directory() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join("local.inv"),
        fixture_bytes("std_objects_and_docs.inv"),
    )
    .unwrap();

    let mapping = mapping(&[("other", "https://example.org/v1/", &[Some("local.inv")])]);
    // NoNetwork proves a local location never reaches the fetcher.
    let outcome = load(&mapping, tmp.path(), &NoNetwork);

    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);
    assert_eq!(
        outcome.data.named["other"]
            .get("std:label", "example")
            .map(|item| item.uri.as_str()),
        Some("https://example.org/v1/b.html#example"),
        "the item URI is joined against the *target* URI, not the file location"
    );
    assert_eq!(
        outcome.data.main.get("std:label", "example"),
        outcome.data.named["other"].get("std:label", "example"),
        "a single project's entries are also in the merged main inventory"
    );
    assert_eq!(
        outcome.infos.first().map(String::as_str),
        Some("loading intersphinx inventory 'other' from local.inv ...")
    );
}

#[test]
fn a_null_location_means_objects_inv_under_the_target_uri() {
    let mapping = mapping(&[("remote", "https://example.org/v1/", &[None])]);
    let fetcher = MockFetcher::with(
        "https://example.org/v1/objects.inv",
        fixture_bytes("std_objects_and_docs.inv"),
    );
    let outcome = load(&mapping, Path::new("/nonexistent"), &fetcher);

    assert_eq!(
        fetcher.calls.borrow().as_slice(),
        ["https://example.org/v1/objects.inv"]
    );
    assert!(outcome.data.inventory_exists("remote"));
}

#[test]
fn a_failing_location_falls_through_to_the_next_one() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join("good.inv"),
        fixture_bytes("std_objects_and_docs.inv"),
    )
    .unwrap();

    let mapping = mapping(&[(
        "other",
        "https://example.org/v1/",
        &[Some("missing.inv"), Some("good.inv")],
    )]);
    let outcome = load(&mapping, tmp.path(), &NoNetwork);

    assert!(
        outcome.data.inventory_exists("other"),
        "the second location must be tried"
    );
    assert!(
        outcome.warnings.is_empty(),
        "a working alternative is an info, not a warning: {:?}",
        outcome.warnings
    );
    assert!(outcome.infos.iter().any(|info| info
        == "encountered some issues with some of the inventories, \
            but they had working alternatives:"));
    assert!(
        outcome.infos.iter().any(|info| info.starts_with(
            "intersphinx inventory 'missing.inv' not readable due to FileNotFoundError:"
        )),
        "infos: {:?}",
        outcome.infos
    );
}

/// A local inventory that cannot be opened reads as Python's `str(err)` of
/// the failed `open(srcdir / inv_location)`: `[Errno N] <strerror>:
/// <repr of the path>`, the path joined as pathlib joins it (no `.`
/// component, the platform's separator). Sphinx 9.1.0, probed:
/// the WARNING when every location fails (`S/t19b5b/base/missing_only.out`,
/// `missing_two.out`, `missing_dot.out`, `missing_dir.out`), the INFO when
/// another location works (`S/t19b5b/base/missing_alt.info.out`).
#[test]
fn a_missing_local_inventory_reads_like_pythons_file_not_found_error() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join("good.inv"),
        fixture_bytes("std_objects_and_docs.inv"),
    )
    .unwrap();
    let not_found = |location: &str, path: &Path| {
        format!(
            "intersphinx inventory {} not readable due to FileNotFoundError: \
             [Errno 2] No such file or directory: {}",
            py_repr_str(location),
            py_repr_str(&path.to_string_lossy())
        )
    };
    let all_failed = "failed to reach any of the inventories with the following issues:\n";

    let outcome = load(
        &mapping(&[(
            "python",
            "https://docs.example.invalid/",
            &[Some("python.inv")],
        )]),
        tmp.path(),
        &NoNetwork,
    );
    assert_eq!(
        outcome.warnings,
        vec![format!(
            "{all_failed}{}",
            not_found("python.inv", &tmp.path().join("python.inv"))
        )]
    );

    let outcome = load(
        &mapping(&[(
            "python",
            "https://docs.example.invalid/",
            &[Some("python.inv"), Some("sub/other.inv")],
        )]),
        tmp.path(),
        &NoNetwork,
    );
    assert_eq!(
        outcome.warnings,
        vec![format!(
            "{all_failed}{}\n{}",
            not_found("python.inv", &tmp.path().join("python.inv")),
            not_found("sub/other.inv", &tmp.path().join("sub").join("other.inv"))
        )]
    );

    let outcome = load(
        &mapping(&[(
            "python",
            "https://docs.example.invalid/",
            &[Some("./python.inv")],
        )]),
        tmp.path(),
        &NoNetwork,
    );
    assert_eq!(
        outcome.warnings,
        vec![format!(
            "{all_failed}{}",
            not_found("./python.inv", &tmp.path().join("python.inv"))
        )],
        "pathlib drops the `.` component"
    );

    let outcome = load(
        &mapping(&[(
            "python",
            "https://docs.example.invalid/",
            &[Some("python.inv"), Some("good.inv")],
        )]),
        tmp.path(),
        &NoNetwork,
    );
    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);
    assert_eq!(
        outcome.infos,
        vec![
            "loading intersphinx inventory 'python' from python.inv ...".to_string(),
            "loading intersphinx inventory 'python' from good.inv ...".to_string(),
            "encountered some issues with some of the inventories, \
             but they had working alternatives:"
                .to_string(),
            not_found("python.inv", &tmp.path().join("python.inv")),
        ]
    );
}

/// A directory where the inventory should be: Python's `IsADirectoryError`
/// text, probed on macOS (`S/t19b5b/base/missing_dir.out`). On Windows
/// `open` fails with a `PermissionError` instead, so the row is Unix-only.
#[cfg(unix)]
#[test]
fn a_directory_for_a_local_inventory_reads_like_pythons_is_a_directory_error() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::create_dir(tmp.path().join("sub")).unwrap();
    let outcome = load(
        &mapping(&[("python", "https://docs.example.invalid/", &[Some("sub")])]),
        tmp.path(),
        &NoNetwork,
    );
    assert_eq!(
        outcome.warnings,
        vec![format!(
            "failed to reach any of the inventories with the following issues:\n\
             intersphinx inventory 'sub' not readable due to IsADirectoryError: \
             [Errno 21] Is a directory: {}",
            py_repr_str(&tmp.path().join("sub").to_string_lossy())
        )]
    );
}

#[test]
fn every_location_failing_is_one_warning_listing_all_of_them() {
    let tmp = tempfile::TempDir::new().unwrap();
    let mapping = mapping(&[(
        "other",
        "https://example.org/v1/",
        &[Some("a.inv"), Some("b.inv")],
    )]);
    let outcome = load(&mapping, tmp.path(), &NoNetwork);

    assert!(outcome.data.is_empty());
    assert_eq!(outcome.warnings.len(), 1);
    let warning = &outcome.warnings[0];
    assert!(
        warning.starts_with("failed to reach any of the inventories with the following issues:\n"),
        "{warning}"
    );
    assert!(
        warning.contains("'a.inv'") && warning.contains("'b.inv'"),
        "{warning}"
    );
}

#[test]
fn a_parse_failure_is_relabelled_as_an_unsupported_inventory_version() {
    // `_load_inventory` wraps *any* ValueError from the parser as an
    // unsupported-version error, header failures included
    // (`_load.py:377-385`).
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join("bad.inv"),
        fixture_bytes("err_invalid_header.inv"),
    )
    .unwrap();

    let mapping = mapping(&[("other", "https://example.org/v1/", &[Some("bad.inv")])]);
    let outcome = load(&mapping, tmp.path(), &NoNetwork);

    assert_eq!(
        outcome.warnings,
        vec![
            "failed to reach any of the inventories with the following issues:\n\
             unknown or unsupported inventory version: \
             ValueError('invalid inventory header: Not a Sphinx inventory header')"
        ]
    );
}

#[test]
fn the_disk_cache_short_circuits_a_remote_fetch_until_it_expires() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_dir = tmp.path().join(CACHE_DIR_NAME);
    let http = HttpConfig::default();
    let mapping = mapping(&[("remote", "https://example.org/v1/", &[None])]);
    let fetcher = MockFetcher::with(
        "https://example.org/v1/objects.inv",
        fixture_bytes("std_objects_and_docs.inv"),
    );

    let request = |now: i64, cache_limit: i64| LoadRequest {
        mapping: &mapping,
        srcdir: tmp.path(),
        cache_dir: Some(cache_dir.clone()),
        cache_limit,
        now,
        http: &http,
    };
    // The expiry basis is the cached *file's* mtime, which the filesystem
    // stamps with the real clock — so `now` has to be anchored to that, and
    // only the offsets are synthetic.
    let real_now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;

    // Cold: fetched, and the raw bytes are written to the disk cache.
    let outcome = load_mappings(&request(real_now, 5), &fetcher).unwrap();
    assert!(outcome.data.inventory_exists("remote"));
    assert_eq!(fetcher.calls.borrow().len(), 1);
    assert!(cache_dir.join("remote_objects.inv").is_file());

    // Warm: the disk copy is fresh, so the fetcher is never called again.
    let outcome = load_mappings(&request(real_now, 5), &NoNetwork).unwrap();
    assert!(outcome.data.inventory_exists("remote"));

    // Expired: `now` is a year on with a 5-day limit, so it re-fetches.
    let outcome = load_mappings(&request(real_now + 365 * 86400, 5), &fetcher).unwrap();
    assert!(outcome.data.inventory_exists("remote"));
    assert_eq!(
        fetcher.calls.borrow().len(),
        2,
        "the stale copy is refetched"
    );

    // A negative limit never expires: back to the disk copy, no network.
    let outcome = load_mappings(&request(real_now + 365 * 86400, -1), &NoNetwork).unwrap();
    assert!(outcome.data.inventory_exists("remote"));
}

/// The disk file is keyed by project name alone: after the project's target
/// URI changes, Sphinx reads it while it is fresh (its memory, pruned of
/// the old URI, holds nothing for the new one, `_load.py:164-173`,
/// `:264-280`), and links the bytes fetched from the old URI against the
/// new one; nothing is fetched (probe
/// `scratchpad/t17c-fix3/p5_intersphinx_cache.py`, `target_uri_change`).
#[test]
fn a_moved_target_uri_links_the_cached_inventory_against_the_new_uri() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_dir = tmp.path().join(CACHE_DIR_NAME);
    let http = HttpConfig::default();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let load = |target: &str, fetcher: &dyn InventoryFetcher| {
        let mapping = mapping(&[("remote", target, &[None])]);
        let request = LoadRequest {
            mapping: &mapping,
            srcdir: tmp.path(),
            cache_dir: Some(cache_dir.clone()),
            cache_limit: 5,
            now,
            http: &http,
        };
        load_mappings(&request, fetcher).unwrap()
    };
    let uris = |outcome: &LoadOutcome| -> Vec<String> {
        outcome.data.named["remote"]
            .data
            .values()
            .flat_map(|objects| objects.values().map(|item| item.uri.clone()))
            .collect()
    };

    let fetcher = MockFetcher::with(
        "https://example.org/v1/objects.inv",
        fixture_bytes("std_objects_and_docs.inv"),
    );
    let cold = load("https://example.org/v1/", &fetcher);
    assert!(!uris(&cold).is_empty());
    assert!(uris(&cold)
        .iter()
        .all(|uri| uri.starts_with("https://example.org/v1/")));

    let moved = load("https://example.org/v2/", &NoNetwork);
    assert_eq!(
        uris(&moved),
        uris(&cold)
            .iter()
            .map(|uri| uri.replacen("/v1/", "/v2/", 1))
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_local_location_is_re_read_even_when_a_disk_cache_exists() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_dir = tmp.path().join(CACHE_DIR_NAME);
    std::fs::create_dir_all(&cache_dir).unwrap();
    // A disk cache entry that would satisfy a *remote* location.
    std::fs::write(
        cache_dir.join("other_objects.inv"),
        fixture_bytes("std_objects_and_docs.inv"),
    )
    .unwrap();
    // The local file says something different, and must win.
    std::fs::write(
        tmp.path().join("local.inv"),
        inventory_bytes("local", "1.0", &["only-here std:label -1 x.html#$ -"]),
    )
    .unwrap();

    let http = HttpConfig::default();
    let mapping = mapping(&[("other", "https://example.org/v1/", &[Some("local.inv")])]);
    let outcome = load_mappings(
        &LoadRequest {
            mapping: &mapping,
            srcdir: tmp.path(),
            cache_dir: Some(cache_dir),
            cache_limit: 5,
            now: 1_700_000_000,
            http: &http,
        },
        &NoNetwork,
    )
    .unwrap();

    assert!(outcome.data.named["other"].contains("std:label", "only-here"));
    assert!(
        !outcome.data.named["other"].contains("std:label", "example"),
        "the disk cache must not shadow a local file"
    );
}

#[test]
fn merged_inventories_shadow_by_name_then_expiry() {
    // Two projects define the same label; the merge sorts by (name, expiry)
    // and later entries overwrite earlier ones, so 'bbb' wins over 'aaa'.
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join("a.inv"),
        inventory_bytes("A", "1", &["shared std:label -1 a.html#$ From A"]),
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("b.inv"),
        inventory_bytes("B", "1", &["shared std:label -1 b.html#$ From B"]),
    )
    .unwrap();

    let mapping = mapping(&[
        ("aaa", "https://a.example/", &[Some("a.inv")]),
        ("bbb", "https://b.example/", &[Some("b.inv")]),
    ]);
    let outcome = load(&mapping, tmp.path(), &NoNetwork);

    assert_eq!(
        outcome.data.main.get("std:label", "shared").unwrap().uri,
        "https://b.example/b.html#shared"
    );
    assert_eq!(
        outcome.data.named["aaa"]
            .get("std:label", "shared")
            .unwrap()
            .uri,
        "https://a.example/a.html#shared",
        "the per-project inventories keep their own copy"
    );
}

#[test]
fn safe_url_hides_the_password_and_leaves_everything_else_alone() {
    assert_eq!(
        safe_url("https://user:12345@example.com/objects.inv"),
        "https://user@example.com/objects.inv"
    );
    assert_eq!(
        safe_url("https://example.com/objects.inv"),
        "https://example.com/objects.inv"
    );
    assert_eq!(safe_url("local.inv"), "local.inv");
}

#[test]
fn a_redirect_only_rewrites_a_target_uri_that_pointed_at_the_inventory() {
    // The three forms Sphinx accepts as "the target URI is this inventory's
    // own directory" (`_load.py:414-419`).
    for target in [
        "https://old.example/objects.inv",
        "https://old.example",
        "https://old.example/",
    ] {
        assert_eq!(
            redirect_target_uri(
                "https://old.example/objects.inv",
                "https://new.example/objects.inv",
                target
            ),
            "https://new.example"
        );
    }
    assert_eq!(
        redirect_target_uri(
            "https://old.example/objects.inv",
            "https://new.example/objects.inv",
            "https://docs.example/somewhere-else/"
        ),
        "https://docs.example/somewhere-else/",
        "an unrelated target URI is left alone"
    );
    assert_eq!(
        redirect_target_uri(
            "https://x/objects.inv",
            "https://x/objects.inv",
            "https://x"
        ),
        "https://x",
        "no redirect, no rewrite"
    );
}

// ---------------------------------------------------------------------------
// 3. resolution
// ---------------------------------------------------------------------------

fn std_isx() -> Intersphinx {
    isx_from(&[(
        "other",
        fixture_bytes("std_objects_and_docs.inv"),
        "https://example.org/v1/",
    )])
}

#[test]
fn a_label_resolves_through_the_merged_inventory() {
    let isx = std_isx();
    let mut diagnostics = Vec::new();
    let outcome = isx.resolve_detect(&query("ref", "explicit-target"), &mut diagnostics);

    assert_eq!(
        outcome,
        HookOutcome::Resolved(Resolution {
            refuri: "https://example.org/v1/index.html#explicit-target".to_string(),
            reftitle: "(in fixture)".to_string(),
            title: Some("Explicit Target Section".to_string()),
        })
    );
    assert!(diagnostics.is_empty());
}

#[test]
fn the_disabled_reftypes_matrix_matches_sphinxs() {
    let isx = std_isx();
    let mut diagnostics = Vec::new();

    // Default `['std:doc']`: a bare `:doc:` is blocked...
    assert_eq!(
        isx.resolve_detect(&query("doc", "a"), &mut diagnostics),
        HookOutcome::Missing
    );
    // ...but the `inv:target` form bypasses disabling entirely.
    assert!(matches!(
        isx.resolve_detect(&query("doc", "other:a"), &mut diagnostics),
        HookOutcome::Resolved(_)
    ));
    // ...and so does an explicit inventory (what `:external:` uses).
    assert!(isx
        .resolve_in_inventory("other", &query("doc", "a"), &mut diagnostics)
        .is_some());
    // A reftype that is not disabled still resolves bare.
    assert!(matches!(
        isx.resolve_detect(&query("ref", "example"), &mut diagnostics),
        HookOutcome::Resolved(_)
    ));

    // `['std:*']` blocks every bare std reference.
    let mut all_std = std_isx();
    all_std.disabled_reftypes = BTreeSet::from(["std:*".to_string()]);
    assert_eq!(
        all_std.resolve_detect(&query("ref", "example"), &mut diagnostics),
        HookOutcome::Missing
    );
    assert!(matches!(
        all_std.resolve_detect(&query("ref", "other:example"), &mut diagnostics),
        HookOutcome::Resolved(_)
    ));

    // `['*']` blocks every bare reference at all.
    let mut everything = std_isx();
    everything.disabled_reftypes = BTreeSet::from(["*".to_string()]);
    assert_eq!(
        everything.resolve_detect(&query("ref", "example"), &mut diagnostics),
        HookOutcome::Missing
    );
    assert!(matches!(
        everything.resolve_detect(&query("ref", "other:example"), &mut diagnostics),
        HookOutcome::Resolved(_)
    ));

    // No disabling at all: `:doc:` resolves bare.
    let mut nothing = std_isx();
    nothing.disabled_reftypes = BTreeSet::new();
    assert!(matches!(
        nothing.resolve_detect(&query("doc", "a"), &mut diagnostics),
        HookOutcome::Resolved(_)
    ));
}

#[test]
fn an_unknown_inventory_prefix_is_simply_unresolved() {
    let isx = std_isx();
    let mut diagnostics = Vec::new();
    assert_eq!(
        isx.resolve_detect(&query("ref", "nosuchinv:example"), &mut diagnostics),
        HookOutcome::Missing
    );
    assert!(diagnostics.is_empty());
}

#[test]
fn a_target_prefixed_with_intersphinx_resolve_self_goes_back_to_the_local_domain() {
    let mut isx = std_isx();
    isx.resolve_self = "other".to_string();
    let mut diagnostics = Vec::new();

    // `other:` names *this* project, so the prefix is stripped and the
    // caller retries locally rather than resolving into the inventory.
    assert_eq!(
        isx.resolve_detect(&query("ref", "other:example"), &mut diagnostics),
        HookOutcome::SelfReferential("example".to_string())
    );
    // A target with no prefix is unaffected.
    assert!(matches!(
        isx.resolve_detect(&query("ref", "example"), &mut diagnostics),
        HookOutcome::Resolved(_)
    ));
}

#[test]
fn only_labels_and_terms_fall_back_to_a_case_insensitive_match() {
    let isx = isx_from(&[(
        "other",
        inventory_bytes(
            "fixture",
            "",
            &[
                "a term std:term -1 g.html#term-a-term -",
                "MixedLabel std:label -1 p.html#$ -",
                "MixedDoc std:doc -1 d.html -",
            ],
        ),
        "https://example.org/v1/",
    )]);
    let mut diagnostics = Vec::new();

    assert!(
        matches!(
            isx.resolve_detect(&query("term", "A TERM"), &mut diagnostics),
            HookOutcome::Resolved(_)
        ),
        "std:term folds case"
    );
    assert!(
        matches!(
            isx.resolve_detect(&query("ref", "mixedlabel"), &mut diagnostics),
            HookOutcome::Resolved(_)
        ),
        "std:label folds case"
    );
    // `std:doc` is not one of the two, so the same trick fails there — with
    // disabling switched off, so it is the case rule under test and not the
    // default `['std:doc']` block.
    let mut docs = isx.clone();
    docs.disabled_reftypes = BTreeSet::new();
    assert!(matches!(
        docs.resolve_detect(&query("doc", "MixedDoc"), &mut diagnostics),
        HookOutcome::Resolved(_)
    ));
    assert_eq!(
        docs.resolve_detect(&query("doc", "mixeddoc"), &mut diagnostics),
        HookOutcome::Missing,
        "std:doc does not fold case"
    );
    assert!(diagnostics.is_empty());
}

#[test]
fn several_case_insensitive_matches_with_different_targets_warn_once() {
    let isx = isx_from(&[(
        "other",
        inventory_bytes(
            "fixture",
            "",
            &[
                "a term std:term -1 g.html#term-a-term -",
                "A TERM std:term -1 g.html#term-A-TERM -",
            ],
        ),
        "https://example.org/v1/",
    )]);
    let mut diagnostics = Vec::new();

    // Neither spelling matches `A Term` exactly, so both are candidates.
    let outcome = isx.resolve_detect(&query("term", "A Term"), &mut diagnostics);
    assert!(matches!(outcome, HookOutcome::Resolved(_)));
    assert_eq!(
        diagnostics,
        vec![Diagnostic {
            message: "inventory 'main_inventory': multiple matches found for std:term:A Term"
                .to_string(),
            category: Some("intersphinx.external".to_string()),
        }],
        "the merged inventory calls itself 'main_inventory'"
    );

    // Inside a named inventory the descriptor is that name.
    let mut named = Vec::new();
    isx.resolve_in_inventory("other", &query("term", "A Term"), &mut named)
        .unwrap();
    assert_eq!(
        named[0].message,
        "inventory 'other': multiple matches found for std:term:A Term"
    );
}

#[test]
fn identical_duplicate_case_insensitive_matches_do_not_warn() {
    // Same priority, location and dispname on both spellings: innocuous
    // duplicates, logged at debug rather than warned.
    let isx = isx_from(&[(
        "other",
        inventory_bytes(
            "fixture",
            "",
            &[
                "a term std:term -1 g.html#same -",
                "A TERM std:term -1 g.html#same -",
            ],
        ),
        "https://example.org/v1/",
    )]);
    let mut diagnostics = Vec::new();
    assert!(matches!(
        isx.resolve_detect(&query("term", "A Term"), &mut diagnostics),
        HookOutcome::Resolved(_)
    ));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn the_std_option_and_py_attribute_objtype_shims_still_resolve() {
    // `:option:` looks for std:cmdoption, and also std:option, which is
    // where Sphinx <= 1.5 stored them.
    let isx = isx_from(&[(
        "other",
        inventory_bytes(
            "fixture",
            "",
            &[
                "--legacy std:option 1 c.html#$ -",
                "Cls.prop py:method 1 a.html#$ -",
            ],
        ),
        "https://example.org/v1/",
    )]);
    let mut diagnostics = Vec::new();

    assert!(matches!(
        isx.resolve_detect(&query("option", "--legacy"), &mut diagnostics),
        HookOutcome::Resolved(_)
    ));

    // `:attr:` looks for py:attribute, and also py:method, which is where
    // properties have lived since Sphinx 2.1.
    let mut property = query("attr", "Cls.prop");
    property.refdomain = "py";
    assert!(matches!(
        isx.resolve_detect(&property, &mut diagnostics),
        HookOutcome::Resolved(_)
    ));
}

#[test]
fn an_any_reference_sweeps_every_domain_alphabetically() {
    let isx = isx_from(&[(
        "other",
        inventory_bytes("fixture", "", &["thing py:class 1 a.html#$ -"]),
        "https://example.org/v1/",
    )]);
    let mut diagnostics = Vec::new();
    let mut any = query("any", "thing");
    any.refdomain = "";
    assert!(matches!(
        isx.resolve_detect(&any, &mut diagnostics),
        HookOutcome::Resolved(_)
    ));
}

#[test]
fn the_reftitle_only_prefixes_a_v_onto_a_numeric_version() {
    let numeric = isx_from(&[(
        "other",
        inventory_bytes("Proj", "2.5", &["l std:label -1 p.html#$ -"]),
        "https://example.org/",
    )]);
    let alpha = isx_from(&[(
        "other",
        inventory_bytes("Proj", "stable", &["l std:label -1 p.html#$ -"]),
        "https://example.org/",
    )]);
    let none = isx_from(&[(
        "other",
        inventory_bytes("Proj", "", &["l std:label -1 p.html#$ -"]),
        "https://example.org/",
    )]);

    let title = |isx: &Intersphinx| {
        let mut diagnostics = Vec::new();
        match isx.resolve_detect(&query("ref", "l"), &mut diagnostics) {
            HookOutcome::Resolved(resolution) => resolution.reftitle,
            other => panic!("expected a resolution, got {other:?}"),
        }
    };
    assert_eq!(title(&numeric), "(in Proj v2.5)");
    assert_eq!(title(&alpha), "(in Proj stable)");
    assert_eq!(title(&none), "(in Proj)");
}

#[test]
fn the_three_display_rules_decide_what_the_reference_says() {
    let isx = isx_from(&[(
        "other",
        inventory_bytes(
            "Proj",
            "1.0",
            &[
                "named std:label -1 p.html#$ A Nice Title",
                "dashed std:label -1 p.html#$ -",
                "kw std:label -1 p.html#$ Keyword Title",
            ],
        ),
        "https://example.org/",
    )]);
    let mut diagnostics = Vec::new();

    // 1. A dispname replaces the written text.
    let HookOutcome::Resolved(resolution) =
        isx.resolve_detect(&query("ref", "named"), &mut diagnostics)
    else {
        panic!("must resolve")
    };
    assert_eq!(resolution.title.as_deref(), Some("A Nice Title"));

    // 2. An explicit title wins over the dispname.
    let mut explicit = query("ref", "named");
    explicit.refexplicit = true;
    explicit.contnode_text = "My Words";
    let HookOutcome::Resolved(resolution) = isx.resolve_detect(&explicit, &mut diagnostics) else {
        panic!("must resolve")
    };
    assert_eq!(
        resolution.title, None,
        "None means: keep the content node as parsed"
    );

    // 3. A dispname of `-` keeps the written text, stripping the `inv:`
    //    prefix an `inv:target` reference left in it.
    let mut prefixed = query("ref", "other:dashed");
    prefixed.contnode_text = "other:dashed";
    let HookOutcome::Resolved(resolution) = isx.resolve_detect(&prefixed, &mut diagnostics) else {
        panic!("must resolve")
    };
    assert_eq!(resolution.title.as_deref(), Some("dashed"));

    // 3b. The same rule applies to `:keyword:` regardless of its dispname.
    let mut keyword = query("keyword", "other:kw");
    keyword.contnode_text = "other:kw";
    let HookOutcome::Resolved(resolution) = isx.resolve_detect(&keyword, &mut diagnostics) else {
        panic!("must resolve")
    };
    assert_eq!(
        resolution.title.as_deref(),
        Some("kw"),
        "a std :keyword: never takes the inventory's display name"
    );
}

#[test]
fn a_document_relative_uri_is_adjusted_for_the_referencing_documents_depth() {
    let isx = isx_from(&[(
        "other",
        inventory_bytes("Proj", "1.0", &["l std:label -1 p.html#$ -"]),
        // A relative target URI, as `('py3k', None)` produces.
        "py3k",
    )]);
    let mut diagnostics = Vec::new();

    let at_root = isx.resolve_detect(&query("ref", "l"), &mut diagnostics);
    let HookOutcome::Resolved(resolution) = at_root else {
        panic!("must resolve")
    };
    assert_eq!(resolution.refuri, "py3k/p.html#l");

    let mut nested = query("ref", "l");
    nested.refdoc = "sub/dir/page";
    let HookOutcome::Resolved(resolution) = isx.resolve_detect(&nested, &mut diagnostics) else {
        panic!("must resolve")
    };
    assert_eq!(resolution.refuri, "../../py3k/p.html#l");
}

// ---------------------------------------------------------------------------
// 4. the `:external:` role
// ---------------------------------------------------------------------------

#[test]
fn external_role_names_split_into_inventory_and_suffix() {
    assert_eq!(
        inventory_and_name_suffix("external:name"),
        Ok((None, "name"))
    );
    assert_eq!(
        inventory_and_name_suffix("external:domain:name"),
        Ok((None, "domain:name"))
    );
    assert_eq!(
        inventory_and_name_suffix("external+inv:name"),
        Ok((Some("inv"), "name"))
    );
    assert_eq!(
        inventory_and_name_suffix("external+inv:domain:name"),
        Ok((Some("inv"), "domain:name"))
    );
    // Unreachable through the dispatcher (index 8 is always `+` or `:`),
    // but the invariant is checked rather than assumed.
    assert_eq!(
        inventory_and_name_suffix("external-nope"),
        Err("Malformed :external: role name: external-nope".to_string())
    );
}

#[test]
fn a_suffix_splits_into_domain_and_role_only_up_to_one_colon() {
    assert_eq!(domain_and_role("func"), (None, Some("func")));
    assert_eq!(domain_and_role("py:func"), (Some("py"), Some("func")));
    assert_eq!(domain_and_role("a:b:c"), (None, None));
}

#[test]
fn the_dispatcher_only_claims_names_sphinxs_does() {
    assert!(is_external_role("external:ref"));
    assert!(is_external_role("external+inv:ref"));
    assert!(!is_external_role("external:"), "len must exceed 9");
    assert!(!is_external_role("external"));
    assert!(!is_external_role("externally:ref"));
}

#[test]
fn an_external_role_name_resolves_to_a_domain_and_role() {
    assert_eq!(
        external_role("external:py:func", Some("py")),
        ExternalRole::Xref {
            inventory: None,
            domain: "py".to_string(),
            role: "func".to_string(),
        },
        "the domain split must not be confused by the leading `external:`"
    );
    assert_eq!(
        external_role("external+other:std:ref", Some("py")),
        ExternalRole::Xref {
            inventory: Some("other".to_string()),
            domain: "std".to_string(),
            role: "ref".to_string(),
        }
    );
    assert_eq!(
        external_role("external:ref", Some("py")),
        ExternalRole::Xref {
            inventory: None,
            domain: "std".to_string(),
            role: "ref".to_string(),
        },
        "no domain given: the default domain (py) has no `ref`, so std wins"
    );
    assert_eq!(
        external_role("external:func", Some("py")),
        ExternalRole::Xref {
            inventory: None,
            domain: "py".to_string(),
            role: "func".to_string(),
        },
        "the default domain is tried before std"
    );
}

#[test]
fn a_malformed_external_role_reports_sphinxs_exact_warning() {
    let failed = |name: &str| match external_role(name, Some("py")) {
        ExternalRole::Failed(diagnostic) => diagnostic,
        other => panic!("{name} should have failed, got {other:?}"),
    };

    assert_eq!(
        failed("external:a:b:c"),
        Diagnostic {
            message: "invalid external cross-reference suffix: 'a:b:c'".to_string(),
            category: Some("intersphinx.external".to_string()),
        }
    );
    assert_eq!(
        failed("external:nosuchdomain:ref").message,
        "domain for external cross-reference not found: 'nosuchdomain'"
    );
    assert_eq!(
        failed("external:std:nosuchrole").message,
        "role for external cross-reference not found in domain 'std': 'nosuchrole'"
    );
    assert_eq!(
        failed("external:py:function").message,
        "role for external cross-reference not found in domain 'py': 'function' \
         (perhaps you meant one of: 'func', 'obj')",
        "naming an objtype instead of a role gets the roles that name it"
    );
    assert_eq!(
        failed("external:nosuchrole").message,
        "role for external cross-reference not found in domains 'py', 'std': 'nosuchrole'"
    );
    assert_eq!(
        failed("external:cmdoption").message,
        "role for external cross-reference not found in domains 'py', 'std': 'cmdoption' \
         (perhaps you meant one of: 'std:option')"
    );
}

/// With no domain written, the role searches the document's default
/// domain (`primary_domain` until `.. default-domain::` changes it), then
/// std; with no default domain, or std as the default, it searches std
/// alone (`_resolve.py:426-435`). Sphinx 9.1.0's messages, probed
/// (`S/t19b5b/base/pd_none.out`, `dd_std.out`, `pd_none_hint.out`,
/// `pd_none_ref.out`, `pd_none_dd_py.out`).
#[test]
fn an_external_role_without_a_domain_searches_the_default_domain_then_std() {
    let failed =
        |name: &str, default_domain: Option<&str>| match external_role(name, default_domain) {
            ExternalRole::Failed(diagnostic) => diagnostic.message,
            other => panic!("{name} under {default_domain:?} should have failed, got {other:?}"),
        };
    let xref = |domain: &str, role: &str| ExternalRole::Xref {
        inventory: Some("inv".to_string()),
        domain: domain.to_string(),
        role: role.to_string(),
    };

    for default_domain in [None, Some("std")] {
        assert_eq!(
            failed("external+inv:func", default_domain),
            "role for external cross-reference not found in domains 'std': 'func'",
            "{default_domain:?}: std alone is searched"
        );
        assert_eq!(
            failed("external+inv:cmdoption", default_domain),
            "role for external cross-reference not found in domains 'std': 'cmdoption' \
             (perhaps you meant one of: 'std:option')",
            "{default_domain:?}"
        );
        assert_eq!(
            external_role("external+inv:ref", default_domain),
            xref("std", "ref"),
            "{default_domain:?}"
        );
    }
    assert_eq!(
        external_role("external+inv:func", Some("py")),
        xref("py", "func")
    );
    assert_eq!(
        external_role("external+inv:ref", Some("py")),
        xref("std", "ref"),
        "py has no `ref`, so std answers"
    );
    // A written domain ignores the default domain.
    assert_eq!(
        external_role("external+inv:py:func", None),
        xref("py", "func")
    );
}

#[test]
fn an_unknown_inventory_name_on_an_external_role_is_reported_at_resolution() {
    let isx = std_isx();
    assert_eq!(external_inventory_missing(&isx, "other"), None);
    assert_eq!(
        external_inventory_missing(&isx, "nope"),
        Some(Diagnostic {
            message: "inventory for external cross-reference not found: 'nope'".to_string(),
            category: Some("intersphinx.external".to_string()),
        })
    );

    // A self-referential inventory is never checked against the loaded set.
    let mut self_ref = std_isx();
    self_ref.resolve_self = "me".to_string();
    assert_eq!(external_inventory_missing(&self_ref, "me"), None);
}

#[test]
fn an_unresolved_external_reference_names_its_domain_and_type() {
    let mut query = query("ref", "whatever");
    query.refdomain = "std";
    assert_eq!(
        external_not_found(&query),
        Diagnostic {
            message: "external std:ref reference target not found: whatever".to_string(),
            // `type='ref', subtype=reftype` renders as `[ref.ref]`.
            category: Some("ref.ref".to_string()),
        }
    );
}

// ---------------------------------------------------------------------------
// 5. regressions found in review
// ---------------------------------------------------------------------------

#[test]
fn basic_auth_credentials_never_reach_a_generated_link() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join("local.inv"),
        fixture_bytes("std_objects_and_docs.inv"),
    )
    .unwrap();

    let mapping = mapping(&[(
        "private",
        "https://user:hunter2@docs.example.org/v1/",
        &[Some("local.inv")],
    )]);
    let outcome = load(&mapping, tmp.path(), &NoNetwork);

    let uri = &outcome.data.named["private"]
        .get("std:label", "example")
        .expect("the label loads")
        .uri;
    assert_eq!(
        uri, "https://docs.example.org/v1/b.html#example",
        "the target URI is stripped of its credentials before any item URI is \
         built from it — otherwise the password ships in the href of every \
         published cross-project link"
    );
    for item in outcome.data.main.data.values().flat_map(|o| o.values()) {
        assert!(
            !item.uri.contains("hunter2") && !item.uri.contains('@'),
            "no item may carry credentials: {}",
            item.uri
        );
    }
}

#[test]
fn strip_basic_auth_matches_sphinxs_split_semantics() {
    assert_eq!(
        strip_basic_auth("https://user:pass@example.com/v1/"),
        "https://example.com/v1/"
    );
    assert_eq!(
        strip_basic_auth("https://user@example.com"),
        "https://example.com"
    );
    assert_eq!(
        strip_basic_auth("https://example.com/v1/"),
        "https://example.com/v1/",
        "a URL with no credentials is untouched"
    );
    assert_eq!(
        strip_basic_auth("py3k"),
        "py3k",
        "a relative target URI has no netloc to strip"
    );
    assert_eq!(
        strip_basic_auth("https://a@b@example.com/x"),
        "https://b@example.com/x",
        "sphinx keeps `split('@')[1]`, not the last field"
    );
}

#[test]
fn a_corrupt_but_fresh_disk_cache_does_not_report_a_successful_load_as_failed() {
    let tmp = tempfile::TempDir::new().unwrap();
    let cache_dir = tmp.path().join(CACHE_DIR_NAME);
    std::fs::create_dir_all(&cache_dir).unwrap();
    // A disk cache entry that is fresh (just written) but unparseable.
    std::fs::write(cache_dir.join("remote_objects.inv"), b"garbage").unwrap();

    let http = HttpConfig::default();
    let mapping = mapping(&[("remote", "https://example.org/v1/", &[None])]);
    let fetcher = MockFetcher::with(
        "https://example.org/v1/objects.inv",
        fixture_bytes("std_objects_and_docs.inv"),
    );
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let outcome = load_mappings(
        &LoadRequest {
            mapping: &mapping,
            srcdir: tmp.path(),
            cache_dir: Some(cache_dir),
            cache_limit: 5,
            now,
            http: &http,
        },
        &fetcher,
    )
    .unwrap();

    assert!(
        outcome.data.inventory_exists("remote"),
        "the re-fetch after a corrupt cache must still load the inventory"
    );
    assert!(
        outcome.warnings.is_empty(),
        "a load that succeeded must not report `failed to reach any of the \
         inventories` — that warning fails a -W build: {:?}",
        outcome.warnings
    );
    // The corrupt cache is still worth mentioning, as the alternative that
    // did not work.
    assert!(outcome.infos.iter().any(|info| info
        == "encountered some issues with some of the inventories, \
            but they had working alternatives:"));
}

#[test]
fn an_empty_location_tuple_is_the_config_error_sphinx_raises() {
    // `('https://x/', ())` passes validation — the location list is simply
    // empty — and then fails `_IntersphinxProject`'s invariants at load.
    let tmp = tempfile::TempDir::new().unwrap();
    let mapping = mapping(&[("p", "https://example.org/", &[])]);
    let http = HttpConfig::default();
    let err = load_mappings(
        &LoadRequest {
            mapping: &mapping,
            srcdir: tmp.path(),
            cache_dir: None,
            cache_limit: 5,
            now: 1_700_000_000,
            http: &http,
        },
        &NoNetwork,
    )
    .expect_err("an empty location tuple must abort the build");
    assert_eq!(
        err.to_string(),
        "An invalid intersphinx_mapping entry was added after normalisation."
    );
    // Marked, so sphinx-build mode gives it Sphinx's `Configuration error!`
    // report rather than a generic failure.
    assert!(
        err.downcast_ref::<crate::error::ConfigError>().is_some(),
        "{err:?}"
    );
}

#[test]
fn an_empty_location_tuple_survives_mapping_validation() {
    // The precondition for the test above: validation itself has nothing to
    // say about an empty tuple, which is why the invariant check exists.
    let (mapping, errors) = validate_mapping(&conf_value("{'p': ('https://x/', ())}"));
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(mapping["p"], ("https://x/".to_string(), vec![]));
}
