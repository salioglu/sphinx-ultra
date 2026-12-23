//! The Python text functions Sphinx's HTML builder and its templates go
//! through, and [`PyLiteral`], the Python value they format. Every port is
//! compared with CPython 3.12.2 and MarkupSafe 3.0.3 row by row, over
//! `tests/fixtures/pytext_units.json` (`tools/gen_pytext_fixture.py`).

use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde_json::Value;

use super::entities::{HTML5, INVALID_CHARREFS, INVALID_CODEPOINTS};
use crate::pyformat::float_repr;
use crate::utils::{py_repr_str, py_split};

/// A Python value with its type and order kept: a `conf.py` literal, a
/// theme option, a context value.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PyLiteral {
    None,
    Bool(bool),
    Int(i64),
    /// An `int` outside `i64`: its canonical decimal digits, with a leading
    /// `-` when negative.
    BigInt(String),
    Float(f64),
    Str(String),
    List(Vec<PyLiteral>),
    Tuple(Vec<PyLiteral>),
    /// Insertion order; string keys only.
    Dict(Vec<(String, PyLiteral)>),
}

impl PyLiteral {
    /// Python `bool(value)`: a NaN is true, `-0.0` false.
    pub(crate) fn is_truthy(&self) -> bool {
        match self {
            PyLiteral::None => false,
            PyLiteral::Bool(value) => *value,
            PyLiteral::Int(value) => *value != 0,
            PyLiteral::BigInt(_) => true,
            PyLiteral::Float(value) => *value != 0.0,
            PyLiteral::Str(text) => !text.is_empty(),
            PyLiteral::List(items) | PyLiteral::Tuple(items) => !items.is_empty(),
            PyLiteral::Dict(items) => !items.is_empty(),
        }
    }

    /// Python `type(value).__name__`.
    pub(crate) fn type_name(&self) -> &'static str {
        match self {
            PyLiteral::None => "NoneType",
            PyLiteral::Bool(_) => "bool",
            PyLiteral::Int(_) | PyLiteral::BigInt(_) => "int",
            PyLiteral::Float(_) => "float",
            PyLiteral::Str(_) => "str",
            PyLiteral::List(_) => "list",
            PyLiteral::Tuple(_) => "tuple",
            PyLiteral::Dict(_) => "dict",
        }
    }

    /// The value a `Dict` holds under `key`; `None` for any other value.
    pub(crate) fn get(&self, key: &str) -> Option<&PyLiteral> {
        match self {
            PyLiteral::Dict(items) => items
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// The JSON value `conf_values` holds: a tuple is an array, a dict an
    /// object (its order lost), a non-finite float `null`. An `int` outside
    /// `i64` is the string of its digits, which Sphinx's `.buildinfo` hash
    /// reads as it reads the `int`.
    pub(crate) fn to_json(&self) -> Value {
        match self {
            PyLiteral::None => Value::Null,
            PyLiteral::Bool(value) => Value::from(*value),
            PyLiteral::Int(value) => Value::from(*value),
            PyLiteral::Float(value) => Value::from(*value),
            PyLiteral::BigInt(text) | PyLiteral::Str(text) => Value::from(text.as_str()),
            PyLiteral::List(items) | PyLiteral::Tuple(items) => {
                items.iter().map(PyLiteral::to_json).collect()
            }
            PyLiteral::Dict(items) => Value::Object(
                items
                    .iter()
                    .map(|(key, value)| (key.clone(), value.to_json()))
                    .collect(),
            ),
        }
    }

    /// Reads PY-JSON, the encoding this repository's Python generators
    /// write: a scalar stands for itself and an array for a list; a tuple,
    /// a dict, a float and an int outside `i64` are objects with a `__py__`
    /// tag. The tags that only a captured template context holds are an
    /// error.
    #[cfg(test)]
    pub(crate) fn from_py_json(value: &Value) -> Result<PyLiteral, String> {
        let refused = || format!("no PY-JSON literal: {value}");
        let list = |items: &Value| -> Result<Vec<PyLiteral>, String> {
            let items = items.as_array().ok_or_else(refused)?;
            items.iter().map(PyLiteral::from_py_json).collect()
        };
        Ok(match value {
            Value::Null => PyLiteral::None,
            Value::Bool(value) => PyLiteral::Bool(*value),
            Value::Number(number) => PyLiteral::Int(number.as_i64().ok_or_else(refused)?),
            Value::String(text) => PyLiteral::Str(text.clone()),
            Value::Array(_) => PyLiteral::List(list(value)?),
            Value::Object(object) => match object.get("__py__").and_then(Value::as_str) {
                Some("tuple") => PyLiteral::Tuple(list(&value["items"])?),
                Some("dict") => {
                    let items = value["items"].as_array().ok_or_else(refused)?;
                    let entry = |item: &Value| match item.as_array().map(Vec::as_slice) {
                        Some([Value::String(key), value]) => {
                            Ok((key.clone(), PyLiteral::from_py_json(value)?))
                        }
                        _ => Err(refused()),
                    };
                    PyLiteral::Dict(items.iter().map(entry).collect::<Result<_, _>>()?)
                }
                Some("int") => {
                    let text = value["digits"].as_str().ok_or_else(refused)?;
                    let digits = text.strip_prefix('-').unwrap_or(text);
                    let canonical = !digits.is_empty()
                        && !digits.starts_with('0')
                        && digits.bytes().all(|digit| digit.is_ascii_digit());
                    if !canonical || text.parse::<i64>().is_ok() {
                        return Err(refused());
                    }
                    PyLiteral::BigInt(text.to_string())
                }
                Some("float") => {
                    let repr = value["repr"].as_str().ok_or_else(refused)?;
                    PyLiteral::Float(repr.parse().map_err(|_| refused())?)
                }
                _ => return Err(refused()),
            },
        })
    }
}

/// Python `str(value)`.
pub(crate) fn py_str(value: &PyLiteral) -> String {
    match value {
        PyLiteral::Str(text) => text.clone(),
        _ => py_repr(value),
    }
}

/// Python `repr(value)`, with the gap [`py_repr_str`] records.
pub(crate) fn py_repr(value: &PyLiteral) -> String {
    let joined = |items: &[PyLiteral]| items.iter().map(py_repr).collect::<Vec<_>>().join(", ");
    match value {
        PyLiteral::None => "None".to_string(),
        PyLiteral::Bool(true) => "True".to_string(),
        PyLiteral::Bool(false) => "False".to_string(),
        PyLiteral::Int(value) => value.to_string(),
        PyLiteral::BigInt(digits) => digits.clone(),
        PyLiteral::Float(value) => float_repr(*value),
        PyLiteral::Str(text) => py_repr_str(text),
        PyLiteral::List(items) => format!("[{}]", joined(items)),
        PyLiteral::Tuple(items) if items.len() == 1 => format!("({},)", joined(items)),
        PyLiteral::Tuple(items) => format!("({})", joined(items)),
        PyLiteral::Dict(items) => {
            let entries: Vec<String> = items
                .iter()
                .map(|(key, value)| format!("{}: {}", py_repr_str(key), py_repr(value)))
                .collect();
            format!("{{{}}}", entries.join(", "))
        }
    }
}

/// Python `json.dumps(value)` with its defaults (CPython 3.12.2,
/// `Lib/json/encoder.py`).
#[allow(dead_code)] // 5b-T24: mathjax_scripts, commit B
pub(crate) fn py_json_dumps(value: &PyLiteral) -> String {
    match value {
        PyLiteral::None => "null".to_string(),
        PyLiteral::Bool(value) => value.to_string(),
        PyLiteral::Int(value) => value.to_string(),
        PyLiteral::BigInt(digits) => digits.clone(),
        PyLiteral::Float(value) if value.is_nan() => "NaN".to_string(),
        PyLiteral::Float(f64::INFINITY) => "Infinity".to_string(),
        PyLiteral::Float(f64::NEG_INFINITY) => "-Infinity".to_string(),
        PyLiteral::Float(value) => float_repr(*value),
        PyLiteral::Str(text) => json_string(text),
        PyLiteral::List(items) | PyLiteral::Tuple(items) => {
            let items: Vec<String> = items.iter().map(py_json_dumps).collect();
            format!("[{}]", items.join(", "))
        }
        PyLiteral::Dict(items) => {
            let entries: Vec<String> = items
                .iter()
                .map(|(key, value)| format!("{}: {}", json_string(key), py_json_dumps(value)))
                .collect();
            format!("{{{}}}", entries.join(", "))
        }
    }
}

/// `py_encode_basestring_ascii`: a character outside printable ASCII is
/// written as its UTF-16 code units.
fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ' '..='~' => out.push(c),
            c => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
    out
}

/// `markupsafe.escape(text)` (`SP/markupsafe/_native.py:1-8`).
pub(crate) fn markupsafe_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('>', "&gt;")
        .replace('<', "&lt;")
        .replace('\'', "&#39;")
        .replace('"', "&#34;")
}

/// Python `html.escape(text)` with its default `quote=True`.
pub(crate) fn html_escape_quote(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

/// `markupsafe.Markup(text).striptags()`
/// (`SP/markupsafe/__init__.py:199-228`): comments removed, then tags, runs
/// of white space made one space, and character references replaced last.
pub(crate) fn striptags(text: &str) -> String {
    let mut value = text.to_string();
    remove_spans(&mut value, "<!--", "-->");
    remove_spans(&mut value, "<", ">");
    html_unescape(&py_split(&value).collect::<Vec<_>>().join(" "))
}

/// Removes the first `open` with everything up to and including the first
/// `close` after it, again from the start of what is left, until there is
/// no such pair. The search for `close` starts at `open` itself, so `<!-->`
/// is a whole comment.
fn remove_spans(value: &mut String, open: &str, close: &str) {
    while let Some(start) = value.find(open) {
        let Some(length) = value[start..].find(close) else {
            break;
        };
        value.replace_range(start..start + length + close.len(), "");
    }
}

/// `_charref` (`Lib/html/__init__.py:117-119`).
static CHARREF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"&(#[0-9]+;?|#[xX][0-9a-fA-F]+;?|[^\t\n\f <&#;]{1,32};?)").unwrap()
});

/// CPython's default `sys.int_info.default_max_str_digits`.
const MAX_INT_DIGITS: usize = 4300;

/// `html.unescape(text)` (CPython 3.12.2, `Lib/html/__init__.py:91-132`).
///
/// One divergence: a decimal reference of more than 4,300 digits, for which
/// CPython's `int()` raises `ValueError`, gives U+FFFD here.
pub(crate) fn html_unescape(text: &str) -> String {
    CHARREF
        .replace_all(text, |captures: &Captures| replace_charref(&captures[1]))
        .into_owned()
}

/// `_replace_charref`, for a reference without its `&`.
fn replace_charref(reference: &str) -> String {
    match reference.strip_prefix('#') {
        Some(number) => replace_numeric(number.trim_end_matches(';')),
        None => replace_named(reference),
    }
}

fn replace_numeric(number: &str) -> String {
    const REPLACEMENT: &str = "\u{fffd}";
    let parsed = match number.strip_prefix(['x', 'X']) {
        Some(digits) => u32::from_str_radix(digits, 16),
        None if number.len() > MAX_INT_DIGITS => return REPLACEMENT.to_string(),
        None => number.parse(),
    };
    // The digits are all valid, so a failure is a number above `u32::MAX`.
    let Ok(number) = parsed else {
        return REPLACEMENT.to_string();
    };
    if let Ok(index) = INVALID_CHARREFS.binary_search_by_key(&number, |&(number, _)| number) {
        return INVALID_CHARREFS[index].1.to_string();
    }
    // `None` is a surrogate or a number above 0x10FFFF.
    let Some(c) = char::from_u32(number) else {
        return REPLACEMENT.to_string();
    };
    if INVALID_CODEPOINTS.binary_search(&number).is_ok() {
        return String::new();
    }
    c.to_string()
}

/// The whole name's text, or that of its longest prefix of two characters
/// or more that is a name, with the rest behind it.
fn replace_named(name: &str) -> String {
    if let Some(text) = html5(name) {
        return text.to_string();
    }
    // Every name of the table is ASCII, so byte and character lengths agree
    // for the prefixes that can match.
    for end in (2..name.len()).rev() {
        if let Some(text) = name.get(..end).and_then(html5) {
            return format!("{text}{}", &name[end..]);
        }
    }
    format!("&{name}")
}

fn html5(name: &str) -> Option<&'static str> {
    HTML5
        .binary_search_by_key(&name, |&(name, _)| name)
        .ok()
        .map(|index| HTML5[index].1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_literals::{big, d, i, l, s, t};
    use serde_json::{json, Value};

    #[test]
    fn pytext_units_match_cpython() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/pytext_units.json")).unwrap();
        let header = &fixture["header"];
        assert_eq!(header["python"], "3.12.2");
        assert_eq!(header["markupsafe"], "3.0.3");
        assert_eq!(header["unidata"], "15.0.0");

        let mut mismatches = Vec::new();
        let mut check = |row: String, input: &Value, expected: &Value, actual: Value| {
            if *expected != actual {
                mismatches.push(format!(
                    "{row}: input {input}, expected {expected}, actual {actual}"
                ));
            }
        };

        type Port = fn(&str) -> String;
        let text_sections: [(&str, Port, usize); 4] = [
            ("markupsafe_escape", markupsafe_escape, 7),
            ("html_escape_quote", html_escape_quote, 7),
            ("striptags", striptags, 21),
            ("html_unescape", html_unescape, 55),
        ];
        for (section, port, at_least) in text_sections {
            let rows = fixture[section].as_array().unwrap();
            assert!(rows.len() >= at_least, "{section}: {} rows", rows.len());
            for (index, row) in rows.iter().enumerate() {
                let actual = port(row["in"].as_str().unwrap());
                check(
                    format!("{section}[{index}]"),
                    &row["in"],
                    &row["out"],
                    actual.into(),
                );
            }
        }

        let rows = fixture["values"].as_array().unwrap();
        assert!(rows.len() >= 48, "values: {} rows", rows.len());
        for (index, row) in rows.iter().enumerate() {
            let input = &row["value"];
            let value = PyLiteral::from_py_json(input).unwrap();
            for (key, actual) in [
                ("str", Value::from(py_str(&value))),
                ("repr", Value::from(py_repr(&value))),
                ("truthy", Value::from(value.is_truthy())),
            ] {
                check(format!("values[{index}].{key}"), input, &row[key], actual);
            }
        }

        let rows = fixture["json_dumps"].as_array().unwrap();
        assert!(rows.len() >= 100, "json_dumps: {} rows", rows.len());
        for (index, row) in rows.iter().enumerate() {
            let input = &row["value"];
            let actual = py_json_dumps(&PyLiteral::from_py_json(input).unwrap());
            check(
                format!("json_dumps[{index}]"),
                input,
                &row["json"],
                actual.into(),
            );
        }

        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    #[test]
    fn named_rows() {
        assert_eq!(markupsafe_escape("&<>'\""), "&amp;&lt;&gt;&#39;&#34;");
        assert_eq!(html_escape_quote("&<>'\""), "&amp;&lt;&gt;&#x27;&quot;");

        for (input, expected) in [
            ("Main &raquo;\t<em>About</em>", "Main \u{bb} About"),
            ("a<!-- b", "a<!-- b"),
            ("<a href=\"x>y\">t</a>", "y\">t"),
            ("a\u{1c}b\u{1f}c", "a b c"),
            ("&amp;lt;", "&lt;"),
        ] {
            assert_eq!(striptags(input), expected, "{input:?}");
        }

        for (input, expected) in [
            ("&notit;", "\u{ac}it;"),
            ("&Amp;", "&Amp;"),
            ("&#x80;", "\u{20ac}"),
            ("&#xD800;", "\u{fffd}"),
            ("&#x10FFFF;", ""),
            ("&#99999999999999999999;", "\u{fffd}"),
        ] {
            assert_eq!(html_unescape(input), expected, "{input:?}");
        }

        // The recorded divergence: CPython's `int()` raises `ValueError`
        // from 4,301 decimal digits on, whatever number they spell.
        let digits = |count: usize| format!("&#{:0>count$};", "65");
        assert_eq!(html_unescape(&digits(4300)), "A");
        assert_eq!(html_unescape(&digits(4301)), "\u{fffd}");

        let dict = PyLiteral::Dict(vec![("k".to_string(), PyLiteral::Str("it's".to_string()))]);
        assert_eq!(py_str(&dict), r#"{'k': "it's"}"#);
        let floats = PyLiteral::List(vec![PyLiteral::Float(0.1), PyLiteral::Float(1e16)]);
        assert_eq!(py_str(&floats), "[0.1, 1e+16]");
        let quotes = PyLiteral::Str("both ' and \"".to_string());
        assert_eq!(py_repr(&quotes), r#"'both \' and "'"#);

        // oracle: `S5b/plan5b2/probes/p06_json.out`.
        let delimiters = l([l([s("$"), s("$")]), l([s("\\("), s("\\)")])]);
        for (value, expected) in [
            (big("9223372036854775808"), "9223372036854775808"),
            (
                d([("n", big("-9223372036854775809"))]),
                r#"{"n": -9223372036854775809}"#,
            ),
            (PyLiteral::Float(f64::INFINITY), "Infinity"),
            (PyLiteral::Float(f64::NEG_INFINITY), "-Infinity"),
            (PyLiteral::Float(f64::NAN), "NaN"),
            (PyLiteral::Float(1e16), "1e+16"),
            (PyLiteral::Float(-0.0), "-0.0"),
            (PyLiteral::Float(1.0), "1.0"),
            (PyLiteral::Float(5e-324), "5e-324"),
            (s("</script><!-- & ' >"), r#""</script><!-- & ' >""#),
            (
                s("quote \" backslash \\ slash /"),
                r#""quote \" backslash \\ slash /""#,
            ),
            (s("\u{8}\u{c}\n\r\t"), r#""\b\f\n\r\t""#),
            (s("\u{0}\u{1}\u{1f}"), r#""\u0000\u0001\u001f""#),
            (s("\u{7f}"), r#""\u007f""#),
            (s("café ☃"), r#""caf\u00e9 \u2603""#),
            (s("\u{1f600}"), r#""\ud83d\ude00""#),
            (s("\u{2028}\u{2029}"), r#""\u2028\u2029""#),
            (t([i(1), s("a"), PyLiteral::None]), r#"[1, "a", null]"#),
            (t([]), "[]"),
            (l([l([])]), "[[]]"),
            (d([("b", i(1)), ("a", i(2))]), r#"{"b": 1, "a": 2}"#),
            (d([]), "{}"),
            (d([("é", PyLiteral::Bool(true))]), r#"{"\u00e9": true}"#),
            (
                d([("tex", d([("inlineMath", delimiters)]))]),
                r#"{"tex": {"inlineMath": [["$", "$"], ["\\(", "\\)"]]}}"#,
            ),
        ] {
            assert_eq!(py_json_dumps(&value), expected, "{value:?}");
        }
    }

    #[test]
    fn entity_tables_have_cpython_shape() {
        assert_eq!(HTML5.len(), 2231);
        assert!(HTML5.windows(2).all(|pair| pair[0].0 < pair[1].0));
        let with_semicolon = HTML5.iter().filter(|(name, _)| name.ends_with(';'));
        assert_eq!(with_semicolon.count(), 2125);
        assert_eq!(HTML5.iter().map(|(name, _)| name.len()).max(), Some(32));
        let long_values = HTML5.iter().filter(|(_, text)| text.chars().count() > 1);
        assert_eq!(long_values.count(), 93);

        assert_eq!(INVALID_CHARREFS.len(), 34);
        assert!(INVALID_CHARREFS
            .windows(2)
            .all(|pair| pair[0].0 < pair[1].0));
        assert_eq!(INVALID_CODEPOINTS.len(), 126);
        assert!(INVALID_CODEPOINTS.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn py_json_rules() {
        let decode = |value: Value| PyLiteral::from_py_json(&value);
        assert_eq!(
            decode(json!({"__py__": "tuple", "items": [1, "a"]})),
            Ok(PyLiteral::Tuple(vec![
                PyLiteral::Int(1),
                PyLiteral::Str("a".to_string())
            ]))
        );
        assert_eq!(
            decode(json!({"__py__": "dict", "items": [["b", 1], ["a", [null]]]})),
            Ok(PyLiteral::Dict(vec![
                ("b".to_string(), PyLiteral::Int(1)),
                ("a".to_string(), PyLiteral::List(vec![PyLiteral::None])),
            ]))
        );
        assert_eq!(
            decode(json!({"__py__": "float", "repr": "1e+16"})),
            Ok(PyLiteral::Float(1e16))
        );
        assert_eq!(
            decode(json!({"__py__": "float", "repr": "inf"})),
            Ok(PyLiteral::Float(f64::INFINITY))
        );
        for digits in ["9223372036854775808", "-9223372036854775809"] {
            assert_eq!(
                decode(json!({"__py__": "int", "digits": digits})),
                Ok(PyLiteral::BigInt(digits.to_string()))
            );
        }
        let nan = decode(json!({"__py__": "float", "repr": "nan"}));
        assert!(matches!(nan, Ok(PyLiteral::Float(x)) if x.is_nan()));

        for bad in [
            json!(0.5),
            json!(u64::MAX),
            json!({"a": 1}),
            json!({"__py__": "int", "digits": "9223372036854775807"}),
            json!({"__py__": "int", "digits": "-9223372036854775808"}),
            json!({"__py__": "int", "digits": "09223372036854775808"}),
            json!({"__py__": "int", "digits": "+9223372036854775808"}),
            json!({"__py__": "int", "digits": "9_223_372_036_854_775_808"}),
            json!({"__py__": "int", "digits": "-"}),
            json!({"__py__": "int", "digits": ""}),
            json!({"__py__": "int", "digits": 1}),
            json!({"__py__": "set", "items": []}),
            json!({"__py__": "markup", "text": "x"}),
            json!({"__py__": "css", "filename": "a.css", "priority": 1,
                   "attributes": {"__py__": "dict", "items": []}}),
            json!({"__py__": "js", "filename": "a.js", "priority": 1,
                   "attributes": {"__py__": "dict", "items": []}}),
            json!({"__py__": "callable", "name": "f"}),
            json!({"__py__": "other", "type": "T", "repr": "T()"}),
        ] {
            // Inside a container, so that a nested value is refused too.
            let error = decode(json!([bad])).unwrap_err();
            assert!(error.contains(&bad.to_string()), "{bad}: {error}");
        }
    }

    #[test]
    fn to_json_and_get() {
        let tuple = PyLiteral::Tuple(vec![PyLiteral::Int(1), PyLiteral::Str("a".to_string())]);
        assert_eq!(tuple.to_json(), json!([1, "a"]));

        let dict = PyLiteral::Dict(vec![
            ("b".to_string(), PyLiteral::Int(1)),
            ("a".to_string(), PyLiteral::Int(2)),
        ]);
        assert_eq!(dict.to_json(), json!({"a": 2, "b": 1}));
        assert_eq!(dict.get("a"), Some(&PyLiteral::Int(2)));
        assert_eq!(dict.get("x"), None);

        assert_eq!(PyLiteral::Float(0.5).to_json(), json!(0.5));
        let digits = "9223372036854775808";
        let big = PyLiteral::BigInt(digits.to_string());
        assert_eq!(big.to_json(), json!(digits));
        assert_eq!(PyLiteral::Float(f64::INFINITY).to_json(), Value::Null);
        assert_eq!(PyLiteral::Str("x".to_string()).get("x"), None);
    }
}
