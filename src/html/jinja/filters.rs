//! The filters and tests of Sphinx's environment that minijinja lacks or
//! answers otherwise, and the names only minijinja has.

use minijinja::value::ValueKind;
use minijinja::{AutoEscape, Environment, Error, ErrorKind, State, Value};

use super::globals::{bind, is_dict, is_loop, markup, py_str_value};
use super::preprocess::ROUND_OR_PPRINT;
use super::{failure, jinja2_only, TemplateFailure, JINJA2_ONLY, RENDER_FAILURE};
use crate::html::pytext::{self, markupsafe_escape};
use crate::pyformat;
use crate::utils::py_isspace;

/// What minijinja has and Jinja2 does not: a template that uses one fails in
/// Sphinx.
const MINIJINJA_ONLY_FILTERS: [&str; 5] = ["bool", "chain", "lines", "split", "zip"];
const MINIJINJA_ONLY_TESTS: [&str; 4] = ["endingwith", "int", "safe", "startingwith"];

/// The filters of Jinja2 3.1.6 that minijinja does not have. They are
/// registered to fail: `map` and `select` do not name what they do not find.
const JINJA2_ONLY_FILTERS: [&str; 11] = [
    "center",
    "filesizeformat",
    "forceescape",
    "random",
    "tojson",
    "truncate",
    "urlencode",
    "urlize",
    "wordcount",
    "wordwrap",
    "xmlattr",
];
const JINJA2_ONLY_TEST: &str = "callable";

pub(super) fn register(env: &mut Environment<'static>) {
    for name in MINIJINJA_ONLY_FILTERS {
        env.remove_filter(name);
    }
    for name in MINIJINJA_ONLY_TESTS {
        env.remove_test(name);
    }
    for name in JINJA2_ONLY_FILTERS {
        env.add_filter(name, jinja2_only("filter", name));
    }
    env.add_test(JINJA2_ONLY_TEST, jinja2_only("test", JINJA2_ONLY_TEST));
    env.add_filter("e", escape);
    env.add_filter("escape", escape);
    env.add_filter("striptags", striptags);
    env.add_filter("title", title);
    env.add_filter("tobool", tobool);
    env.add_filter("toint", toint);
    env.add_filter("todim", todim);
    env.add_filter("slice_index", slice_index);
    env.add_filter("slice", slice);
    env.add_filter("default", default);
    env.add_filter("d", default);
    env.add_filter("string", string);
    env.add_filter("join", join);
    env.add_filter("length", length);
    env.add_filter("count", length);
    // The static check finds these two behind a `|`; the guard, on every
    // other way to a filter (`map("round")`, `{% filter pprint %}`).
    for name in ["round", "pprint"] {
        env.add_filter(name, move |_: &[Value]| -> Result<Value, Error> {
            Err(failure(TemplateFailure::Rejected, ROUND_OR_PPRINT, name))
        });
    }
    env.add_test("sequence", is_sequence);
    env.add_test("iterable", is_iterable);
    env.add_test("number", is_number);
    env.add_test("lower", is_lower);
    env.add_test("upper", is_upper);
}

/// `do_default` (`jinja2/filters.py:546-576`).
fn default(value: Value, args: &[Value]) -> Result<Value, Error> {
    let [default_value, boolean] = bind(args, ["default_value", "boolean"])?;
    let boolean = boolean.is_some_and(|boolean| boolean.is_true());
    Ok(if value.is_undefined() || (boolean && !value.is_true()) {
        default_value.unwrap_or_else(|| Value::from(""))
    } else {
        value
    })
}

/// `soft_str` (`markupsafe`): a string stays what it is, a safe one safe.
fn string(value: Value) -> Value {
    if value.as_str().is_some() {
        value
    } else {
        Value::from(py_str_value(&value))
    }
}

/// `do_join` (`jinja2/filters.py:580-635`). In an `{% autoescape true %}`
/// region a safe separator or item makes the text safe and the others escaped.
fn join(state: &State, value: Value, args: &[Value]) -> Result<Value, Error> {
    let [separator, attribute] = bind(args, ["d", "attribute"])?;
    if attribute.is_some_and(|attribute| !attribute.is_none()) {
        let detail = "join filter with an attribute";
        return Err(failure(TemplateFailure::LayerOnly, JINJA2_ONLY, detail));
    }
    let separator = separator.unwrap_or_default();
    let items: Vec<Value> = value.try_iter()?.collect();
    let escapes = state.auto_escape() != AutoEscape::None
        && (separator.is_safe() || items.iter().any(Value::is_safe));
    let text = |value: &Value| {
        if escapes {
            py_str_value(&escape(value.clone()))
        } else {
            py_str_value(value)
        }
    };
    let items: Vec<String> = items.iter().map(text).collect();
    let joined = items.join(&text(&separator));
    Ok(if escapes {
        markup(joined)
    } else {
        Value::from(joined)
    })
}

/// `len`; an undefined value has the length 0 (`jinja2/runtime.py`,
/// `Undefined.__len__`).
fn length(value: &Value) -> Result<usize, Error> {
    if value.is_undefined() {
        return Ok(0);
    }
    minijinja::filters::length(value)
}

/// `markupsafe.escape` (`markupsafe/__init__.py:24-45`).
fn escape(value: Value) -> Value {
    if value.is_safe() {
        return value;
    }
    markup(markupsafe_escape(&py_str_value(&value)))
}

/// `do_striptags` (`jinja2/filters.py:1051-1056`).
fn striptags(value: Value) -> String {
    pytext::striptags(&py_str_value(&value))
}

/// `do_title` (`jinja2/filters.py:328-341`): each run of characters between
/// white space, `-`, `(`, `{`, `[` and `<` with its first character in upper
/// case and the others in lower case.
fn title(value: Value) -> String {
    let separates = |c: char| matches!(c, '-' | '(' | '{' | '[' | '<') || py_isspace(c);
    let text = py_str_value(&value);
    let mut titled = String::with_capacity(text.len());
    for piece in text.split_inclusive(separates) {
        // A word with the separator behind it, or a separator alone.
        let mut chars = piece.chars();
        if let Some(first) = chars.next() {
            titled.extend(first.to_uppercase());
            titled.push_str(&chars.as_str().to_lowercase());
        }
    }
    titled
}

/// `_tobool` (`sphinx/jinja2glue.py:33-36`).
fn tobool(value: Value) -> bool {
    match value.as_str() {
        Some(text) => ["true", "1", "yes", "on"].contains(&text.to_lowercase().as_str()),
        None => value.is_true(),
    }
}

/// `_toint` (`sphinx/jinja2glue.py:39-43`): Python's `int()`, and 0 for the
/// `ValueError` of a string or a NaN.
fn toint(value: Value) -> Result<Value, Error> {
    if let Some(text) = value.as_str() {
        let Ok((negative, digits)) = pyformat::int(text) else {
            return Ok(Value::from(0));
        };
        let number = if negative {
            format!("-{digits}")
        } else {
            digits
        };
        // An integer minijinja has no number for stays the text it prints as.
        return Ok(match (number.parse::<i64>(), number.parse::<i128>()) {
            (Ok(number), _) => Value::from(number),
            (_, Ok(number)) => Value::from(number),
            _ => Value::from(number),
        });
    }
    match value.kind() {
        ValueKind::Undefined => Err(ErrorKind::UndefinedError.into()),
        ValueKind::Bool => Ok(Value::from(i64::from(value.is_true()))),
        ValueKind::Number if value.is_integer() => Ok(value),
        ValueKind::Number => match f64::try_from(value)? {
            number if number.is_nan() => Ok(Value::from(0)),
            number if number.abs() < i64::MAX as f64 => Ok(Value::from(number as i64)),
            number if number.abs() < i128::MAX as f64 => Ok(Value::from(number as i128)),
            // Exact: a number this large has no fraction.
            number if number.is_finite() => Ok(Value::from(format!("{number:.0}"))),
            _ => Err(refused("toint", "an infinite float")),
        },
        _ => Err(refused("toint", &py_str_value(&value))),
    }
}

/// What Jinja2 fails on as well: a value Python has no answer for.
fn refused(filter: &str, value: &str) -> Error {
    let detail = format!("{filter} filter of {value}");
    failure(TemplateFailure::Shared, RENDER_FAILURE, detail)
}

/// `_todim` (`sphinx/jinja2glue.py:46-60`): `None` is `initial`, a text of
/// digits a number of pixels, and everything else stays what it is.
fn todim(value: Value) -> Value {
    if value.is_none() {
        return Value::from("initial");
    }
    let text = py_str_value(&value);
    let is_digit = |c: char| c.is_ascii_digit() || (!c.is_ascii() && c.is_numeric());
    if text.is_empty() || !text.chars().all(is_digit) {
        return value;
    }
    match pyformat::int(&text) {
        Ok((_, number)) if number == "0" => Value::from("0"),
        Ok(_) => Value::from(format!("{text}px")),
        Err(_) => value,
    }
}

/// The most columns a list is cut into. Jinja2 makes them one at a time: it
/// never ends on an absurd number, unless the template takes the first few
/// only. Here all are made at once.
const MOST_COLUMNS: usize = 1_000_000;

fn check_columns(filter: &str, columns: usize) -> Result<(), Error> {
    if columns <= MOST_COLUMNS {
        return Ok(());
    }
    let detail = format!("{filter} filter: more than {MOST_COLUMNS} columns");
    Err(failure(TemplateFailure::LayerOnly, RENDER_FAILURE, detail))
}

/// `do_slice` (`jinja2/filters.py`), for at most [`MOST_COLUMNS`].
fn slice(
    state: &State,
    value: Value,
    count: usize,
    fill_with: Option<Value>,
) -> Result<Value, Error> {
    check_columns("slice", count)?;
    minijinja::filters::slice(state, value, count, fill_with)
}

/// `_slice_index` (`sphinx/jinja2glue.py:63-83`): the entries of the general
/// index in `slices` columns of about the same height, an entry counting one
/// line and one for each of its subitems.
fn slice_index(values: Value, args: &[Value]) -> Result<Value, Error> {
    let [slices] = bind(args, ["slices"])?;
    let slices = i64::try_from(slices.ok_or(ErrorKind::MissingArgument)?)?;
    if slices == 0 {
        return Err(refused("slice_index", "0 columns"));
    }
    let entries: Vec<Value> = values.try_iter()?.collect();
    let heights = entries
        .iter()
        .map(|entry| {
            let subitems = entry.get_item_by_index(1)?.get_item_by_index(1)?;
            let count = subitems
                .len()
                .ok_or_else(|| refused("slice_index", "an entry without a list of subitems"))?;
            Ok(1 + count)
        })
        .collect::<Result<Vec<usize>, Error>>()?;
    let slices = usize::try_from(slices).unwrap_or(0);
    check_columns("slice_index", slices)?;
    let per_slice = heights.iter().sum::<usize>() / slices.max(1);

    let mut columns = Vec::new();
    let mut offset = 0;
    for column in 1..=slices {
        let start = offset;
        if column == slices {
            offset = entries.len();
        } else {
            let mut height = 0;
            for entry_height in &heights[start..] {
                height += entry_height;
                offset += 1;
                if height >= per_slice {
                    break;
                }
            }
        }
        columns.push(Value::from(entries[start..offset].to_vec()));
    }
    Ok(Value::from(columns))
}

/// `test_sequence` (`jinja2/tests.py:167-177`): what has a length and can be
/// indexed, an undefined value among it.
fn is_sequence(value: &Value) -> bool {
    match value.kind() {
        ValueKind::Undefined | ValueKind::String | ValueKind::Seq | ValueKind::Iterable => true,
        _ => is_dict(value),
    }
}

/// `test_iterable` (`jinja2/tests.py`): what Python's `iter()` takes, an
/// undefined value among it.
fn is_iterable(value: &Value) -> bool {
    match value.kind() {
        ValueKind::Undefined | ValueKind::String | ValueKind::Seq | ValueKind::Iterable => true,
        _ => is_dict(value) || is_loop(value),
    }
}

/// `test_number`: a bool is a number in Python.
fn is_number(value: &Value) -> bool {
    matches!(value.kind(), ValueKind::Number | ValueKind::Bool)
}

/// `test_lower`: `str(value).islower()`.
fn is_lower(value: &Value) -> bool {
    is_cased(value, char::is_lowercase, char::is_uppercase)
}

/// `test_upper`: `str(value).isupper()`.
fn is_upper(value: &Value) -> bool {
    is_cased(value, char::is_uppercase, char::is_lowercase)
}

/// Whether the text has a character of the case, and none of the other case
/// or in title case.
fn is_cased(value: &Value, of_case: fn(char) -> bool, of_other: fn(char) -> bool) -> bool {
    let text = py_str_value(value);
    text.chars().any(of_case) && !text.chars().any(|c| of_other(c) || is_titlecase(c))
}

/// The general category `Lt`: a character that is neither its upper nor its
/// lower case.
fn is_titlecase(c: char) -> bool {
    !c.is_lowercase() && !c.is_uppercase() && !c.to_lowercase().eq([c]) && !c.to_uppercase().eq([c])
}
