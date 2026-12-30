//! The differential of the highlighter against Pygments 2.21.0 and Sphinx
//! 9.1.0: `tests/fixtures/pygments_differential.json`, which
//! `tools/gen_pygments_fixture.py` writes and describes.
//!
//! Each group of cases has one runner, `None` until the group is ported. A
//! group in [`PYGMENTS_GROUPS`] must be unported; every other group must have
//! no mismatch.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Deserializer};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::format_html::{format_tokens, FormatOptions};
use super::lang::{choose, highlight, Choice};
use super::lexers::{tokens, tokens_recording, LexerOptions, Ported};
use super::tokens::{css_class, Tok};
use super::{HighlightArgs, HighlightRequest, HighlightWarning, LineNos};
use crate::config::literal_of_json;
use crate::html::pytext::PyLiteral;
use crate::python_config::{parse_python_literal, parse_python_literal_ordered};

/// The groups of the fixture that are not ported yet, each with its owner. A
/// task deletes its row.
pub(crate) const PYGMENTS_GROUPS: &[(&str, &str)] = &[];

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
#[derive(Debug)]
pub(crate) struct BridgeResult {
    /// The HTML, or the exception's class and message.
    pub(crate) html: Result<String, (String, String)>,
    pub(crate) warnings: Vec<String>,
    /// sphinx-ultra's own NOTICE texts, of which the fixture has none.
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

/// The cases whose options no configuration holds: this crate reads no dict
/// with a key that is not a `str`, and says so when it reads the `conf.py`.
const NO_CONFIGURATION: &[&str] = &["'x' 'python' opts={5: 1} force=False"];

/// The options of a case, read as the configuration reads
/// `highlight_options`: with Python's types, or from the JSON value where a
/// part has no such type (a `bytes`, which becomes a `str`). `None` for a text
/// that is no such value.
fn bridge_options(case: &BridgeCase) -> Option<PyLiteral> {
    // The `repr` of two floats that have no literal.
    let float = match case.opts.as_str() {
        "{'tabsize': nan}" => Some(f64::NAN),
        "{'tabsize': inf}" => Some(f64::INFINITY),
        _ => None,
    };
    if let Some(value) = float {
        let tabsize = ("tabsize".to_string(), PyLiteral::Float(value));
        return Some(PyLiteral::Dict(vec![tabsize]));
    }
    let typed = parse_python_literal_ordered(&case.opts);
    typed
        .or_else(|_| parse_python_literal(&case.opts).map(|value| literal_of_json(&value)))
        .ok()
}

/// The group `bridge`.
fn run_bridge(case: &BridgeCase, options: &PyLiteral) -> Option<BridgeResult> {
    let request = HighlightRequest {
        source: &case.source,
        language: &case.lang,
        options: Some(options),
        force: case.force,
        linenos: case.linenos,
        args: HighlightArgs {
            hl_lines: case.hl_lines.clone(),
            linenostart: case.linenostart.clone(),
        },
    };
    let messages = |warnings: Vec<HighlightWarning>| {
        let messages = warnings.into_iter().map(|warning| warning.message);
        messages.collect()
    };
    Some(match highlight(&request, case.nowrap) {
        Ok(highlighted) => BridgeResult {
            html: Ok(highlighted.html),
            warnings: messages(highlighted.warnings),
            notices: highlighted.notices,
        },
        Err(crash) => BridgeResult {
            html: Err((crash.exception.to_string(), crash.message)),
            warnings: messages(crash.warnings),
            notices: Vec::new(),
        },
    })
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
/// it: a warning there is of a lexer error only Pygments' own lexer finds. But
/// it says that it differs from Pygments, and it says nothing of the kind for a
/// call without options that it answers as Pygments does.
fn compare_bridge(case: &BridgeCase, result: &BridgeResult) -> Result<(), String> {
    let (html, warnings) = match (&case.plain_html, &case.html, &case.raises) {
        (Some(plain), _, None) => (Ok(plain.clone()), Vec::new()),
        (None, Some(html), None) => (Ok(html.clone()), case.warnings.clone()),
        (None, None, Some(raises)) => (Err(raises.clone()), case.warnings.clone()),
        _ => return Err("  neither one HTML nor one exception".to_string()),
    };
    compare(&html, &result.html)?;
    compare(&warnings, &result.warnings)?;
    let differs = case.plain_html.is_some();
    if (differs || case.opts == "{}") && differs == result.notices.is_empty() {
        return Err(format!("  notices: {:?}", result.notices));
    }
    Ok(())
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
    let mut unread = Vec::new();
    let mut outcomes = Vec::new();
    for case in &FIXTURE.bridge_cases {
        let id = case.id.as_str();
        match bridge_options(case) {
            Some(options) => {
                let result = run_bridge(case, &options);
                outcomes.push((id, result.map(|result| compare_bridge(case, &result))));
            }
            None => unread.push(id),
        }
    }
    assert_eq!(unread, NO_CONFIGURATION, "the cases without options");
    check_group("bridge", outcomes);
}

/// The lexer the bridge chooses is of the class Sphinx built, or the port has
/// none of that class.
#[test]
fn the_bridge_chooses_the_lexer_sphinx_builds() {
    let ported = [
        "TextLexer",
        "PythonLexer",
        "PythonConsoleLexer",
        "PythonTracebackLexer",
        "CLexer",
    ];
    for case in &FIXTURE.bridge_cases {
        // Building it raised.
        let Some(built) = case.lexer.as_deref() else {
            continue;
        };
        let expected = match choose(&case.lang, &case.source) {
            Choice::Ported { lexer, .. } => match lexer {
                Ported::Text => "TextLexer",
                Ported::Python => "PythonLexer",
                Ported::PythonConsole => "PythonConsoleLexer",
                Ported::PythonTraceback => "PythonTracebackLexer",
                Ported::C => "CLexer",
            },
            Choice::Unknown => "TextLexer",
            Choice::Unported(_) => {
                assert!(!ported.contains(&built), "{}: {built} is ported", case.id);
                continue;
            }
            Choice::Guess => continue,
        };
        assert_eq!(built, expected, "{}", case.id);
    }
}

/// The digests of the Python files of the locked site-packages, which
/// `tools/gen_pygments_corpus_digests.py` writes and describes.
const CORPUS: &str = include_str!("../../tests/fixtures/pygments_corpus_digests.tsv");

/// The digest of a token stream as the list has it.
fn digest_of_tokens(tokens: &[(Tok, String)]) -> String {
    let mut stream = Sha256::new();
    for (tok, value) in tokens.iter().filter(|(_, value)| !value.is_empty()) {
        let value = serde_json::to_string(value).expect("a string is JSON");
        stream.update(format!("{}\t{value}\n", tok.name()));
    }
    format!("{:x}", stream.finalize())
}

/// Reads the files from the locked core profile, or from the site-packages
/// directory that `PYGMENTS_CORPUS_ROOT` names.
#[test]
#[ignore = "needs the locked Python profile; run it in a release build with --nocapture"]
fn the_locked_site_packages_lex_as_in_pygments() {
    let root = std::env::var_os("PYGMENTS_CORPUS_ROOT").map(PathBuf::from);
    let root = root.unwrap_or_else(|| {
        let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        root.extend(["tools", "oracle_profiles", "core", ".venv"]);
        root.extend(["lib", "python3.12", "site-packages"]);
        root
    });
    assert!(
        root.is_dir(),
        "no directory {}. This makes the locked one:\n  \
         uv sync --locked --python 3.12.2 --project tools/oracle_profiles/core\n\
         PYGMENTS_CORPUS_ROOT names the site-packages of another place.",
        root.display()
    );

    let mut failures = Vec::new();
    let (mut files, mut bytes, mut count) = (0, 0, 0);
    let mut time = Duration::ZERO;
    for line in CORPUS.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let [path, lexer, stream, file] = fields[..] else {
            panic!("not four fields: {line}");
        };
        let lexer = match lexer {
            "python" => Ported::Python,
            "c" => Ported::C,
            _ => panic!("{path}: no such lexer: {lexer}"),
        };
        let mut place = root.clone();
        place.extend(path.split('/'));
        let data = match std::fs::read(&place) {
            Ok(data) => data,
            Err(error) => {
                failures.push(format!("{path}: {error}"));
                continue;
            }
        };
        if format!("{:x}", Sha256::digest(&data)) != file {
            failures.push(format!("{path}: not the file of the locked environment"));
            continue;
        }
        let text = String::from_utf8(data).expect("the list holds UTF-8 files");

        let start = Instant::now();
        let tokens = tokens(lexer, &text, &LexerOptions::PYGMENTS);
        time += start.elapsed();
        files += 1;
        bytes += text.len();
        count += tokens.iter().filter(|(_, value)| !value.is_empty()).count();
        if digest_of_tokens(&tokens) != stream {
            failures.push(format!(
                "{path}: other tokens than Pygments' (a case of tools/gen_pygments_fixture.py \
                 with its text names the first)"
            ));
        }
    }
    let megabytes = bytes as f64 / 1e6;
    let seconds = time.as_secs_f64();
    println!(
        "{files} files, {megabytes:.1} MB, {count} tokens in {seconds:.2} s: \
         {:.0} files, {:.1} MB, {:.0} tokens per second",
        files as f64 / seconds,
        megabytes / seconds,
        count as f64 / seconds,
    );
    assert!(
        failures.is_empty(),
        "{} files fail:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(files >= 900, "the list is cut off: {files} files");
}

/// Texts that keep a lexer busy, each a `part`-th of its full size: states
/// that are never left, comments and strings that are never closed.
fn hostile_texts(part: usize) -> [(&'static str, Ported, String); 6] {
    let repeated = |unit: &str, count: usize| unit.repeat(count / part);
    let brackets = repeated("(", 200_000) + "\n";
    let words = "Some words of a long text.\n";
    [
        (
            "lines of \"\"\"x",
            Ported::Python,
            repeated("\"\"\"x\n", 100_000),
        ),
        ("lines of /* x", Ported::C, repeated("/* x\n", 100_000)),
        ("one line of (", Ported::Python, brackets.clone()),
        ("one line of (", Ported::C, brackets),
        (
            "lines of >>> x = $",
            Ported::PythonConsole,
            repeated(">>> x = $\n", 50_000),
        ),
        (
            "plain text",
            Ported::Text,
            repeated(words, 5_000_000 / words.len()),
        ),
    ]
}

/// The time a lexer takes for a text that ends with a line end and begins with
/// none. The tokens hold all of it.
fn time_of_hostile_text(name: &str, lexer: Ported, text: &str) -> Duration {
    let start = Instant::now();
    let tokens = tokens(lexer, text, &LexerOptions::PYGMENTS);
    let time = start.elapsed();
    let values: String = tokens.iter().map(|(_, value)| value.as_str()).collect();
    assert!(values == text, "{name}: the tokens do not give the text");
    time
}

const SMALL_PART: usize = 50;

#[test]
fn hostile_inputs_finish_small() {
    for (name, lexer, text) in hostile_texts(SMALL_PART) {
        time_of_hostile_text(name, lexer, &text);
    }
}

/// Prints the time of each text at a fiftieth of its size and in full: a time
/// that grows with the text is about fifty times the other.
#[test]
#[ignore = "a measurement; run it in a release build with --nocapture"]
fn hostile_inputs_finish() {
    const LIMIT: Duration = Duration::from_secs(60);
    let texts = hostile_texts(SMALL_PART).into_iter().zip(hostile_texts(1));
    for ((name, lexer, small), (_, _, full)) in texts {
        let bytes = full.len();
        let lexing = thread::spawn(move || {
            // The first run compiles the lexer's patterns.
            time_of_hostile_text(name, lexer, &small);
            let small = time_of_hostile_text(name, lexer, &small);
            (small, time_of_hostile_text(name, lexer, &full))
        });
        let start = Instant::now();
        while !lexing.is_finished() {
            assert!(
                start.elapsed() < LIMIT,
                "{name}, {lexer:?}: no end in {LIMIT:?}"
            );
            thread::sleep(Duration::from_millis(1));
        }
        let (small, full) = lexing.join().expect("the tokens give the text");
        println!(
            "{name}, {lexer:?}, {bytes} bytes: {:.1} ms, {:.1} times a fiftieth of it",
            full.as_secs_f64() * 1e3,
            full.as_secs_f64() / small.as_secs_f64(),
        );
    }
}
