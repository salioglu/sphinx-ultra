//! The differential of the highlighter against Pygments 2.21.0 and Sphinx
//! 9.1.0: `tests/fixtures/pygments_differential.json`, which
//! `tools/gen_pygments_fixture.py` writes and describes.
//!
//! Each group of cases has one runner, `None` until the group is ported. A
//! group in [`PYGMENTS_GROUPS`] must be unported; every other group must have
//! no mismatch.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::sync::LazyLock;

use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::format_html::{format_tokens, FormatOptions};
use super::lexers::{tokens_recording, LexerOptions, Ported};
use super::tokens::css_class;
use super::LineNos;

/// The groups of the fixture that are not ported yet, each with its owner. A
/// task deletes its row.
pub(crate) const PYGMENTS_GROUPS: &[(&str, &str)] = &[("bridge", "5b-T37")];

/// The unique rules that matched, by the table's name (`LexerTable.name`). A
/// table without a match may be absent.
pub(crate) type RuleHits = BTreeMap<&'static str, BTreeSet<u16>>;

pub(crate) static FIXTURE: LazyLock<Fixture> = LazyLock::new(|| {
    let text = include_str!("../../tests/fixtures/pygments_differential.json");
    serde_json::from_str(text).expect("the fixture is JSON of this shape")
});

#[derive(Debug, Deserialize)]
pub(crate) struct Fixture {
    pub(crate) versions: BTreeMap<String, String>,
    pub(crate) format_cases: Vec<FormatCase>,
    pub(crate) token_cases: Vec<TokenCase>,
    pub(crate) bridge_cases: Vec<BridgeCase>,
    /// By table.
    pub(crate) coverage: BTreeMap<String, Coverage>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Coverage {
    /// How many unique rules the table has.
    pub(crate) rules: u16,
}

/// `HtmlFormatter.format` of a token stream, as Sphinx builds the formatter.
#[derive(Debug, Deserialize)]
pub(crate) struct FormatCase {
    pub(crate) id: String,
    /// `(type name, value)`.
    pub(crate) tokens: Vec<(String, String)>,
    #[serde(deserialize_with = "linenos")]
    pub(crate) linenos: LineNos,
    pub(crate) hl_lines: Option<Vec<i64>>,
    /// Decimal text; `None` when the argument is absent.
    pub(crate) linenostart: Option<String>,
    pub(crate) nowrap: bool,
    pub(crate) html: String,
}

/// `get_tokens` of a ported lexer.
#[derive(Debug, Deserialize)]
pub(crate) struct TokenCase {
    pub(crate) id: String,
    /// `text`, `python`, `pycon`, `pytb` or `c`.
    pub(crate) lexer: String,
    /// The options the lexer was built with; the others have Pygments'
    /// defaults. One `pycon` case holds `python3`, which is true.
    pub(crate) options: BTreeMap<String, Value>,
    pub(crate) text: String,
    /// `(type name, value)`, empty values included.
    pub(crate) tokens: Vec<(String, String)>,
    /// The unique rules that matched, by table; none below the
    /// `using(PythonLexer)` of the traceback lexer.
    pub(crate) rules: BTreeMap<String, BTreeSet<u16>>,
}

/// One call of `PygmentsBridge.highlight_block`.
#[allow(dead_code)] // 5b-T37
#[derive(Debug, Deserialize)]
pub(crate) struct BridgeCase {
    pub(crate) id: String,
    pub(crate) source: String,
    pub(crate) lang: String,
    /// The `repr` of the options' dict.
    pub(crate) opts: String,
    pub(crate) force: bool,
    #[serde(deserialize_with = "linenos")]
    pub(crate) linenos: LineNos,
    pub(crate) hl_lines: Option<Vec<i64>>,
    pub(crate) linenostart: Option<String>,
    pub(crate) nowrap: bool,
    /// What the call returned; `None` when it raised.
    pub(crate) html: Option<String>,
    /// The exception's class, as the last line of a traceback names it, and
    /// its message.
    pub(crate) raises: Option<(String, String)>,
    /// What Sphinx logged, before the exception too.
    pub(crate) warnings: Vec<String>,
    /// The class of the first lexer Sphinx built; `None` when building it
    /// raised.
    pub(crate) lexer: Option<String>,
    /// The HTML of the port where it differs from Pygments by design: a lexer
    /// that is not ported, `guess`, an option the port does not apply.
    pub(crate) plain_html: Option<String>,
}

/// What a ported bridge gives for one call.
#[allow(dead_code)] // 5b-T37
#[derive(Debug)]
pub(crate) struct BridgeResult {
    /// The HTML, or the exception's class and message.
    pub(crate) html: Result<String, (String, String)>,
    pub(crate) warnings: Vec<String>,
    /// sphinx-ultra's own NOTICE texts: the fixture has none to compare.
    pub(crate) notices: Vec<String>,
}

/// `linenos` as `HtmlFormatter` reads it: `True` is the table.
fn linenos<'de, D: Deserializer<'de>>(deserializer: D) -> Result<LineNos, D::Error> {
    let value = Value::deserialize(deserializer)?;
    match (value.as_bool(), value.as_str()) {
        (Some(false), _) => Ok(LineNos::Off),
        (Some(true), _) | (_, Some("table")) => Ok(LineNos::Table),
        (_, Some("inline")) => Ok(LineNos::Inline),
        _ => Err(serde::de::Error::custom(format!("linenos: {value}"))),
    }
}

/// The group `format`.
fn run_format(case: &FormatCase) -> Option<String> {
    let classes: Vec<String> = case
        .tokens
        .iter()
        .map(|(name, _)| css_class(name))
        .collect();
    let values = case.tokens.iter().map(|(_, value)| value.as_str());
    let options = FormatOptions {
        linenos: case.linenos,
        hl_lines: case.hl_lines.as_deref(),
        linenostart: case.linenostart.as_deref(),
        nowrap: case.nowrap,
    };
    let tokens = classes.iter().map(String::as_str).zip(values);
    Some(format_tokens(tokens, &options))
}

/// The groups `token:*`: the `(type name, value)` pairs and the unique rules
/// that matched.
fn run_tokens(case: &TokenCase) -> Option<(Vec<(String, String)>, RuleHits)> {
    let lexer = match case.lexer.as_str() {
        "text" => Ported::Text,
        "python" => Ported::Python,
        "pycon" => Ported::PythonConsole,
        "pytb" => Ported::PythonTraceback,
        "c" => Ported::C,
        _ => return None,
    };
    let mut hits = RuleHits::new();
    let tokens = tokens_recording(lexer, &case.text, &lexer_options(&case.options), &mut hits);
    let named = tokens
        .into_iter()
        .map(|(tok, value)| (tok.name().to_string(), value));
    Some((named.collect(), hits))
}

/// The options of a case over Pygments' defaults.
fn lexer_options(options: &BTreeMap<String, Value>) -> LexerOptions {
    let mut read = LexerOptions::PYGMENTS;
    for (name, value) in options {
        let flag = || value.as_bool().expect("a flag is a JSON boolean");
        match name.as_str() {
            "stripnl" => read.stripnl = flag(),
            "stripall" => read.stripall = flag(),
            "ensurenl" => read.ensurenl = flag(),
            "tabsize" => read.tabsize = value.as_i64().expect("tabsize is a JSON integer"),
            "stdlibhighlighting" => read.c.stdlib = flag(),
            "c99highlighting" => read.c.c99 = flag(),
            "platformhighlighting" => read.c.platform = flag(),
            "c11highlighting" => read.c.c11 = flag(),
            // The port has the lexers of Python 3 only.
            "python3" => assert!(flag(), "python3 is true in every case"),
            _ => panic!("no such lexer option: {name}"),
        }
    }
    read
}

/// The group `bridge`.
fn run_bridge(_case: &BridgeCase) -> Option<BridgeResult> {
    None
}

/// Checks one group from its cases' ids and outcomes: `None` for a case the
/// runner does not know, `Err` with both sides for a mismatch.
fn check_group<'a>(
    group: &str,
    outcomes: impl IntoIterator<Item = (&'a str, Option<Result<(), String>>)>,
) {
    let listed = PYGMENTS_GROUPS.iter().any(|(name, _)| *name == group);
    let mut cases = 0;
    let mut mismatches = Vec::new();
    for (id, outcome) in outcomes {
        cases += 1;
        match outcome {
            None => assert!(listed, "the group {group} is not ported: {id}"),
            Some(_) if listed => panic!("the group {group} is ported: delete its row"),
            Some(Ok(())) => {}
            Some(Err(difference)) => mismatches.push(format!("{id}\n{difference}")),
        }
    }
    assert!(cases > 0, "the group {group} has no case");
    let first = mismatches.iter().take(5).cloned().collect::<Vec<_>>();
    assert!(
        mismatches.is_empty(),
        "{group}: {} of {cases} cases differ, the first:\n{}",
        mismatches.len(),
        first.join("\n")
    );
}

fn compare<T: Debug + PartialEq>(expected: &T, actual: &T) -> Result<(), String> {
    if expected == actual {
        return Ok(());
    }
    Err(format!("  expected: {expected:?}\n  actual:   {actual:?}"))
}

/// Tokens with an empty value count on neither side.
fn compare_tokens(
    case: &TokenCase,
    tokens: &[(String, String)],
    hits: &RuleHits,
) -> Result<(), String> {
    let valued = |tokens: &[(String, String)]| -> Vec<(String, String)> {
        let valued = tokens.iter().filter(|(_, value)| !value.is_empty());
        valued.cloned().collect()
    };
    let (expected, actual) = (valued(&case.tokens), valued(tokens));
    if expected != actual {
        let pairs = expected.iter().zip(&actual);
        let at = pairs
            .take_while(|(expected, actual)| expected == actual)
            .count();
        return compare(&expected.get(at), &actual.get(at))
            .map_err(|difference| format!("  token {at}\n{difference}"));
    }
    compare(&matched(&case.rules), &matched(hits))
}

/// The tables with a match: a table without one may be there or not.
fn matched<K: AsRef<str>>(rules: &BTreeMap<K, BTreeSet<u16>>) -> BTreeMap<&str, &BTreeSet<u16>> {
    let tables = rules.iter().filter(|(_, numbers)| !numbers.is_empty());
    tables
        .map(|(table, numbers)| (table.as_ref(), numbers))
        .collect()
}

/// A case with `plain_html` is compared with that. The port logs nothing for
/// it: a warning there is of a lexer error only Pygments' own lexer finds.
fn compare_bridge(case: &BridgeCase, result: &BridgeResult) -> Result<(), String> {
    let (html, warnings) = match (&case.plain_html, &case.html, &case.raises) {
        (Some(plain), _, None) => (Ok(plain.clone()), Vec::new()),
        (None, Some(html), None) => (Ok(html.clone()), case.warnings.clone()),
        (None, None, Some(raises)) => (Err(raises.clone()), case.warnings.clone()),
        _ => return Err("  neither one HTML nor one exception".to_string()),
    };
    compare(&html, &result.html)?;
    compare(&warnings, &result.warnings)
}

#[test]
fn the_fixture_names_its_versions() {
    let versions = [
        ("pygments", "2.21.0"),
        ("python", "3.12.2"),
        ("sphinx", "9.1.0"),
        ("unicode", "15.0.0"),
    ];
    let expected = versions.map(|(name, version)| (name.to_string(), version.to_string()));
    assert_eq!(FIXTURE.versions, BTreeMap::from(expected));
}

#[test]
fn the_fixture_is_not_truncated() {
    for (section, count, floor) in [
        ("format_cases", FIXTURE.format_cases.len(), 100),
        ("token_cases", FIXTURE.token_cases.len(), 350),
        ("bridge_cases", FIXTURE.bridge_cases.len(), 220),
    ] {
        assert!(count >= floor, "{section}: {count} cases, not {floor}");
    }
}

/// Holds whatever rows are left: a group that lost its row too early fails
/// its own test, because its runner gives `None`.
#[test]
fn the_group_table_names_each_group_once() {
    let groups = [
        "format",
        "token:text",
        "token:python",
        "token:pycon",
        "token:pytb",
        "token:c",
        "bridge",
    ];
    let owners = ["5b-T31", "5b-T33", "5b-T34", "5b-T35", "5b-T36", "5b-T37"];
    let mut named = BTreeSet::new();
    for (group, owner) in PYGMENTS_GROUPS {
        assert!(groups.contains(group), "no such group: {group}");
        assert!(named.insert(group), "two rows for {group}");
        assert!(owners.contains(owner), "{group}: no such owner: {owner}");
    }
}

#[test]
fn format_cases_match_pygments() {
    let outcomes = FIXTURE.format_cases.iter().map(|case| {
        let outcome = run_format(case).map(|html| compare(&case.html, &html));
        (case.id.as_str(), outcome)
    });
    check_group("format", outcomes);
}

#[test]
fn token_cases_match_pygments() {
    let cases_of = |lexer: &'static str| {
        let cases = FIXTURE.token_cases.iter();
        cases.filter(move |case| case.lexer == lexer)
    };
    let lexers = ["text", "python", "pycon", "pytb", "c"];
    for case in &FIXTURE.token_cases {
        let lexer = case.lexer.as_str();
        assert!(
            lexers.contains(&lexer),
            "{}: no such lexer: {lexer}",
            case.id
        );
    }
    for lexer in lexers {
        let outcomes = cases_of(lexer).map(|case| {
            let outcome =
                run_tokens(case).map(|(tokens, hits)| compare_tokens(case, &tokens, &hits));
            (case.id.as_str(), outcome)
        });
        check_group(&format!("token:{lexer}"), outcomes);
    }
    // A case of a ported lexer has the fixture's rules, so what holds for the
    // fixture holds for the engine: the cases match every rule of the table.
    for (table, lexer) in [
        ("python", "python"),
        ("pycon-base", "pycon"),
        ("pytb", "pytb"),
        ("c", "c"),
    ] {
        let matched: BTreeSet<u16> = cases_of(lexer)
            .filter_map(|case| case.rules.get(table))
            .flatten()
            .copied()
            .collect();
        let rules: BTreeSet<u16> = (0..FIXTURE.coverage[table].rules).collect();
        assert_eq!(matched, rules, "{table}: the rules the cases match");
    }
}

#[test]
fn bridge_cases_match_sphinx() {
    let outcomes = FIXTURE.bridge_cases.iter().map(|case| {
        let outcome = run_bridge(case).map(|result| compare_bridge(case, &result));
        (case.id.as_str(), outcome)
    });
    check_group("bridge", outcomes);
}
