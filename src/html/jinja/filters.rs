//! The filters whose minijinja version is missing or gives another text:
//! MarkupSafe's, Jinja2's `title`, and the four Sphinx adds; and Jinja2's
//! test `sequence`.

use minijinja::value::ValueKind;
use minijinja::{Environment, Error, ErrorKind, Value};

use super::globals::{is_dict, markup, py_str_value};
use super::preprocess::ROUND_OR_PPRINT;
use super::{failure, TemplateFailure, RENDER_FAILURE};
use crate::html::pytext::{self, markupsafe_escape};
use crate::pyformat;
use crate::utils::py_isspace;

pub(super) fn register(env: &mut Environment<'static>) {
    env.add_filter("e", escape);
    env.add_filter("escape", escape);
    env.add_filter("striptags", striptags);
    env.add_filter("title", title);
    env.add_filter("tobool", tobool);
    env.add_filter("toint", toint);
    env.add_filter("todim", todim);
    env.add_filter("slice_index", slice_index);
    // The static check finds these two behind a `|`; the guard, on every
    // other way to a filter (`map("round")`, `{% filter pprint %}`).
    for name in ["round", "pprint"] {
        env.add_filter(name, move |_: &[Value]| -> Result<Value, Error> {
            Err(failure(TemplateFailure::Rejected, ROUND_OR_PPRINT, name))
        });
    }
    env.add_test("sequence", is_sequence);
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

/// `_slice_index` (`sphinx/jinja2glue.py:63-83`): the entries of the general
/// index in `slices` columns of about the same height, an entry counting one
/// line and one for each of its subitems.
fn slice_index(values: Value, slices: i64) -> Result<Value, Error> {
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
    let per_slice = heights.iter().sum::<usize>() / slices.max(1);

    let mut columns = Vec::with_capacity(slices);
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
