//! Lists of every kind, line blocks and block quotes.
//!
//! `B` is `SP/docutils/writers/_html_base.py`, `SX`
//! `SP/sphinx/writers/html5.py`.

use super::inline::has_class;
use super::tag::Atts;
use super::{attrs, kinds, Close, Translator};
use crate::doctree::kinds as node_kinds;
use crate::doctree::Node;
use crate::pyformat;
use crate::rst::SphinxCrash;

/// What the visitors of this file keep on the translator.
#[derive(Debug)]
pub(crate) struct State {
    /// `compact_simple` (`B:367`): the bullet list around the node is
    /// compact, so one inside it does not say so again. Only bullet lists
    /// read and set it.
    compact_simple: bool,
    /// `_fieldlist_row_indices` (`SX:65`): the fields seen so far of each
    /// field list that is open.
    field_rows: Vec<usize>,
}

impl Default for State {
    fn default() -> State {
        State {
            compact_simple: false,
            field_rows: vec![0],
        }
    }
}

fn next_is(tr: &Translator<'_>, kind: &str) -> bool {
    tr.next_sibling().is_some_and(|next| next.kind == kind)
}

/// `B:737-754`, of the list being visited. A field list and a definition
/// list have no setting of their own that Sphinx turns off.
fn is_compactable(tr: &Translator<'_>, node: &Node) -> bool {
    if has_class(node, "compact") {
        return true;
    }
    if has_class(node, "open") {
        return false;
    }
    let by_setting = matches!(
        node.kind,
        node_kinds::ENUMERATED_LIST | node_kinds::BULLET_LIST
    );
    if by_setting && !tr.settings.compact_lists {
        return false;
    }
    tr.parent()
        .is_some_and(|parent| has_class(parent, "contents"))
        || is_simple(node)
}

/// Whether docutils' `SimpleListChecker` (`B:1820-1895`) walks `node` to its
/// end: an item holds a paragraph, a simple list, or a paragraph and a simple
/// list.
fn is_simple(node: &Node) -> bool {
    match node.kind {
        node_kinds::BULLET_LIST
        | node_kinds::ENUMERATED_LIST
        | node_kinds::DEFINITION_LIST
        | node_kinds::DEFINITION_LIST_ITEM
        | node_kinds::CLASSIFIER
        | node_kinds::FIELD_LIST
        | node_kinds::FIELD => node.children.iter().all(is_simple),
        node_kinds::LIST_ITEM | node_kinds::DEFINITION | node_kinds::FIELD_BODY => {
            holds_one_block(node) && node.children.iter().all(is_simple)
        }
        node_kinds::TEXT
        | node_kinds::PARAGRAPH
        | node_kinds::TERM
        | node_kinds::FIELD_NAME
        | node_kinds::COMMENT
        | "substitution_definition"
        | node_kinds::TARGET => true,
        _ => false,
    }
}

/// `visit_list_item` of the checker (`B:1837-1848`): an item's children, less
/// the invisible ones and a list that ends an item begun by a paragraph, are
/// one at most.
fn holds_one_block(item: &Node) -> bool {
    let mut visible = item
        .children
        .iter()
        .map(|child| child.kind)
        .filter(|kind| !kinds::is_invisible(kind));
    let Some(first) = visible.next() else {
        return true;
    };
    let ends_in_a_list = |last| {
        matches!(
            last,
            node_kinds::BULLET_LIST | node_kinds::ENUMERATED_LIST | node_kinds::FIELD_LIST
        )
    };
    match (visible.next(), visible.next()) {
        (None, _) => true,
        (Some(last), None) => first == node_kinds::PARAGRAPH && ends_in_a_list(last),
        (Some(_), Some(_)) => false,
    }
}

/// A kind whose visit and depart halves print nothing.
pub(crate) fn visit_transparent<'t>(
    _tr: &mut Translator<'t>,
    _node: &'t Node,
) -> Result<Close, SphinxCrash> {
    Ok(Close::None)
}

/// `SX:469-473`, `B:756-764`.
pub(crate) fn visit_bullet_list<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    if matches!(node.children.as_slice(), [child] if child.kind == node_kinds::TOCTREE) {
        return Ok(Close::Skip);
    }
    let around = tr.lists.compact_simple;
    let compact = is_compactable(tr, node);
    tr.lists.compact_simple = compact;
    let class = if compact && !around { "simple" } else { "" };
    tr.starttag(node, "ul", "\n", Atts::new().class(class));
    Ok(Close::BulletList {
        compact_simple: around,
    })
}

/// `B:766-768`: `compact_simple` is the flag as it was before the list.
pub(crate) fn depart_bullet_list(tr: &mut Translator<'_>, compact_simple: bool) {
    tr.lists.compact_simple = compact_simple;
    tr.body.push_str("</ul>\n");
}

/// `B:1014-1025`.
pub(crate) fn visit_enumerated_list<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let mut classes = Vec::new();
    classes.extend(attrs::text(node, "enumtype"));
    if is_compactable(tr, node) {
        classes.push("simple");
    }
    let mut atts = Atts::new().classes(&classes);
    if let Some(value) = node.get("start") {
        atts = match attrs::int(node, "start") {
            Some(start) => atts.attr("start", start.to_string()),
            None => atts.attr("start", attrs::py_str(value)),
        };
    }
    tr.starttag(node, "ol", "\n", atts);
    Ok(Close::Tag("</ol>\n"))
}

/// `B:1272-1276`.
pub(crate) fn visit_list_item<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "li", "", Atts::new());
    Ok(Close::Tag("</li>\n"))
}

/// `B:889-900`.
pub(crate) fn visit_definition_list<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    if has_class(node, "details") {
        tr.starttag(node, "div", "\n", Atts::new());
        return Ok(Close::Tag("</div>\n"));
    }
    let classes: &[&str] = if is_compactable(tr, node) {
        &["simple"]
    } else {
        &[]
    };
    tr.starttag(node, "dl", "\n", Atts::new().classes(classes));
    Ok(Close::Tag("</dl>\n"))
}

/// `B:902-912`. Sphinx's terms and definitions do not know the `details`
/// form, so they keep their `dt` and `dd` inside it.
pub(crate) fn visit_definition_list_item<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let Some(list) = tr.parent().filter(|list| has_class(list, "details")) else {
        return Ok(Close::None);
    };
    let mut atts = Atts::new();
    if has_class(list, "open") {
        atts = atts.attr("open", "open");
    }
    tr.starttag(node, "details", "\n", atts);
    Ok(Close::Tag("</details>\n"))
}

/// `SX:498-513`: a classifier after the term closes the `dt`. Sphinx encodes
/// neither the id nor the icon of the permalink of a glossary's term
/// (`SX:461-466`).
pub(crate) fn visit_term<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "dt", "", Atts::new());
    if next_is(tr, node_kinds::CLASSIFIER) {
        return Ok(Close::None);
    }
    let config = tr.cx.config;
    let in_glossary = tr.ancestor(3).is_some_and(|node| node.kind == "glossary");
    let id = node.attrs.ids.first();
    let Some(id) = id.filter(|_| in_glossary && config.html_permalinks) else {
        return Ok(Close::Tag("</dt>"));
    };
    let icon = &config.html_permalinks_icon;
    Ok(Close::Text(format!(
        "<a class=\"headerlink\" href=\"#{id}\" title=\"Link to this term\">{icon}</a></dt>"
    )))
}

/// `SX:485-495`: the last classifier closes the `dt` of its term.
pub(crate) fn visit_classifier<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "span", "", Atts::new().class("classifier"));
    Ok(Close::Tag(if next_is(tr, node_kinds::CLASSIFIER) {
        "</span>"
    } else {
        "</span></dt>"
    }))
}

/// `SX:476-482`.
pub(crate) fn visit_definition<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "dd", "", Atts::new());
    Ok(Close::Tag("</dd>\n"))
}

/// `SX:979-981`, `B:1027-1044`. The first class `field-indent-…` becomes a
/// style when its rest is a length; when it is none, it stays a class and no
/// other is tried.
pub(crate) fn visit_field_list<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.lists.field_rows.push(0);
    let class = if is_compactable(tr, node) {
        "field-list simple"
    } else {
        "field-list"
    };
    let atts = Atts::new().class(class);
    let classes = &node.attrs.classes;
    let indent = classes.iter().enumerate().find_map(|(at, class)| {
        let value = class.strip_prefix("field-indent-")?;
        Some((at, field_indent(value)))
    });
    if let Some((at, Some(indent))) = indent {
        let mut shadow = Node::elem(node_kinds::FIELD_LIST, node.span);
        shadow.attrs.ids.clone_from(&node.attrs.ids);
        shadow.attrs.classes.clone_from(classes);
        shadow.attrs.classes.remove(at);
        let atts = atts.attr("style", format!("--field-indent: {indent};"));
        tr.starttag(&shadow, "dl", "\n", atts);
    } else {
        tr.starttag(node, "dl", "\n", atts);
    }
    Ok(Close::FieldList)
}

/// `SX:983-985`, `B:1046-1047`.
pub(crate) fn depart_field_list(tr: &mut Translator<'_>) {
    tr.lists.field_rows.pop();
    tr.body.push_str("</dl>\n");
}

/// docutils' `length_or_percentage_or_unitless(value, 'px')`
/// (`SP/docutils/parsers/rst/directives/__init__.py:285-303`), `None` for its
/// `ValueError`.
fn field_indent(value: &str) -> Option<String> {
    const UNITS: [&str; 16] = [
        "em", "ex", "ch", "rem", "vw", "vh", "vmin", "vmax", "cm", "mm", "Q", "in", "pt", "pc",
        "px", "%",
    ];
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    let rest = unsigned.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    let number = &value[..value.len() - rest.len()];
    let (negative, number) = match pyformat::int(number) {
        Ok(int) => int,
        Err(_) => {
            let number = pyformat::float(number).ok()?;
            (number < 0.0, pyformat::float_repr(number))
        }
    };
    let unit = match rest.trim_start_matches(' ') {
        "" => "px",
        unit => UNITS.into_iter().find(|known| *known == unit)?,
    };
    (!negative).then(|| format!("{number}{unit}"))
}

/// `SX:987-992`: Sphinx gives the class of the row to the field, which prints
/// nothing itself; [`field_part`] adds it.
pub(crate) fn visit_field<'t>(
    tr: &mut Translator<'t>,
    _node: &'t Node,
) -> Result<Close, SphinxCrash> {
    if let Some(row) = tr.lists.field_rows.last_mut() {
        *row += 1;
    }
    Ok(Close::None)
}

/// The start tag of a field's name or body, which has the classes of the
/// field (`B:1060-1069`).
fn field_part(tr: &mut Translator<'_>, node: &Node, tagname: &str) {
    let mut classes: Vec<&str> = Vec::new();
    if let Some(parent) = tr.parent() {
        classes.extend(parent.attrs.classes.iter().map(String::as_str));
        if parent.kind == node_kinds::FIELD {
            let row = tr.lists.field_rows.last().copied().unwrap_or_default();
            classes.push(if row % 2 == 0 {
                "field-even"
            } else {
                "field-odd"
            });
        }
    }
    tr.starttag(node, tagname, "", Atts::new().classes(&classes));
}

/// `B:1060-1065`.
pub(crate) fn visit_field_name<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    field_part(tr, node, "dt");
    Ok(Close::Tag("<span class=\"colon\">:</span></dt>\n"))
}

/// `B:1067-1074`.
pub(crate) fn visit_field_body<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    field_part(tr, node, "dd");
    if node.children.is_empty() {
        tr.body.push_str("<p></p>");
    }
    Ok(Close::Tag("</dd>\n"))
}

/// `B:1442-1447`.
pub(crate) fn visit_option_list<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "dl", "\n", Atts::new().class("option-list"));
    Ok(Close::Tag("</dl>\n"))
}

/// `B:1435-1440`.
pub(crate) fn visit_option_group<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "dt", "", Atts::new());
    tr.body.push_str("<kbd>");
    Ok(Close::Tag("</kbd></dt>\n"))
}

/// `B:1419-1426`.
pub(crate) fn visit_option<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "span", "", Atts::new().class("option"));
    Ok(Close::Tag(if next_is(tr, node_kinds::OPTION) {
        "</span>, "
    } else {
        "</span>"
    }))
}

/// `B:1428-1433`. docutils does not encode the delimiter.
pub(crate) fn visit_option_argument<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.body
        .push_str(attrs::text(node, "delimiter").unwrap_or(" "));
    tr.starttag(node, "var", "", Atts::new());
    Ok(Close::Tag("</var>"))
}

/// `B:914-918`.
pub(crate) fn visit_description<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "dd", "", Atts::new());
    Ok(Close::Tag("</dd>\n"))
}

/// `B:1266-1270`.
pub(crate) fn visit_line_block<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "div", "\n", Atts::new().class("line-block"));
    Ok(Close::Tag("</div>\n"))
}

/// `B:1258-1264`.
pub(crate) fn visit_line<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "div", "", Atts::new().class("line"));
    if node.children.is_empty() {
        tr.body.push_str("<br />");
    }
    Ok(Close::Tag("</div>\n"))
}

/// `SX:669-673`.
pub(crate) fn visit_block_quote<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "blockquote", "\n", Atts::new());
    tr.body.push_str("<div>");
    Ok(Close::Tag("</div></blockquote>\n"))
}

/// `B:687-694`: the dash of the setting `attribution = 'dash'` belongs to the
/// start tag, so the spans of further ids follow it.
pub(crate) fn visit_attribution<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "p", "\u{2014}", Atts::new().class("attribution"));
    Ok(Close::Tag("</p>\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctree::{AttrValue, Span};
    use crate::html::translator::golden::{mismatches, translate_source, translate_tree};

    // oracle: `S5b/plan5b2/probes/p05_census.out`, section A: the built
    // snippet cases whose resolved tree holds only the kinds of `core.rs`,
    // `inline.rs` and this file, at least one of this file.
    #[rustfmt::skip]
    const LIST_CASES: [&str; 221] = [
        "core/docutils_snippets/docutils-0007", "core/docutils_snippets/docutils-0035",
        "core/docutils_snippets/docutils-0036", "core/docutils_snippets/docutils-0037",
        "core/docutils_snippets/docutils-0038", "core/docutils_snippets/docutils-0039",
        "core/docutils_snippets/docutils-0040", "core/docutils_snippets/docutils-0041",
        "core/docutils_snippets/docutils-0042", "core/docutils_snippets/docutils-0043",
        "core/docutils_snippets/docutils-0044", "core/docutils_snippets/docutils-0045",
        "core/docutils_snippets/docutils-0046", "core/docutils_snippets/docutils-0047",
        "core/docutils_snippets/docutils-0048", "core/docutils_snippets/docutils-0049",
        "core/docutils_snippets/docutils-0050", "core/docutils_snippets/docutils-0051",
        "core/docutils_snippets/docutils-0052", "core/docutils_snippets/docutils-0053",
        "core/docutils_snippets/docutils-0054", "core/docutils_snippets/docutils-0055",
        "core/docutils_snippets/docutils-0056", "core/docutils_snippets/docutils-0057",
        "core/docutils_snippets/docutils-0058", "core/docutils_snippets/docutils-0060",
        "core/docutils_snippets/docutils-0064", "core/docutils_snippets/docutils-0065",
        "core/docutils_snippets/docutils-0066", "core/docutils_snippets/docutils-0067",
        "core/docutils_snippets/docutils-0068", "core/docutils_snippets/docutils-0069",
        "core/docutils_snippets/docutils-0070", "core/docutils_snippets/docutils-0071",
        "core/docutils_snippets/docutils-0072", "core/docutils_snippets/docutils-0073",
        "core/docutils_snippets/docutils-0074", "core/docutils_snippets/docutils-0075",
        "core/docutils_snippets/docutils-0076", "core/docutils_snippets/docutils-0077",
        "core/docutils_snippets/docutils-0078", "core/docutils_snippets/docutils-0079",
        "core/docutils_snippets/docutils-0080", "core/docutils_snippets/docutils-0081",
        "core/docutils_snippets/docutils-0082", "core/docutils_snippets/docutils-0083",
        "core/docutils_snippets/docutils-0084", "core/docutils_snippets/docutils-0085",
        "core/docutils_snippets/docutils-0086", "core/docutils_snippets/docutils-0098",
        "core/docutils_snippets/docutils-0103", "core/docutils_snippets/docutils-0104",
        "core/docutils_snippets/docutils-0105", "core/docutils_snippets/docutils-0106",
        "core/docutils_snippets/docutils-0107", "core/docutils_snippets/docutils-0109",
        "core/docutils_snippets/docutils-0132", "core/docutils_snippets/docutils-0133",
        "core/docutils_snippets/docutils-0134", "core/docutils_snippets/docutils-0135",
        "core/docutils_snippets/docutils-0136", "core/docutils_snippets/docutils-0137",
        "core/docutils_snippets/docutils-0138", "core/docutils_snippets/docutils-0139",
        "core/docutils_snippets/docutils-0140", "core/docutils_snippets/docutils-0141",
        "core/docutils_snippets/docutils-0143", "core/docutils_snippets/docutils-0146",
        "core/docutils_snippets/docutils-0148", "core/docutils_snippets/docutils-0151",
        "core/docutils_snippets/docutils-0153", "core/docutils_snippets/docutils-0162",
        "core/docutils_snippets/docutils-0163", "core/docutils_snippets/docutils-0164",
        "core/docutils_snippets/docutils-0169", "core/docutils_snippets/docutils-0170",
        "core/docutils_snippets/docutils-0171", "core/docutils_snippets/docutils-0199",
        "core/docutils_snippets/docutils-0200", "core/docutils_snippets/docutils-0201",
        "core/docutils_snippets/docutils-0205", "core/docutils_snippets/docutils-0206",
        "core/docutils_snippets/docutils-0207", "core/docutils_snippets/docutils-0208",
        "core/docutils_snippets/docutils-0209", "core/docutils_snippets/docutils-0210",
        "core/docutils_snippets/docutils-0278", "core/docutils_snippets/docutils-0296",
        "core/docutils_snippets/docutils-0313", "core/docutils_snippets/docutils-0314",
        "core/docutils_snippets/docutils-0315", "core/docutils_snippets/docutils-0316",
        "core/docutils_snippets/docutils-0322", "core/docutils_snippets/docutils-0323",
        "core/docutils_snippets/docutils-0324", "core/docutils_snippets/docutils-0363",
        "core/docutils_snippets/docutils-0365", "core/docutils_snippets/docutils-0367",
        "core/docutils_snippets/docutils-0371", "core/docutils_snippets/docutils-0373",
        "core/docutils_snippets/docutils-0460", "core/docutils_snippets/docutils-0474",
        "core/docutils_snippets/docutils-0475", "core/docutils_snippets/docutils-0476",
        "core/docutils_snippets/docutils-0478", "core/docutils_snippets/docutils-0479",
        "core/docutils_snippets/docutils-0524", "core/docutils_snippets/docutils-0525",
        "core/docutils_snippets/docutils-0526", "core/docutils_snippets/docutils-0618",
        "core/docutils_snippets/docutils-0619", "core/docutils_snippets/docutils-0620",
        "core/docutils_snippets/docutils-0621", "core/docutils_snippets/docutils-0622",
        "core/docutils_snippets/docutils-0630", "core/docutils_snippets/docutils-0631",
        "core/docutils_snippets/docutils-0634", "core/docutils_snippets/docutils-0635",
        "core/docutils_snippets/docutils-0636", "core/docutils_snippets/docutils-0637",
        "core/docutils_snippets/docutils-0652", "core/docutils_snippets/docutils-0655",
        "core/docutils_snippets/docutils-0658", "core/docutils_snippets/docutils-0664",
        "core/docutils_snippets/docutils-0665", "core/docutils_snippets/docutils-0710",
        "core/docutils_snippets/docutils-0711", "core/docutils_snippets/docutils-0721",
        "core/docutils_snippets/docutils-0722", "core/docutils_snippets/docutils-0723",
        "core/docutils_snippets/docutils-0724", "core/docutils_snippets/docutils-0727",
        "core/docutils_snippets/docutils-0728", "core/docutils_snippets/docutils-0732",
        "core/docutils_snippets/docutils-0733", "core/docutils_snippets/docutils-0742",
        "core/docutils_snippets/docutils-0811", "core/docutils_snippets/docutils-0812",
        "core/docutils_snippets/docutils-0813", "core/docutils_snippets/docutils-0814",
        "core/docutils_snippets/docutils-0816", "core/docutils_snippets/docutils-0817",
        "core/docutils_snippets/docutils-0818", "core/docutils_snippets/docutils-0819",
        "core/docutils_snippets/docutils-0820", "core/docutils_snippets/docutils-0821",
        "core/docutils_snippets/docutils-0822", "core/sphinx_read_snippets/sphinx_read-0018",
        "core/sphinx_read_snippets/sphinx_read-0019", "core/sphinx_read_snippets/sphinx_read-0020",
        "core/sphinx_read_snippets/sphinx_read-0021", "core/sphinx_read_snippets/sphinx_read-0022",
        "core/sphinx_read_snippets/sphinx_read-0023", "core/sphinx_read_snippets/sphinx_read-0024",
        "core/sphinx_read_snippets/sphinx_read-0025", "core/sphinx_read_snippets/sphinx_read-0026",
        "core/sphinx_read_snippets/sphinx_read-0027", "core/sphinx_read_snippets/sphinx_read-0028",
        "core/sphinx_read_snippets/sphinx_read-0029", "core/sphinx_read_snippets/sphinx_read-0030",
        "core/sphinx_read_snippets/sphinx_read-0031", "core/sphinx_read_snippets/sphinx_read-0032",
        "core/sphinx_read_snippets/sphinx_read-0033", "core/sphinx_read_snippets/sphinx_read-0034",
        "core/sphinx_read_snippets/sphinx_read-0037", "core/sphinx_read_snippets/sphinx_read-0038",
        "core/sphinx_read_snippets/sphinx_read-0039", "core/sphinx_read_snippets/sphinx_read-0040",
        "core/sphinx_read_snippets/sphinx_read-0041", "core/sphinx_read_snippets/sphinx_read-0042",
        "core/sphinx_read_snippets/sphinx_read-0043", "core/sphinx_read_snippets/sphinx_read-0044",
        "core/sphinx_read_snippets/sphinx_read-0045", "core/sphinx_read_snippets/sphinx_read-0046",
        "core/sphinx_read_snippets/sphinx_read-0047", "core/sphinx_read_snippets/sphinx_read-0048",
        "core/sphinx_read_snippets/sphinx_read-0049", "core/sphinx_read_snippets/sphinx_read-0050",
        "core/sphinx_read_snippets/sphinx_read-0051", "core/sphinx_read_snippets/sphinx_read-0052",
        "core/sphinx_read_snippets/sphinx_read-0062", "core/sphinx_read_snippets/sphinx_read-0063",
        "core/sphinx_read_snippets/sphinx_read-0064", "core/sphinx_read_snippets/sphinx_read-0065",
        "core/sphinx_read_snippets/sphinx_read-0067", "core/sphinx_read_snippets/sphinx_read-0093",
        "core/sphinx_read_snippets/sphinx_read-0096", "core/sphinx_read_snippets/sphinx_read-0097",
        "core/sphinx_read_snippets/sphinx_read-0098", "core/sphinx_read_snippets/sphinx_read-0108",
        "core/sphinx_read_snippets/sphinx_read-0139", "core/sphinx_read_snippets/sphinx_read-0140",
        "core/sphinx_read_snippets/sphinx_read-0141", "core/sphinx_read_snippets/sphinx_read-0148",
        "core/sphinx_read_snippets/sphinx_read-0150", "core/sphinx_read_snippets/sphinx_read-0151",
        "core/sphinx_read_snippets/sphinx_read-0195", "core/sphinx_read_snippets/sphinx_read-0209",
        "core/sphinx_read_snippets/sphinx_read-0210", "core/sphinx_read_snippets/sphinx_read-0211",
        "core/sphinx_read_snippets/sphinx_read-0213", "core/sphinx_read_snippets/sphinx_read-0214",
        "core/sphinx_read_snippets/sphinx_read-0510", "core/sphinx_read_snippets/sphinx_read-0588",
        "core/sphinx_read_snippets/sphinx_read-0589", "core/sphinx_read_snippets/sphinx_read-0613",
        "core/sphinx_read_snippets/sphinx_read-0694", "core/sphinx_read_snippets/sphinx_read-0701",
        "core/sphinx_read_snippets/sphinx_read-0704", "core/sphinx_read_snippets/sphinx_read-0705",
        "core/sphinx_read_snippets/sphinx_read-0707", "core/sphinx_read_snippets/sphinx_read-0708",
        "core/sphinx_read_snippets/sphinx_read-0709", "core/sphinx_read_snippets/sphinx_read-0710",
        "core/sphinx_read_snippets/sphinx_read-0713", "core/sphinx_read_snippets/sphinx_read-0717",
        "core/sphinx_read_snippets/sphinx_read-0720", "core/sphinx_read_snippets/sphinx_read-0722",
        "core/sphinx_read_snippets/sphinx_read-0731", "core/sphinx_read_snippets/sphinx_read-0771",
        "core/sphinx_read_snippets/sphinx_read-0791",
    ];

    // oracle: the same file, section A2: the cases that hold an `acks` or a
    // `glossary` besides, which print nothing of their own.
    #[rustfmt::skip]
    const PASS_THROUGH_CASES: [&str; 28] = [
        "core/sphinx_read_snippets/sphinx_read-0671", "core/sphinx_read_snippets/sphinx_read-0675",
        "core/sphinx_read_snippets/sphinx_read-0268", "core/sphinx_read_snippets/sphinx_read-0269",
        "core/sphinx_read_snippets/sphinx_read-0270", "core/sphinx_read_snippets/sphinx_read-0271",
        "core/sphinx_read_snippets/sphinx_read-0272", "core/sphinx_read_snippets/sphinx_read-0273",
        "core/sphinx_read_snippets/sphinx_read-0274", "core/sphinx_read_snippets/sphinx_read-0275",
        "core/sphinx_read_snippets/sphinx_read-0276", "core/sphinx_read_snippets/sphinx_read-0277",
        "core/sphinx_read_snippets/sphinx_read-0278", "core/sphinx_read_snippets/sphinx_read-0279",
        "core/sphinx_read_snippets/sphinx_read-0280", "core/sphinx_read_snippets/sphinx_read-0281",
        "core/sphinx_read_snippets/sphinx_read-0282", "core/sphinx_read_snippets/sphinx_read-0283",
        "core/sphinx_read_snippets/sphinx_read-0284", "core/sphinx_read_snippets/sphinx_read-0285",
        "core/sphinx_read_snippets/sphinx_read-0286", "core/sphinx_read_snippets/sphinx_read-0287",
        "core/sphinx_read_snippets/sphinx_read-0350", "core/sphinx_read_snippets/sphinx_read-0351",
        "core/sphinx_read_snippets/sphinx_read-0352", "core/sphinx_read_snippets/sphinx_read-0353",
        "core/sphinx_read_snippets/sphinx_read-0354", "core/sphinx_read_snippets/sphinx_read-0355",
    ];

    /// The name, the lines added to `conf.py`, the source and the body.
    //
    // oracle: `S5b/plan5b2/probes/p05_lists.out`, section "Rust rows".
    #[rustfmt::skip]
    const LIST_ROWS: &[(&str, &str, &str, &str)] = &[
        ("bullet in enumerated", "",
         "1. one\n\n   - a\n   - b\n\n2. two\n",
         "<ol class=\"arabic simple\">\n<li><p>one</p>\n<ul class=\"simple\">\n<li><p>a</p></li>\n<li><p>b</p></li>\n</ul>\n</li>\n<li><p>two</p></li>\n</ol>\n"),
        ("bullet in enumerated in bullet", "",
         "- top\n\n  1. mid\n\n     - leaf\n",
         "<ul class=\"simple\">\n<li><p>top</p>\n<ol class=\"arabic simple\">\n<li><p>mid</p>\n<ul>\n<li><p>leaf</p></li>\n</ul>\n</li>\n</ol>\n</li>\n</ul>\n"),
        ("enumerated in enumerated", "",
         "1. one\n\n   a. x\n   b. y\n\n2. two\n",
         "<ol class=\"arabic simple\">\n<li><p>one</p>\n<ol class=\"loweralpha simple\">\n<li><p>x</p></li>\n<li><p>y</p></li>\n</ol>\n</li>\n<li><p>two</p></li>\n</ol>\n"),
        ("field list in bullet item", "",
         "- item\n\n  :f: v\n  :g: w\n",
         "<ul class=\"simple\">\n<li><p>item</p>\n<dl class=\"field-list simple\">\n<dt class=\"field-odd\">f<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>v</p>\n</dd>\n<dt class=\"field-even\">g<span class=\"colon\">:</span></dt>\n<dd class=\"field-even\"><p>w</p>\n</dd>\n</dl>\n</li>\n</ul>\n"),
        ("bullet in definition", "",
         "term\n  - a\n  - b\n",
         "<dl class=\"simple\">\n<dt>term</dt><dd><ul class=\"simple\">\n<li><p>a</p></li>\n<li><p>b</p></li>\n</ul>\n</dd>\n</dl>\n"),
        ("definition list in bullet item", "",
         "- item\n\n  term\n    def\n",
         "<ul>\n<li><p>item</p>\n<dl class=\"simple\">\n<dt>term</dt><dd><p>def</p>\n</dd>\n</dl>\n</li>\n</ul>\n"),
        ("simple bullet in a bullet that is not simple", "",
         "- a\n\n  second para\n\n  - x\n  - y\n",
         "<ul>\n<li><p>a</p>\n<p>second para</p>\n<ul class=\"simple\">\n<li><p>x</p></li>\n<li><p>y</p></li>\n</ul>\n</li>\n</ul>\n"),
        ("bullet list in a block quote in a simple-looking item", "",
         "- a\n\n    - q\n",
         "<ul>\n<li><p>a</p>\n<blockquote>\n<div><ul class=\"simple\">\n<li><p>q</p></li>\n</ul>\n</div></blockquote>\n</li>\n</ul>\n"),
        ("compact class on a list that is not simple", "",
         ".. rst-class:: compact\n\n- a\n\n  b\n",
         "<ul class=\"compact simple\">\n<li><p>a</p>\n<p>b</p>\n</li>\n</ul>\n"),
        ("open class on a simple list", "",
         ".. rst-class:: open\n\n- a\n- b\n",
         "<ul class=\"open\">\n<li><p>a</p></li>\n<li><p>b</p></li>\n</ul>\n"),
        ("open class on a simple enumerated list and a definition list", "",
         ".. rst-class:: open\n\n1. a\n2. b\n\n.. rst-class:: open\n\nterm\n  def\n",
         "<ol class=\"arabic open\">\n<li><p>a</p></li>\n<li><p>b</p></li>\n</ol>\n<dl class=\"open\">\n<dt>term</dt><dd><p>def</p>\n</dd>\n</dl>\n"),
        ("compact nested under compact", "",
         ".. rst-class:: compact\n\n- a\n\n  .. rst-class:: compact\n\n  - b\n",
         "<ul class=\"compact simple\">\n<li><p>a</p>\n<ul class=\"compact\">\n<li><p>b</p></li>\n</ul>\n</li>\n</ul>\n"),
        ("item with an index directive", "",
         "- item\n\n  .. index:: single: x\n",
         "<ul>\n<li><p>item</p>\n<span class=\"target\" id=\"index-0\"></span></li>\n</ul>\n"),
        ("item with a label target", "",
         "- item\n\n  .. _lab:\n",
         "<ul class=\"simple\">\n<li><p>item</p>\n<span class=\"target\" id=\"lab\"></span></li>\n</ul>\n"),
        ("item with a comment", "",
         "- item\n\n  .. a comment\n",
         "<ul class=\"simple\">\n<li><p>item</p>\n</li>\n</ul>\n"),
        ("item with a substitution definition", "",
         "- item |s|\n\n  .. |s| replace:: text\n",
         "<ul class=\"simple\">\n<li><p>item text</p>\n</li>\n</ul>\n"),
        ("empty items", "",
         "-\n- x\n",
         "<ul class=\"simple\">\n<li></li>\n<li><p>x</p></li>\n</ul>\n"),
        ("item that is only a nested list", "",
         "- - a\n  - b\n- c\n",
         "<ul class=\"simple\">\n<li><ul>\n<li><p>a</p></li>\n<li><p>b</p></li>\n</ul>\n</li>\n<li><p>c</p></li>\n</ul>\n"),
        ("item with two paragraphs then one", "",
         "- a\n\n  b\n- c\n",
         "<ul>\n<li><p>a</p>\n<p>b</p>\n</li>\n<li><p>c</p></li>\n</ul>\n"),
        ("compact lists off: all four list kinds", "html_compact_lists = False\n",
         "- a\n- b\n\n1. x\n2. y\n\nterm\n  def\n\npara\n\n:f: v\n",
         "<ul>\n<li><p>a</p></li>\n<li><p>b</p></li>\n</ul>\n<ol class=\"arabic\">\n<li><p>x</p></li>\n<li><p>y</p></li>\n</ol>\n<dl class=\"simple\">\n<dt>term</dt><dd><p>def</p>\n</dd>\n</dl>\n<p>para</p>\n<dl class=\"field-list simple\">\n<dt class=\"field-odd\">f<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>v</p>\n</dd>\n</dl>\n"),
        ("compact lists off: the compact class wins", "html_compact_lists = False\n",
         ".. rst-class:: compact\n\n- a\n- b\n",
         "<ul class=\"compact simple\">\n<li><p>a</p></li>\n<li><p>b</p></li>\n</ul>\n"),
        ("enumtypes", "",
         "1. a\n\npara\n\na. b\n\npara\n\nA. c\n\npara\n\ni. d\n\npara\n\nI. e\n\npara\n\n#. f\n",
         "<ol class=\"arabic simple\">\n<li><p>a</p></li>\n</ol>\n<p>para</p>\n<ol class=\"loweralpha simple\">\n<li><p>b</p></li>\n</ol>\n<p>para</p>\n<ol class=\"upperalpha simple\">\n<li><p>c</p></li>\n</ol>\n<p>para</p>\n<ol class=\"lowerroman simple\">\n<li><p>d</p></li>\n</ol>\n<p>para</p>\n<ol class=\"upperroman simple\">\n<li><p>e</p></li>\n</ol>\n<p>para</p>\n<ol class=\"arabic simple\">\n<li><p>f</p></li>\n</ol>\n"),
        ("prefix, suffix and start", "",
         "(c) x\n(d) y\n\npara\n\n5) p\n6) q\n\npara\n\niv. r\nv. s\n",
         "<ol class=\"loweralpha simple\" start=\"3\">\n<li><p>x</p></li>\n<li><p>y</p></li>\n</ol>\n<p>para</p>\n<ol class=\"arabic simple\" start=\"5\">\n<li><p>p</p></li>\n<li><p>q</p></li>\n</ol>\n<p>para</p>\n<ol class=\"lowerroman simple\" start=\"4\">\n<li><p>r</p></li>\n<li><p>s</p></li>\n</ol>\n"),
        ("class and two ids", "",
         ".. _e1:\n.. _e2:\n\n.. rst-class:: myenum\n\n3. three\n4. four\n",
         "<span id=\"e1\"></span><ol class=\"arabic simple myenum\" id=\"e2\" start=\"3\">\n<li><p>three</p></li>\n<li><p>four</p></li>\n</ol>\n"),
        ("class and two ids", "",
         ".. _l1:\n.. _l2:\n\n.. rst-class:: mylist\n\n- a\n- b\n",
         "<span id=\"l1\"></span><ul class=\"mylist simple\" id=\"l2\">\n<li><p>a</p></li>\n<li><p>b</p></li>\n</ul>\n"),
        ("the bullet character is not printed", "",
         "+ a\n+ b\n\n* c\n",
         "<ul class=\"simple\">\n<li><p>a</p></li>\n<li><p>b</p></li>\n</ul>\n<ul class=\"simple\">\n<li><p>c</p></li>\n</ul>\n"),
        ("classifiers", "",
         "term : one : two\n  def\n\nplain\n  def 2\n",
         "<dl class=\"simple\">\n<dt>term<span class=\"classifier\">one</span><span class=\"classifier\">two</span></dt><dd><p>def</p>\n</dd>\n<dt>plain</dt><dd><p>def 2</p>\n</dd>\n</dl>\n"),
        ("classifier with inline markup", "",
         "term : *emph*\n  def\n",
         "<dl>\n<dt>term<span class=\"classifier\"><em>emph</em></span></dt><dd><p>def</p>\n</dd>\n</dl>\n"),
        ("term with inline markup and a role", "",
         "*term* ``lit``\n  def\n",
         "<dl class=\"simple\">\n<dt><em>term</em> <code class=\"docutils literal notranslate\"><span class=\"pre\">lit</span></code></dt><dd><p>def</p>\n</dd>\n</dl>\n"),
        ("two paragraphs", "",
         "term\n  one\n\n  two\n",
         "<dl>\n<dt>term</dt><dd><p>one</p>\n<p>two</p>\n</dd>\n</dl>\n"),
        ("class and two ids", "",
         ".. _d1:\n.. _d2:\n\n.. rst-class:: mydl\n\nterm\n  def\n",
         "<span id=\"d1\"></span><dl class=\"simple mydl\" id=\"d2\">\n<dt>term</dt><dd><p>def</p>\n</dd>\n</dl>\n"),
        ("details", "",
         ".. rst-class:: details\n\nterm one\n  def one\n\nterm two : cls\n  def two\n",
         "<div class=\"details\">\n<details>\n<dt>term one</dt><dd><p>def one</p>\n</dd>\n</details>\n<details>\n<dt>term two<span class=\"classifier\">cls</span></dt><dd><p>def two</p>\n</dd>\n</details>\n</div>\n"),
        ("details open", "",
         ".. rst-class:: details open\n\nopened\n  def\n",
         "<div class=\"details open\">\n<details open=\"open\">\n<dt>opened</dt><dd><p>def</p>\n</dd>\n</details>\n</div>\n"),
        ("definition with a nested list", "",
         "term\n  para\n\n  - a\n  - b\n",
         "<dl class=\"simple\">\n<dt>term</dt><dd><p>para</p>\n<ul class=\"simple\">\n<li><p>a</p></li>\n<li><p>b</p></li>\n</ul>\n</dd>\n</dl>\n"),
        ("after a paragraph", "",
         "para\n\n:name: value\n:other: thing\n:third:\n",
         "<p>para</p>\n<dl class=\"field-list simple\">\n<dt class=\"field-odd\">name<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>value</p>\n</dd>\n<dt class=\"field-even\">other<span class=\"colon\">:</span></dt>\n<dd class=\"field-even\"><p>thing</p>\n</dd>\n<dt class=\"field-odd\">third<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p></p></dd>\n</dl>\n"),
        ("not simple", "",
         "para\n\n:a: one\n\n    two\n:b: x\n",
         "<p>para</p>\n<dl class=\"field-list\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>one</p>\n<p>two</p>\n</dd>\n<dt class=\"field-even\">b<span class=\"colon\">:</span></dt>\n<dd class=\"field-even\"><p>x</p>\n</dd>\n</dl>\n"),
        ("class and two ids", "",
         "para\n\n.. _f1:\n.. _f2:\n\n.. rst-class:: myfl\n\n:a: b\n",
         "<p>para</p>\n<span id=\"f1\"></span><dl class=\"myfl field-list simple\" id=\"f2\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>b</p>\n</dd>\n</dl>\n"),
        ("field-indent 5em", "",
         "para\n\n.. rst-class:: field-indent-5em\n\n:a: b\n",
         "<p>para</p>\n<dl class=\"field-list simple\" style=\"--field-indent: 5em;\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>b</p>\n</dd>\n</dl>\n"),
        ("field-indent 20 (unitless)", "",
         "para\n\n.. rst-class:: field-indent-20\n\n:a: b\n",
         "<p>para</p>\n<dl class=\"field-list simple\" style=\"--field-indent: 20px;\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>b</p>\n</dd>\n</dl>\n"),
        ("field-indent 50%", "",
         "para\n\n.. rst-class:: field-indent-50%\n\n:a: b\n",
         "<p>para</p>\n<dl class=\"field-list simple\" style=\"--field-indent: 50px;\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>b</p>\n</dd>\n</dl>\n"),
        ("field-indent 1.5em and a second class", "",
         "para\n\n.. rst-class:: before field-indent-1.5em after\n\n:a: b\n",
         "<p>para</p>\n<dl class=\"before field-indent-1-5em after field-list simple\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>b</p>\n</dd>\n</dl>\n"),
        ("field-indent that does not parse", "",
         "para\n\n.. rst-class:: field-indent-abc field-indent-3em\n\n:a: b\n",
         "<p>para</p>\n<dl class=\"field-indent-abc field-indent-3em field-list simple\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>b</p>\n</dd>\n</dl>\n"),
        ("two field-indent classes", "",
         "para\n\n.. rst-class:: field-indent-2em field-indent-3em\n\n:a: b\n",
         "<p>para</p>\n<dl class=\"field-indent-3em field-list simple\" style=\"--field-indent: 2em;\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>b</p>\n</dd>\n</dl>\n"),
        ("field-indent other units", "",
         "para\n\n.. rst-class:: field-indent-3px\n\n:a: b\n\npara\n\n.. rst-class:: field-indent-0.5\n\n:a: b\n\npara\n\n.. rst-class:: field-indent-2.50cm\n\n:a: b\n\npara\n\n.. rst-class:: field-indent-10pt\n\n:a: b\n\npara\n\n.. rst-class:: field-indent-1e2px\n\n:a: b\n\npara\n\n.. rst-class:: field-indent--2em\n\n:a: b\n\npara\n\n.. rst-class:: field-indent-2zz\n\n:a: b\n",
         "<p>para</p>\n<dl class=\"field-list simple\" style=\"--field-indent: 3px;\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>b</p>\n</dd>\n</dl>\n<p>para</p>\n<dl class=\"field-indent-0-5 field-list simple\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>b</p>\n</dd>\n</dl>\n<p>para</p>\n<dl class=\"field-indent-2-50cm field-list simple\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>b</p>\n</dd>\n</dl>\n<p>para</p>\n<dl class=\"field-list simple\" style=\"--field-indent: 10pt;\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>b</p>\n</dd>\n</dl>\n<p>para</p>\n<dl class=\"field-indent-1e2px field-list simple\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>b</p>\n</dd>\n</dl>\n<p>para</p>\n<dl class=\"field-list simple\" style=\"--field-indent: 2em;\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>b</p>\n</dd>\n</dl>\n<p>para</p>\n<dl class=\"field-indent-2zz field-list simple\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>b</p>\n</dd>\n</dl>\n"),
        ("nested field lists restart the parity", "",
         "para\n\n:a: x\n\n    :n1: 1\n    :n2: 2\n    :n3: 3\n:b: y\n:c: z\n",
         "<p>para</p>\n<dl class=\"field-list simple\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>x</p>\n<dl class=\"field-list simple\">\n<dt class=\"field-odd\">n1<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>1</p>\n</dd>\n<dt class=\"field-even\">n2<span class=\"colon\">:</span></dt>\n<dd class=\"field-even\"><p>2</p>\n</dd>\n<dt class=\"field-odd\">n3<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>3</p>\n</dd>\n</dl>\n</dd>\n<dt class=\"field-even\">b<span class=\"colon\">:</span></dt>\n<dd class=\"field-even\"><p>y</p>\n</dd>\n<dt class=\"field-odd\">c<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>z</p>\n</dd>\n</dl>\n"),
        ("field name with markup and a long name", "",
         "para\n\n:*emph* name: v\n:a very long field name here: w\n",
         "<p>para</p>\n<dl class=\"field-list simple\">\n<dt class=\"field-odd\"><em>emph</em> name<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>v</p>\n</dd>\n<dt class=\"field-even\">a very long field name here<span class=\"colon\">:</span></dt>\n<dd class=\"field-even\"><p>w</p>\n</dd>\n</dl>\n"),
        ("field list already of class field-list", "",
         "para\n\n.. rst-class:: field-list simple\n\n:a: b\n",
         "<p>para</p>\n<dl class=\"field-list simple\">\n<dt class=\"field-odd\">a<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>b</p>\n</dd>\n</dl>\n"),
        ("delimiters", "",
         "-a          plain\n-b FILE     space\n--long=VAL  equals\n-f FILE, --file=FILE  two\n/V          dos\n--opt[=x]   optional\n",
         "<dl class=\"option-list\">\n<dt><kbd><span class=\"option\">-a</span></kbd></dt>\n<dd><p>plain</p>\n</dd>\n<dt><kbd><span class=\"option\">-b <var>FILE</var></span></kbd></dt>\n<dd><p>space</p>\n</dd>\n<dt><kbd><span class=\"option\">--long=<var>VAL</var></span></kbd></dt>\n<dd><p>equals</p>\n</dd>\n<dt><kbd><span class=\"option\">-f <var>FILE</var></span>, <span class=\"option\">--file=<var>FILE</var></span></kbd></dt>\n<dd><p>two</p>\n</dd>\n<dt><kbd><span class=\"option\">/V</span></kbd></dt>\n<dd><p>dos</p>\n</dd>\n</dl>\n<p>--opt[=x]   optional</p>\n"),
        ("two paragraphs and a class", "",
         ".. rst-class:: myol\n\n-a  one\n\n    two\n",
         "<dl class=\"myol option-list\">\n<dt><kbd><span class=\"option\">-a</span></kbd></dt>\n<dd><p>one</p>\n<p>two</p>\n</dd>\n</dl>\n"),
        ("argument needs escaping", "",
         "-f <file>  Use &.\n--x=<a&b>  y\n",
         "<dl class=\"option-list\">\n<dt><kbd><span class=\"option\">-f <var>&lt;file&gt;</var></span></kbd></dt>\n<dd><p>Use &amp;.</p>\n</dd>\n<dt><kbd><span class=\"option\">--x=<var>&lt;a&amp;b&gt;</var></span></kbd></dt>\n<dd><p>y</p>\n</dd>\n</dl>\n"),
        ("two ids", "",
         ".. _o1:\n.. _o2:\n\n-a  x\n",
         "<span id=\"o1\"></span><dl class=\"option-list\" id=\"o2\">\n<dt><kbd><span class=\"option\">-a</span></kbd></dt>\n<dd><p>x</p>\n</dd>\n</dl>\n"),
        ("nested and empty lines", "",
         "| top\n|   nested\n|     deeper\n| back\n|\n| after\n",
         "<div class=\"line-block\">\n<div class=\"line\">top</div>\n<div class=\"line-block\">\n<div class=\"line\">nested</div>\n<div class=\"line-block\">\n<div class=\"line\">deeper</div>\n</div>\n</div>\n<div class=\"line\">back</div>\n<div class=\"line\"><br /></div>\n<div class=\"line\">after</div>\n</div>\n"),
        ("class and two ids", "",
         ".. _lin1:\n.. _lin2:\n\n.. line-block::\n   :class: verse\n\n   one\n   two\n",
         "<div class=\"verse line-block\" id=\"lin2\">\n<span id=\"lin1\"></span><div class=\"line\">one</div>\n<div class=\"line\">two</div>\n</div>\n"),
        ("inline markup in a line", "",
         "| *a* ``b``\n| c\n",
         "<div class=\"line-block\">\n<div class=\"line\"><em>a</em> <code class=\"docutils literal notranslate\"><span class=\"pre\">b</span></code></div>\n<div class=\"line\">c</div>\n</div>\n"),
        ("two ids", "",
         ".. _bq1:\n.. _bq2:\n\n   block quote\n",
         "<blockquote id=\"bq2\">\n<span id=\"bq1\"></span><div><p>block quote</p>\n</div></blockquote>\n"),
        ("attribution with markup", "",
         "Para.\n\n    Quote.\n\n    -- Attr with *emph*\n",
         "<p>Para.</p>\n<blockquote>\n<div><p>Quote.</p>\n<p class=\"attribution\">—Attr with <em>emph</em></p>\n</div></blockquote>\n"),
        ("nested", "",
         "Para.\n\n    one\n\n        two\n",
         "<p>Para.</p>\n<blockquote>\n<div><p>one</p>\n<blockquote>\n<div><p>two</p>\n</div></blockquote>\n</div></blockquote>\n"),
        ("epigraph, highlights, pull-quote", "",
         ".. epigraph::\n\n   E\n\n   -- A\n\n.. highlights::\n\n   H\n\n.. pull-quote::\n\n   P\n",
         "<blockquote class=\"epigraph\">\n<div><p>E</p>\n<p class=\"attribution\">—A</p>\n</div></blockquote>\n<blockquote class=\"highlights\">\n<div><p>H</p>\n</div></blockquote>\n<blockquote class=\"pull-quote\">\n<div><p>P</p>\n</div></blockquote>\n"),
        ("attribution with a class", "",
         "Para.\n\n    Quote.\n\n    .. rst-class:: att\n\n    -- Attr\n",
         "<p>Para.</p>\n<blockquote>\n<div><p>Quote.</p>\n<p class=\"att attribution\">—Attr</p>\n</div></blockquote>\n"),
        ("glossary", "",
         ".. glossary::\n\n   beta\n   alpha : cls\n      Shared definition.\n\n   gamma\n      Two paragraphs.\n\n      Second.\n",
         "<dl class=\"glossary\">\n<dt id=\"term-beta\">beta<a class=\"headerlink\" href=\"#term-beta\" title=\"Link to this term\">¶</a></dt><dt id=\"term-alpha\">alpha<a class=\"headerlink\" href=\"#term-alpha\" title=\"Link to this term\">¶</a></dt><dd><p>Shared definition.</p>\n</dd>\n<dt id=\"term-gamma\">gamma<a class=\"headerlink\" href=\"#term-gamma\" title=\"Link to this term\">¶</a></dt><dd><p>Two paragraphs.</p>\n<p>Second.</p>\n</dd>\n</dl>\n"),
        ("glossary sorted, permalinks off", "html_permalinks = False\n",
         ".. glossary::\n   :sorted:\n\n   zeta\n      Last.\n\n   eta\n      First.\n",
         "<dl class=\"simple glossary\">\n<dt id=\"term-eta\">eta</dt><dd><p>First.</p>\n</dd>\n<dt id=\"term-zeta\">zeta</dt><dd><p>Last.</p>\n</dd>\n</dl>\n"),
        ("glossary term with markup and a custom permalink icon", "html_permalinks_icon = '<b>#</b>'\n",
         ".. glossary::\n\n   *term* one\n      Def.\n",
         "<dl class=\"simple glossary\">\n<dt id=\"term-term-one\"><em>term</em> one<a class=\"headerlink\" href=\"#term-term-one\" title=\"Link to this term\"><b>#</b></a></dt><dd><p>Def.</p>\n</dd>\n</dl>\n"),
        ("acks", "",
         ".. acks::\n\n   * One\n   * Two\n",
         "<ul class=\"simple\">\n<li><p>One</p></li>\n<li><p>Two</p></li>\n</ul>\n"),
    ];

    fn elem(kind: &'static str, children: Vec<Node>) -> Node {
        let mut node = Node::elem(kind, Span::ZERO);
        node.children = children;
        node
    }

    fn classed(mut node: Node, classes: &[&str]) -> Node {
        node.attrs.classes = classes.iter().map(|class| class.to_string()).collect();
        node
    }

    fn with_ids(mut node: Node, ids: &[&str]) -> Node {
        node.attrs.ids = ids.iter().map(|id| id.to_string()).collect();
        node
    }

    fn text(text: &str) -> Node {
        Node::text_node(text, Span::ZERO)
    }

    fn paragraph() -> Node {
        elem("paragraph", vec![text("x")])
    }

    /// A list of `kind` whose one item, or one field, holds `children`.
    fn list(kind: &'static str, children: Vec<Node>) -> Node {
        let item = match kind {
            "field_list" => {
                let name = elem("field_name", vec![text("n")]);
                elem("field", vec![name, elem("field_body", children)])
            }
            "definition_list" => {
                let term = elem("term", vec![text("t")]);
                let definition = elem("definition", children);
                elem("definition_list_item", vec![term, definition])
            }
            _ => elem("list_item", children),
        };
        elem(kind, vec![item])
    }

    fn body(nodes: Vec<Node>) -> String {
        let translated = translate_tree(elem("document", nodes)).unwrap();
        assert_eq!(translated.records, []);
        translated.output.body
    }

    #[test]
    fn list_cases() {
        let mismatches = [mismatches(&LIST_CASES), mismatches(&PASS_THROUGH_CASES)].concat();
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    #[test]
    fn list_rows() {
        for (name, conf, rst, expected) in LIST_ROWS {
            let body = translate_source(rst, conf).unwrap().output.body;
            assert_eq!(body, *expected, "{name}");
        }
        // `blocks.rs` pins the container and the caption around a resolved
        // toctree; its list is compared here.
        let toctree = "Top\n===\n\n.. toctree::\n   :caption: Cap & <b>\n\n   self\n   Ext Title <https://example.org/>\n";
        let body = translate_source(toctree, "").unwrap().output.body;
        let entries = "<ul class=\"current\">\n<li class=\"toctree-l1 current\"><a class=\"current reference internal\" href=\"#\">Top</a></li>\n<li class=\"toctree-l1\"><a class=\"reference external\" href=\"https://example.org/\">Ext Title</a></li>\n</ul>\n";
        assert!(body.contains(entries), "{body}");
    }

    // oracle: `S5b/plan5b2/probes/p05_checker.out`, the kinds of docutils'
    // `SimpleListChecker`.
    #[test]
    fn simple_list_checker_rows() {
        let empty = |kind| elem(kind, vec![]);
        let of_paragraph = |kind| list(kind, vec![paragraph()]);
        let rows = [
            (vec![], true),
            (vec![paragraph()], true),
            (vec![of_paragraph("bullet_list")], true),
            (vec![paragraph(), of_paragraph("bullet_list")], true),
            (vec![paragraph(), of_paragraph("enumerated_list")], true),
            (vec![paragraph(), of_paragraph("field_list")], true),
            (vec![paragraph(), of_paragraph("definition_list")], false),
            (vec![paragraph(), paragraph()], false),
            (
                vec![paragraph(), of_paragraph("bullet_list"), paragraph()],
                false,
            ),
            (vec![paragraph(), empty("target")], true),
            (vec![paragraph(), empty("comment")], true),
            (
                vec![
                    empty("target"),
                    paragraph(),
                    empty("substitution_definition"),
                ],
                true,
            ),
            (vec![paragraph(), empty("index")], false),
            (vec![empty("index")], false),
            (vec![empty("block_quote")], false),
            (vec![empty("literal_block")], false),
            (vec![empty("compact_paragraph")], false),
            (vec![empty("system_message")], false),
            (vec![empty("note")], false),
            (vec![empty("option_list")], false),
            (vec![empty("line_block")], false),
            (vec![empty("raw")], false),
            (
                vec![
                    paragraph(),
                    list("bullet_list", vec![paragraph(), paragraph()]),
                ],
                false,
            ),
        ];
        for (children, expected) in rows {
            let kinds: Vec<_> = children.iter().map(|child| child.kind).collect();
            let list = list("bullet_list", children);
            assert_eq!(is_simple(&list), expected, "{kinds:?}");
        }

        let definitions = |term: Node, classifier: Node| {
            let item = vec![
                elem("term", vec![term]),
                elem("classifier", vec![classifier]),
                elem("definition", vec![paragraph()]),
            ];
            elem("definition_list", vec![elem("definition_list_item", item)])
        };
        let emphasis = || elem("emphasis", vec![text("x")]);
        assert!(is_simple(&definitions(text("x"), text("x"))));
        assert!(!is_simple(&definitions(text("x"), emphasis())));
        assert!(is_simple(&definitions(emphasis(), text("x"))));

        let fields = |body: Node| {
            let name = elem("field_name", vec![elem("strong", vec![text("x")])]);
            let field = elem("field", vec![name, elem("field_body", vec![body])]);
            elem("field_list", vec![field])
        };
        assert!(is_simple(&fields(paragraph())));
        assert!(!is_simple(&fields(elem("literal", vec![text("x")]))));
    }

    /// A list right under a table of contents is compact whatever it holds.
    #[test]
    fn the_contents_rule() {
        let list = || list("bullet_list", vec![paragraph(), paragraph()]);
        let topic = |classes: &[&str]| classed(elem("topic", vec![list()]), classes);
        assert!(body(vec![topic(&["contents"])]).contains("<ul class=\"simple\">"));
        assert!(body(vec![topic(&[])]).contains("<ul>"));
    }

    // oracle: `S5b/plan5b2/probes/p05_measure.out`; the last six rows
    // `S5b/t19/probe_handbuilt.out`, section "measures".
    #[test]
    fn field_indent_rows() {
        for (value, expected) in [
            ("5em", Some("5em")),
            ("20", Some("20px")),
            ("0", Some("0px")),
            ("007em", Some("7em")),
            ("3px", Some("3px")),
            ("10pt", Some("10pt")),
            ("2Q", Some("2Q")),
            ("50%", Some("50%")),
            ("5 em", Some("5em")),
            ("1.5em", Some("1.5em")),
            ("1.50", Some("1.5px")),
            (".5em", Some("0.5em")),
            ("5.em", Some("5.0em")),
            ("12345678901234567890em", Some("12345678901234567890em")),
            ("2q", None),
            ("1e2px", None),
            ("2zz", None),
            ("abc", None),
            ("-2em", None),
            ("", None),
            ("٣em", None),
            ("5µ", None),
            ("1.2.3em", None),
            ("-0em", Some("0em")),
            ("-0.0em", Some("-0.0em")),
            ("+5", None),
            ("-", None),
            ("5\tem", None),
            ("5em ", None),
        ] {
            assert_eq!(field_indent(value).as_deref(), expected, "{value:?}");
        }
    }

    /// Trees the read builds from no source. Sphinx builds that of the row "a
    /// start past i64" from an enumerated list, in which the parser here
    /// reads a paragraph.
    //
    // oracle: `S5b/t19/probe_handbuilt.out`.
    #[test]
    fn hand_built_rows() {
        let with = |mut node: Node, key: &'static str, value: &str| {
            node.set(key, AttrValue::Str(value.to_string()));
            node
        };
        let toctree = || elem("toctree", vec![]);
        let item = elem("list_item", vec![paragraph()]);
        let numbered = list("enumerated_list", vec![paragraph()]);
        let option_list = |argument: Node| {
            let option = elem(
                "option",
                vec![elem("option_string", vec![text("-a")]), argument],
            );
            let group = elem("option_group", vec![option]);
            let description = elem("description", vec![paragraph()]);
            let item = elem("option_list_item", vec![group, description]);
            elem("option_list", vec![item])
        };
        let argument = || elem("option_argument", vec![text("f")]);
        let glossary = |ids: &[&str], after_the_term: Vec<Node>| {
            let mut item = vec![with_ids(elem("term", vec![text("t")]), ids)];
            item.extend(after_the_term);
            item.push(elem("definition", vec![paragraph()]));
            let list = elem("definition_list", vec![elem("definition_list_item", item)]);
            elem("glossary", vec![list])
        };
        let field = elem(
            "field",
            vec![
                elem("field_name", vec![text("n")]),
                elem("field_body", vec![paragraph()]),
            ],
        );
        let field = with_ids(classed(field, &["k", "k"]), &["i"]);
        let attribution = elem("attribution", vec![text("a")]);
        let attribution = with_ids(classed(attribution, &["c"]), &["i", "j"]);
        let rows = [
            (
                "a list of one toctree",
                vec![elem("bullet_list", vec![toctree()]), paragraph()],
                "<p>x</p>\n",
            ),
            (
                "a list of a toctree and an item",
                vec![elem("bullet_list", vec![toctree(), item])],
                "<ul>\n<li><p>x</p></li>\n</ul>\n",
            ),
            (
                "a start past i64",
                vec![with(
                    with(numbered, "enumtype", "arabic"),
                    "start",
                    "99999999999999999999",
                )],
                "<ol class=\"arabic simple\" start=\"99999999999999999999\">\n<li><p>x</p></li>\n</ol>\n",
            ),
            (
                "a delimiter is not encoded",
                vec![option_list(with(argument(), "delimiter", "<&"))],
                "<dl class=\"option-list\">\n<dt><kbd><span class=\"option\">-a<&<var>f</var></span></kbd></dt>\n<dd><p>x</p>\n</dd>\n</dl>\n",
            ),
            (
                "no delimiter",
                vec![option_list(argument())],
                "<dl class=\"option-list\">\n<dt><kbd><span class=\"option\">-a <var>f</var></span></kbd></dt>\n<dd><p>x</p>\n</dd>\n</dl>\n",
            ),
            (
                "a glossary term without an id",
                vec![glossary(&[], vec![])],
                "<dl class=\"simple\">\n<dt>t</dt><dd><p>x</p>\n</dd>\n</dl>\n",
            ),
            (
                "a glossary term with two ids",
                vec![glossary(&["a&b", "c"], vec![])],
                "<dl class=\"simple\">\n<dt id=\"a&amp;b\"><span id=\"c\"></span>t<a class=\"headerlink\" href=\"#a&b\" title=\"Link to this term\">¶</a></dt><dd><p>x</p>\n</dd>\n</dl>\n",
            ),
            (
                "a glossary term with a classifier",
                vec![glossary(&["a"], vec![elem("classifier", vec![text("c")])])],
                "<dl class=\"simple\">\n<dt id=\"a\">t<span class=\"classifier\">c</span></dt><dd><p>x</p>\n</dd>\n</dl>\n",
            ),
            (
                "a field with classes and an id",
                vec![elem("field_list", vec![field])],
                "<dl class=\"field-list simple\">\n<dt class=\"k k field-odd\">n<span class=\"colon\">:</span></dt>\n<dd class=\"k k field-odd\"><p>x</p>\n</dd>\n</dl>\n",
            ),
            (
                "a field name outside a field",
                vec![elem("field_name", vec![text("n")])],
                "<dt>n<span class=\"colon\">:</span></dt>\n",
            ),
            (
                "an attribution with two ids",
                vec![elem("block_quote", vec![attribution])],
                "<blockquote>\n<div><p class=\"c attribution\" id=\"i\">—<span id=\"j\"></span>a</p>\n</div></blockquote>\n",
            ),
        ];
        for (name, nodes, expected) in rows {
            assert_eq!(body(nodes), expected, "{name}");
        }
    }

    #[test]
    fn a_200_level_nested_bullet_list_translates() {
        const DEPTH: usize = 200;
        let body = crate::html::on_render_stack(|| {
            let mut node = list("bullet_list", vec![paragraph()]);
            for _ in 1..DEPTH {
                node = list("bullet_list", vec![paragraph(), node]);
            }
            body(vec![node])
        });
        assert_eq!(body.matches("<ul class=\"simple\">").count(), 1);
        assert_eq!(body.matches("<ul>").count(), DEPTH - 1);
        assert_eq!(body.matches("</ul>").count(), DEPTH);
    }
}
