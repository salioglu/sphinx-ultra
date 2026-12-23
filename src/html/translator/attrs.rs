//! The attribute values of a doctree, read as the Python values they stand
//! for. The doctree holds what docutils' pformat prints of a value: `None`
//! is the text `True`, a dict its `repr`. A text that is `True` in the
//! source therefore reads as `None` where an attribute may be `None`.

use std::borrow::Cow;

use crate::doctree::{AttrValue, Node};
use crate::env::std_domain::is_none_sentinel;
use crate::env::toctree::parse_py_str;

/// The truth of a value that is never `None`; an absent one is false.
pub(crate) fn flag(node: &Node, key: &'static str) -> bool {
    match node.get(key) {
        Some(AttrValue::Int(value)) => *value != 0,
        Some(AttrValue::Str(value)) => !value.is_empty(),
        Some(AttrValue::List(items)) => !items.is_empty(),
        None => false,
    }
}

/// A `str` that is never `None`.
pub(crate) fn text<'n>(node: &'n Node, key: &'static str) -> Option<&'n str> {
    match node.get(key) {
        Some(AttrValue::Str(value)) => Some(value),
        _ => None,
    }
}

/// A `str` that may be `None`.
#[allow(dead_code)] // read by the test decoder_rows
pub(crate) fn optional_text<'n>(node: &'n Node, key: &'static str) -> Option<&'n str> {
    text(node, key).filter(|value| !is_none_sentinel(value))
}

/// Whether the attribute is there and `None`.
#[allow(dead_code)] // 5b-T25c
pub(crate) fn is_none(node: &Node, key: &'static str) -> bool {
    text(node, key).is_some_and(is_none_sentinel)
}

/// An `int`, which the doctree may hold as its digits. One that does not
/// fit an `i64` is `None`.
#[allow(dead_code)] // 5b-T19
pub(crate) fn int(node: &Node, key: &'static str) -> Option<i64> {
    match node.get(key)? {
        AttrValue::Int(value) => Some(*value),
        AttrValue::Str(digits) if digits.bytes().all(|byte| byte.is_ascii_digit()) => {
            digits.parse().ok()
        }
        _ => None,
    }
}

/// A list or a tuple; `None` for a value that is `None`.
#[allow(dead_code)] // 5b-T26
pub(crate) fn list<'n>(node: &'n Node, key: &'static str) -> Option<&'n [String]> {
    match node.get(key) {
        Some(AttrValue::List(items)) => Some(items),
        _ => None,
    }
}

/// The value as `starttag` prints a keyword argument: `str(value)`, the
/// items of a list joined with a space.
pub(crate) fn py_str(value: &AttrValue) -> Cow<'_, str> {
    match value {
        AttrValue::Int(value) => value.to_string().into(),
        AttrValue::Str(value) => value.into(),
        AttrValue::List(items) => items.join(" ").into(),
    }
}

/// `image['candidates']`, in the dict's order: the URI of each MIME type,
/// `*` or `?`. `None` when there is none, or when the text is no such dict.
#[allow(dead_code)] // 5b-T25a
pub(crate) fn candidates(node: &Node) -> Option<Vec<(String, String)>> {
    let mut rest = text(node, "candidates")?.strip_prefix('{')?;
    let mut items = Vec::new();
    if rest == "}" {
        return Some(items);
    }
    loop {
        let (mime, after) = parse_py_str(rest)?;
        let (uri, after) = parse_py_str(after.strip_prefix(": ")?)?;
        items.push((mime, uri));
        if after == "}" {
            return Some(items);
        }
        rest = after.strip_prefix(", ")?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctree::{kinds, Span};

    /// A node with `key` set to `value`, or without the attribute.
    fn node(key: &'static str, value: Option<AttrValue>) -> Node {
        let mut node = Node::elem(kinds::PARAGRAPH, Span::ZERO);
        if let Some(value) = value {
            node.set(key, value);
        }
        node
    }

    fn int_value(value: i64) -> Option<AttrValue> {
        Some(AttrValue::Int(value))
    }

    fn str_value(value: &str) -> Option<AttrValue> {
        Some(AttrValue::Str(value.to_string()))
    }

    fn list_value(items: &[&str]) -> Option<AttrValue> {
        let items = items.iter().map(|item| item.to_string());
        Some(AttrValue::List(items.collect()))
    }

    // oracle: `S5b/plan5b2/probes/p02_attrs.out`; the values of
    // `candidates` are the `repr` of its section 3.
    #[test]
    fn decoder_rows() {
        for (value, expected) in [
            (None, false),
            (int_value(0), false),
            (str_value(""), false),
            (list_value(&[]), false),
            (int_value(1), true),
            (str_value("open"), true),
        ] {
            assert_eq!(
                flag(&node("internal", value.clone()), "internal"),
                expected,
                "{value:?}"
            );
        }

        for (value, expected) in [
            (str_value(""), Some("")),
            (str_value("True"), Some("True")),
            (int_value(3), None),
            (None, None),
        ] {
            assert_eq!(text(&node("refuri", value), "refuri"), expected);
        }

        for (value, expected) in [
            (str_value("True"), None),
            (str_value("1"), Some("1")),
            (None, None),
        ] {
            assert_eq!(optional_text(&node("number", value), "number"), expected);
        }

        for (value, expected) in [
            (str_value("True"), true),
            (int_value(8), false),
            (None, false),
        ] {
            assert_eq!(is_none(&node("line", value), "line"), expected);
        }

        for (value, expected) in [
            (int_value(3), Some(3)),
            (str_value("17"), Some(17)),
            (str_value("99999999999999999999"), None),
            (str_value("True"), None),
            (None, None),
        ] {
            assert_eq!(int(&node("start", value), "start"), expected);
        }

        for (value, expected) in [
            (
                list_value(&["1", "2"]),
                Some(["1", "2"].map(String::from).to_vec()),
            ),
            (list_value(&[]), Some(Vec::new())),
            (str_value("True"), None),
        ] {
            let node = node("secnumber", value);
            assert_eq!(list(&node, "secnumber"), expected.as_deref());
        }

        for (value, expected) in [
            (int_value(-2), "-2"),
            (str_value("a b"), "a b"),
            (list_value(&["1", "2"]), "1 2"),
        ] {
            assert_eq!(py_str(&value.unwrap()), expected);
        }

        type Pairs = &'static [(&'static str, &'static str)];
        let rows: [(_, Option<Pairs>); 12] = [
            (str_value("{'*': 'pic.png'}"), Some(&[("*", "pic.png")])),
            (
                str_value("{'?': 'https://example.org/a.png'}"),
                Some(&[("?", "https://example.org/a.png")]),
            ),
            (
                str_value("{'image/png': 'a b.png', 'image/svg+xml': 'sub/a.svg'}"),
                Some(&[("image/png", "a b.png"), ("image/svg+xml", "sub/a.svg")]),
            ),
            (str_value("{'*': \"it's.png\"}"), Some(&[("*", "it's.png")])),
            (
                str_value("{'*': 'say \"hi\".png'}"),
                Some(&[("*", "say \"hi\".png")]),
            ),
            (
                str_value("{'*': 'both\\'\".png'}"),
                Some(&[("*", "both'\".png")]),
            ),
            (
                str_value("{'*': 'back\\\\slash.png'}"),
                Some(&[("*", "back\\slash.png")]),
            ),
            (
                str_value("{'*': 'é\\xa0\\x7f\\n.png'}"),
                Some(&[("*", "é\u{a0}\u{7f}\n.png")]),
            ),
            (str_value("{}"), Some(&[])),
            (None, None),
            (str_value("{'*': }"), None),
            (int_value(1), None),
        ];
        for (value, expected) in rows {
            let expected = expected.map(|items| {
                let items = items.iter();
                items
                    .map(|(mime, uri)| (mime.to_string(), uri.to_string()))
                    .collect::<Vec<_>>()
            });
            let node = node("candidates", value.clone());
            assert_eq!(candidates(&node), expected, "{value:?}");
        }
    }
}
