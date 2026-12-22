//! Differential test: our read with smart quotes on vs the SPHINX ORACLE's,
//! for the snippet corpus tests/sphinx_doctree_differential.rs reads with
//! them off. `tools/gen_smartquotes_fixture.py --variant` reads every case
//! of that corpus through the snippet harness of
//! tools/gen_sphinx_fixture.py twice, with `smartquotes = False` and
//! `True`, and records the cases whose tree or warnings change
//! (tests/fixtures/sphinx_smartquotes_differential.json).
//!
//! Regenerate the fixture (manual, never in CI), with the locked core
//! oracle profile, after tests/fixtures/sphinx_doctree_differential.json:
//!     PYTHONNOUSERSITE=1 uv run --locked --python 3.12 \
//!         --project tools/oracle_profiles/core \
//!         python tools/gen_smartquotes_fixture.py --variant
//!
//! Each case is read twice through the read path
//! tests/sphinx_doctree_differential.rs reads its corpus with
//! ([`read_standalone`]: the dummy builder, M1's directive and role
//! validation off, `keep_warnings` on): with smart quotes off, whose tree
//! must be the fixture's `pseudo_xml_off` (the precondition: a failure
//! there is another gap, not a smart-quotes one), and with
//! [`SmartQuotesSettings::default`] in the read settings, so that the
//! transform runs at 750 in stage R over the escape data the parse keeps:
//! its tree must be `pseudo_xml`, the warning lines it prints that the
//! first read did not must be `smartquotes_warnings`, and every line the
//! first read printed it must print too. The transform is never applied to
//! a post-read tree, which keeps no escape data.
//!
//! Every other case of the base corpus is one Sphinx's smart quotes leave
//! as they are: read the same two ways, both trees must be the base
//! fixture's `pseudo_xml`, and the two reads must print the same warning
//! lines. A case the base consumer lists in `KNOWN_SNIPPET_READ_GAPS`
//! (tests/support/fixture_conf.rs) is counted and not read, in either set:
//! its read is not Sphinx's yet with smart quotes off, so nothing here
//! could hold it.
//!
//! Clones the tests/sphinx_doctree_differential.rs shape: committed JSON,
//! version assertions, a floor against silent truncation, every mismatch
//! collected before asserting, and panics reported as named mismatches. A
//! case's `conf` maps onto the parse options through the helper both
//! consumers share (tests/support/fixture_conf.rs), an unmapped key an
//! error.

mod support {
    pub mod fixture_conf;
}

use std::collections::{BTreeMap, BTreeSet};

use sphinx_ultra::builder::BuilderKind;
use sphinx_ultra::config::BuildConfig;
use sphinx_ultra::read::{read_standalone, ReadSettings};
use sphinx_ultra::rst::ParseOptions;
use sphinx_ultra::transforms::smartquotes::SmartQuotesSettings;

#[derive(serde::Deserialize)]
struct Fixture {
    docutils_version: String,
    sphinx_version: String,
    base_fixture: String,
    settings: FixtureSettings,
    cases: Vec<Case>,
}

/// The settings the generator read the corpus with the second time, as it
/// recorded them from the oracle app.
#[derive(serde::Deserialize)]
struct FixtureSettings {
    smartquotes: bool,
    smartquotes_action: String,
    language: String,
    keep_warnings: bool,
    builder: String,
}

#[derive(serde::Deserialize)]
struct Case {
    name: String,
    rst: String,
    #[serde(default)]
    conf: BTreeMap<String, serde_json::Value>,
    pseudo_xml_off: String,
    pseudo_xml: String,
    smartquotes_warnings: String,
}

/// The base corpus (tests/fixtures/sphinx_doctree_differential.json), which
/// the variant names as its `base_fixture`: what this test reads of it.
#[derive(serde::Deserialize)]
struct BaseFixture {
    docutils_version: String,
    sphinx_version: String,
    settings: BaseSettings,
    cases: Vec<BaseCase>,
}

/// The base corpus' read settings, as its generator recorded them.
#[derive(serde::Deserialize)]
struct BaseSettings {
    smartquotes: bool,
    keep_warnings: bool,
}

#[derive(serde::Deserialize)]
struct BaseCase {
    name: String,
    rst: String,
    #[serde(default)]
    conf: BTreeMap<String, serde_json::Value>,
    pseudo_xml: String,
}

/// The two read settings of a case: the base corpus's (smart quotes off)
/// and the variant's ([`SmartQuotesSettings::default`]), both those of a
/// dummy build configured as the fixture's header says, with M1's
/// validation off (decision 7), with the entries of the case's `conf` the
/// read settings take from the configuration
/// ([`support::fixture_conf::snippet_conf_values`]). The header's settings
/// are Sphinx's defaults, which is what the default smart-quotes settings
/// are.
fn read_settings_of(
    settings: &FixtureSettings,
    conf: &BTreeMap<String, serde_json::Value>,
) -> (ReadSettings, ReadSettings) {
    assert!(
        settings.smartquotes,
        "the variant reads with smart quotes on"
    );
    assert_eq!(settings.builder, "dummy");
    let config = BuildConfig {
        validate_directives: false,
        keep_warnings: settings.keep_warnings,
        language: Some(settings.language.clone()),
        smartquotes_action: settings.smartquotes_action.clone(),
        conf_values: support::fixture_conf::snippet_conf_values(conf),
        ..BuildConfig::default()
    };
    let on = ReadSettings::from_config(&config, BuilderKind::Dummy);
    assert_eq!(on.smartquotes, Some(SmartQuotesSettings::default()));
    let off = ReadSettings::from_config(
        &BuildConfig {
            smartquotes: false,
            ..config
        },
        BuilderKind::Dummy,
    );
    assert_eq!(off.smartquotes, None);
    let on = ReadSettings {
        smartquotes: Some(SmartQuotesSettings::default()),
        ..off.clone()
    };
    (off, on)
}

/// The pformat of our post-read doctree for `rst` under `settings`, and the
/// lines of the warning stream the read printed.
fn read(rst: &str, parse: &ParseOptions, settings: &ReadSettings) -> (String, Vec<String>) {
    let read = read_standalone(rst, parse, settings);
    let lines = read
        .diagnostics
        .iter()
        .flat_map(|record| {
            record
                .render(true)
                .split('\n')
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect();
    (read.outcome.doctree().root.pformat(), lines)
}

/// How the warning lines `on` differ from `off`, each line of `off`
/// matching one of `on`: the lines of `on` that `off` does not hold, in
/// `on`'s order (the warnings a read adds), and the lines of `off` that
/// `on` does not hold (the warnings it removes), each line ending with a
/// line break.
fn line_changes(on: &[String], off: &[String]) -> (String, String) {
    let mut budget: BTreeMap<&str, usize> = BTreeMap::new();
    for line in off {
        *budget.entry(line.as_str()).or_default() += 1;
    }
    let added = on
        .iter()
        .filter(|line| match budget.get_mut(line.as_str()) {
            Some(left) if *left > 0 => {
                *left -= 1;
                false
            }
            _ => true,
        })
        .map(|line| format!("{line}\n"))
        .collect();
    let removed = budget
        .into_iter()
        .flat_map(|(line, left)| std::iter::repeat_n(format!("{line}\n"), left))
        .collect();
    (added, removed)
}

/// Our two reads of `rst`, under `off` and then `on`: each one's tree, and
/// how the warning lines of the second differ from the first's
/// ([`line_changes`]). `None` when a read panicked.
fn read_both(
    rst: &str,
    parse: ParseOptions,
    off: &ReadSettings,
    on: &ReadSettings,
) -> Option<(String, String, (String, String))> {
    let (rst, off, on) = (rst.to_string(), off.clone(), on.clone());
    std::panic::catch_unwind(move || {
        let (off_tree, off_lines) = read(&rst, &parse, &off);
        let (on_tree, on_lines) = read(&rst, &parse, &on);
        (off_tree, on_tree, line_changes(&on_lines, &off_lines))
    })
    .ok()
}

#[test]
fn smartquotes_variant_differential() {
    let raw = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/sphinx_smartquotes_differential.json"
    ));
    let fixture: Fixture = serde_json::from_str(raw).expect("fixture parses");
    assert_eq!(fixture.docutils_version, "0.22.4");
    assert_eq!(fixture.sphinx_version, "9.1.0");
    assert_eq!(
        fixture.base_fixture,
        "tests/fixtures/sphinx_doctree_differential.json"
    );
    // Anti-truncation floor, as the generator's: 63 cases when the fixture
    // was created (wave 5a T16b), 114 when the final review's fix wave
    // raised it to the generators' 85-90 % policy.
    assert!(
        fixture.cases.len() >= 100,
        "fixture truncated? only {} cases",
        fixture.cases.len()
    );

    let known_gaps: BTreeSet<&str> = support::fixture_conf::KNOWN_SNIPPET_READ_GAPS
        .iter()
        .map(|(case, _)| *case)
        .collect();
    let mut mismatches = Vec::new();
    for case in &fixture.cases {
        if known_gaps.contains(case.name.as_str()) {
            continue;
        }
        let (off, on) = read_settings_of(&fixture.settings, &case.conf);
        let parse = match support::fixture_conf::snippet_parse_options(&case.conf) {
            Ok(parse) => parse,
            Err(err) => {
                mismatches.push(format!("[{}] CONF ERROR: {err}", case.name));
                continue;
            }
        };
        let Some((off_tree, on_tree, (added, removed))) = read_both(&case.rst, parse, &off, &on)
        else {
            mismatches.push(format!("[{}] PANICKED on:\n{}", case.name, case.rst));
            continue;
        };
        if off_tree != case.pseudo_xml_off {
            mismatches.push(format!(
                "[{}] PRECONDITION (smart quotes off)\n--- rst ---\n{}\n--- sphinx 9.1.0 ---\n{}\n\
                 --- ours ---\n{}",
                case.name, case.rst, case.pseudo_xml_off, off_tree
            ));
        } else if on_tree != case.pseudo_xml
            || added != case.smartquotes_warnings
            || !removed.is_empty()
        {
            mismatches.push(format!(
                "[{}] MISMATCH (smart quotes on)\n--- rst ---\n{}\n--- sphinx 9.1.0 ---\n{}{}\n\
                 --- ours ---\n{}{}--- warnings removed ---\n{}",
                case.name,
                case.rst,
                case.pseudo_xml,
                case.smartquotes_warnings,
                on_tree,
                added,
                removed
            ));
        }
    }

    // The base corpus' other cases, which smart quotes leave as they are.
    let base_raw = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/sphinx_doctree_differential.json"
    ));
    let base: BaseFixture = serde_json::from_str(base_raw).expect("base fixture parses");
    assert_eq!(
        (base.docutils_version.as_str(), base.sphinx_version.as_str()),
        (
            fixture.docutils_version.as_str(),
            fixture.sphinx_version.as_str()
        )
    );
    assert!(
        !base.settings.smartquotes,
        "the base corpus is read with smart quotes off"
    );
    assert_eq!(base.settings.keep_warnings, fixture.settings.keep_warnings);
    let variant: BTreeSet<&str> = fixture
        .cases
        .iter()
        .map(|case| case.name.as_str())
        .collect();
    let mut unchanged = 0;
    for case in &base.cases {
        if variant.contains(case.name.as_str()) {
            continue;
        }
        unchanged += 1;
        if known_gaps.contains(case.name.as_str()) {
            continue;
        }
        let (off, on) = read_settings_of(&fixture.settings, &case.conf);
        let parse = match support::fixture_conf::snippet_parse_options(&case.conf) {
            Ok(parse) => parse,
            Err(err) => {
                mismatches.push(format!("[{}] CONF ERROR: {err}", case.name));
                continue;
            }
        };
        let Some((off_tree, on_tree, (added, removed))) = read_both(&case.rst, parse, &off, &on)
        else {
            mismatches.push(format!("[{}] PANICKED on:\n{}", case.name, case.rst));
            continue;
        };
        if off_tree != case.pseudo_xml {
            mismatches.push(format!(
                "[{}] PRECONDITION (smart quotes off)\n--- rst ---\n{}\n--- sphinx 9.1.0 ---\n{}\n\
                 --- ours ---\n{}",
                case.name, case.rst, case.pseudo_xml, off_tree
            ));
        } else if on_tree != case.pseudo_xml || !added.is_empty() || !removed.is_empty() {
            mismatches.push(format!(
                "[{}] UNCHANGED BY SPHINX (smart quotes on)\n--- rst ---\n{}\n\
                 --- sphinx 9.1.0 ---\n{}\n--- ours ---\n{}--- warnings added ---\n{}\
                 --- warnings removed ---\n{}",
                case.name, case.rst, case.pseudo_xml, on_tree, added, removed
            ));
        }
    }
    // Every base case is read one way or the other: 460 of 523 when this
    // check was added (wave 5a T16b, fix round 1).
    assert_eq!(unchanged + fixture.cases.len(), base.cases.len());
    assert!(
        mismatches.is_empty(),
        "{} divergence(s) from the sphinx 9.1.0 oracle:\n\n{}",
        mismatches.len(),
        mismatches.join("\n\n")
    );
}
