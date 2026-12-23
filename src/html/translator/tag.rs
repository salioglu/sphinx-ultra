//! docutils' `starttag` and `emptytag`
//! (`SP/docutils/writers/_html_base.py:550-618`).

use std::borrow::Cow;
use std::collections::BTreeMap;

use super::escape::attval;
use super::kinds::is_sequential;
use crate::doctree::{kinds, Node};
use crate::utils::{py_isspace, py_split};

/// The classes of a `table` that tell the writer about its columns.
const INTERNAL_TABLE_CLASSES: [&str; 3] = ["colwidths-auto", "colwidths-given", "colwidths-grid"];

/// The keyword arguments of docutils' `starttag`.
#[derive(Debug, Clone, Default)]
pub(crate) struct Atts<'a> {
    classes: Vec<&'a str>,
    class: &'a str,
    others: Vec<(&'a str, Cow<'a, str>)>,
}

impl<'a> Atts<'a> {
    pub(crate) fn new() -> Atts<'a> {
        Atts::default()
    }

    /// `classes=[…]`: the first of the class list, as given: a repeated class
    /// and one that starts with `language-` stay.
    #[allow(dead_code)] // 5b-T20
    pub(crate) fn classes(mut self, classes: &[&'a str]) -> Atts<'a> {
        self.classes = classes.to_vec();
        self
    }

    /// `CLASS='…'` or `class='…'`: its words follow the node's classes.
    pub(crate) fn class(mut self, class: &'a str) -> Atts<'a> {
        self.class = class;
        self
    }

    /// Any other keyword but `id`, which docutils refuses. An integer is
    /// given as its decimal text.
    pub(crate) fn attr(mut self, name: &'a str, value: impl Into<Cow<'a, str>>) -> Atts<'a> {
        self.others.push((name, value.into()));
        self
    }
}

/// `starttag(node, tagname, suffix, **atts)`. `suffix` has no default here;
/// docutils' is a newline.
pub(crate) fn starttag(
    node: &Node,
    tagname: &str,
    suffix: &str,
    atts: Atts<'_>,
    in_mailto: bool,
) -> String {
    tag(node, tagname, suffix, atts, in_mailto, false)
}

/// `emptytag(node, tagname, suffix, **atts)`: a tag that ends in ` />`.
pub(crate) fn emptytag(
    node: &Node,
    tagname: &str,
    suffix: &str,
    atts: Atts<'_>,
    in_mailto: bool,
) -> String {
    tag(node, tagname, suffix, atts, in_mailto, true)
}

fn tag(
    node: &Node,
    tagname: &str,
    suffix: &str,
    atts: Atts<'_>,
    in_mailto: bool,
    empty: bool,
) -> String {
    // Sorted by name, as Python sorts a `str`: by code point, which is the
    // order of the UTF-8 bytes.
    let mut attributes: BTreeMap<String, Cow<'_, str>> = atts
        .others
        .into_iter()
        .map(|(name, value)| (name.to_lowercase(), value))
        .collect();

    let mut classes = atts.classes;
    let mut language = None;
    let node_classes = node.attrs.classes.iter().map(String::as_str);
    for class in node_classes.chain(py_split(atts.class)) {
        if let Some(name) = class.strip_prefix("language-") {
            language.get_or_insert(name);
        } else if !class.chars().all(py_isspace) && !classes.contains(&class) {
            classes.push(class);
        }
    }
    if let Some(language) = language {
        attributes.insert("lang".to_string(), language.into());
    }
    if node.kind == kinds::TABLE {
        classes.retain(|class| !INTERNAL_TABLE_CLASSES.contains(class));
    }
    if !classes.is_empty() {
        attributes.insert("class".to_string(), classes.join(" ").into());
    }

    let mut out = String::new();
    // An element holds one id: the others are spans before the tag where
    // the content model has no place for them inside.
    let mut inner_ids: &[String] = &[];
    if let Some((id, further)) = node.attrs.ids.split_first() {
        attributes.insert("id".to_string(), id.into());
        if empty || is_sequential(node.kind) || matches!(node.kind, "docinfo" | kinds::TABLE) {
            push_id_spans(&mut out, further);
        } else {
            inner_ids = further;
        }
    }

    out.push('<');
    out.push_str(&tagname.to_lowercase());
    for (name, value) in &attributes {
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        out.push_str(&attval(value, in_mailto));
        out.push('"');
    }
    out.push_str(if empty { " />" } else { ">" });
    out.push_str(suffix);
    push_id_spans(&mut out, inner_ids);
    out
}

/// docutils does not encode these ids.
fn push_id_spans(out: &mut String, ids: &[String]) {
    for id in ids {
        out.push_str("<span id=\"");
        out.push_str(id);
        out.push_str("\"></span>");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctree::Span;

    fn node(kind: &'static str, ids: &[&str], classes: &[&str]) -> Node {
        let mut node = Node::elem(kind, Span::ZERO);
        node.attrs.ids = ids.iter().map(|id| id.to_string()).collect();
        node.attrs.classes = classes.iter().map(|class| class.to_string()).collect();
        node
    }

    fn p(ids: &[&str], classes: &[&str]) -> Node {
        node(kinds::PARAGRAPH, ids, classes)
    }

    // oracle: `S5b/plan5b2/probes/p02_starttag.out`, section 1, whose rows 20
    // are rows 20 and 21 here.
    #[test]
    fn starttag_rows() {
        let new = Atts::new;
        let start = |node: &Node, name: &str, suffix: &str, atts: Atts<'_>| {
            starttag(node, name, suffix, atts, false)
        };
        let empty = |node: &Node, name: &str, suffix: &str, atts: Atts<'_>| {
            emptytag(node, name, suffix, atts, false)
        };
        let plain = p(&[], &[]);
        let rows = [
            (1, start(&plain, "p", "", new()), "<p>"),
            (
                2,
                start(
                    &p(&[], &["b", "a", "b", "language-python", "language-c", " "]),
                    "p",
                    "",
                    new(),
                ),
                "<p class=\"b a\" lang=\"python\">",
            ),
            (
                3,
                start(
                    &p(&[], &["x"]),
                    "div",
                    "\n",
                    new().classes(&["k1", "k1"]).class("C1 x C2"),
                ),
                "<div class=\"k1 k1 x C1 C2\">\n",
            ),
            (
                4,
                start(&p(&["a", "b", "c"], &[]), "p", "", new()),
                "<p id=\"a\"><span id=\"b\"></span><span id=\"c\"></span>",
            ),
            (
                5,
                start(&p(&["a", "b"], &[]), "div", "\n", new()),
                "<div id=\"a\">\n<span id=\"b\"></span>",
            ),
            (
                6,
                start(
                    &node(kinds::BULLET_LIST, &["a", "b"], &[]),
                    "ul",
                    "\n",
                    new(),
                ),
                "<span id=\"b\"></span><ul id=\"a\">\n",
            ),
            (
                7,
                start(
                    &node(kinds::TABLE, &["a", "b"], &["colwidths-given", "x"]),
                    "table",
                    "\n",
                    new().classes(&["colwidths-auto"]),
                ),
                "<span id=\"b\"></span><table class=\"x\" id=\"a\">\n",
            ),
            (
                8,
                empty(
                    &node(kinds::IMAGE, &["a", "b"], &[]),
                    "img",
                    "\n",
                    new().attr("src", "x.png").attr("alt", "A"),
                ),
                "<span id=\"b\"></span><img alt=\"A\" id=\"a\" src=\"x.png\" />\n",
            ),
            (
                9,
                start(
                    &plain,
                    "a",
                    "",
                    new().attr("href", "a\nb\tc\"<>&@'").attr("title", "x"),
                ),
                "<a href=\"a b c&quot;&lt;&gt;&amp;&#64;'\" title=\"x\">",
            ),
            (
                10,
                start(
                    &plain,
                    "TD",
                    "",
                    new().attr("ROWSPAN", "2").attr("Data", "a b"),
                ),
                "<td data=\"a b\" rowspan=\"2\">",
            ),
            (
                11,
                start(
                    &plain,
                    "x",
                    "",
                    new()
                        .attr("z", "1")
                        .attr("a", "2")
                        .attr("aria_level", "3")
                        .attr("aria-level", "7")
                        .attr("xml:lang", "fr"),
                ),
                "<x a=\"2\" aria-level=\"7\" aria_level=\"3\" xml:lang=\"fr\" z=\"1\">",
            ),
            (
                12,
                starttag(
                    &plain,
                    "a",
                    "",
                    new()
                        .attr("href", "mailto:a.b%40c.org")
                        .attr("title", "x.y"),
                    true,
                ),
                "<a href=\"mailto:a&#46;b&#37;&#52;&#48;c&#46;org\" title=\"x&#46;y\">",
            ),
            (
                13,
                empty(
                    &node(kinds::TRANSITION, &[], &[]),
                    "hr",
                    "\n",
                    new().class("docutils"),
                ),
                "<hr class=\"docutils\" />\n",
            ),
            (
                14,
                empty(
                    &node(kinds::IMAGE, &[], &[]),
                    "img",
                    "",
                    new().attr("src", "a b.png").attr("alt", ""),
                ),
                "<img alt=\"\" src=\"a b.png\" />",
            ),
            (
                15,
                start(&p(&["a\"<b", "c&d"], &[]), "p", "", new()),
                "<p id=\"a&quot;&lt;b\"><span id=\"c&d\"></span>",
            ),
            (
                16,
                start(
                    &p(&[], &["docutils"]),
                    "hr",
                    "",
                    new().class("docutils docutils"),
                ),
                "<hr class=\"docutils\">",
            ),
            (
                17,
                start(&plain, "p", "", new().class("language-fr x")),
                "<p class=\"x\" lang=\"fr\">",
            ),
            (
                18,
                start(&plain, "p", "", new().classes(&["language-fr"])),
                "<p class=\"language-fr\">",
            ),
            (
                19,
                start(
                    &plain,
                    "a",
                    "",
                    new().attr("download", "").attr("start", "3"),
                ),
                "<a download=\"\" start=\"3\">",
            ),
        ];
        for (row, tag, expected) in rows {
            assert_eq!(tag, expected, "row {row}");
        }
        for (row, kinds, expected) in [
            (
                20,
                [
                    "enumerated_list",
                    "definition_list",
                    "field_list",
                    "option_list",
                ],
                "<span id=\"b\"></span><x id=\"a\">\n",
            ),
            (
                21,
                ["section", "block_quote", "figure", "line_block"],
                "<x id=\"a\">\n<span id=\"b\"></span>",
            ),
        ] {
            for kind in kinds {
                let tag = start(&node(kind, &["a", "b"], &[]), "x", "\n", new());
                assert_eq!(tag, expected, "row {row}, {kind}");
            }
        }
    }
}
