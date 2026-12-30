//! Descriptions of domain objects and their signatures.
//!
//! `SX` is `SP/sphinx/writers/html5.py`.

use super::tag::Atts;
use super::{attrs, Close, Translator};
use crate::doctree::Node;
use crate::rst::SphinxCrash;

const PARAMETER_BEGIN: &str = "<em class=\"sig-param\">";
const OPTIONAL_OPEN: &str = "<span class=\"optional\">[</span>";
const OPTIONAL_CLOSE: &str = "<span class=\"optional\">]</span>";

/// What Sphinx keeps on the translator while it writes a parameter list
/// (`SX:151-307`). A list sets every value but `max_optional_param_level`
/// and resets none when it ends.
///
/// A parameter group is a required parameter, or an optional group with all
/// it holds.
#[derive(Debug, Default)]
pub(crate) struct State {
    is_first_param: bool,
    /// The number of optional groups that are open. A list inside a group
    /// sets it to 0 and the group still takes its one away, so this goes
    /// below zero.
    optional_param_level: i64,
    max_optional_param_level: i64,
    /// The parameters to come in the innermost optional group. An outer
    /// group does not get its count back when an inner one ends, so this
    /// goes below zero.
    params_left_at_level: i64,
    param_group_index: usize,
    /// Whether each group of the list is a required parameter.
    list_is_required_param: Vec<bool>,
    required_params_left: i64,
    param_separator: &'static str,
    /// Each parameter is on a line of its own.
    multi_line_parameter_list: bool,
    trailing_comma: bool,
}

impl State {
    /// Whether the group at `index` is a required parameter; Python raises
    /// an `IndexError` past the end, which no source reaches.
    fn is_required(&self, index: usize) -> bool {
        self.list_is_required_param
            .get(index)
            .copied()
            .unwrap_or(false)
    }

    fn is_last_group(&self) -> bool {
        self.param_group_index + 1 == self.list_is_required_param.len()
    }
}

/// `SX:84-88`.
pub(crate) fn visit_desc<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "dl", "\n", Atts::new());
    Ok(Close::Tag("</dl>\n\n"))
}

/// `SX:90-93`: the text of a signature is written as literal text.
pub(crate) fn visit_desc_signature<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "dt", "\n", Atts::new());
    tr.protect_literal_text += 1;
    Ok(Close::DescSignature)
}

/// `SX:95-99`, `SX:461-466`: Sphinx encodes neither the id nor the icon of
/// the permalink.
pub(crate) fn depart_desc_signature(
    tr: &mut Translator<'_>,
    node: &Node,
) -> Result<(), SphinxCrash> {
    tr.protect_literal_text -= 1;
    let config = tr.cx.config;
    if let Some(id) = node.attrs.ids.first() {
        if config.html_permalinks && !attrs::flag(node, "is_multiline") {
            let icon = &config.html_permalinks_icon;
            tr.body.push_str(&format!(
                "<a class=\"headerlink\" href=\"#{id}\" title=\"Link to this definition\">{icon}</a>"
            ));
        }
    }
    tr.body.push_str("</dt>\n");
    Ok(())
}

/// `SX:110-114`.
pub(crate) fn visit_desc_content<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "dd", "", Atts::new());
    Ok(Close::Tag("</dd>"))
}

/// `SX:125-135`: the name of the object and what is written before it.
pub(crate) fn visit_desc_span<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "span", "", Atts::new());
    Ok(Close::Tag("</span>"))
}

/// `SX:309-313`.
pub(crate) fn visit_desc_annotation<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "span", "", Atts::new().class("property"));
    Ok(Close::Tag("</span>"))
}

/// `SX:143-149`: the node's classes and ids are not written.
pub(crate) fn visit_desc_returns<'t>(
    tr: &mut Translator<'t>,
    _node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.body.push_str(
        " <span class=\"sig-return\"><span class=\"sig-return-icon\">&#x2192;</span> <span class=\"sig-return-typehint\">",
    );
    Ok(Close::Tag("</span></span>"))
}

/// `SX:190-191`.
pub(crate) fn visit_desc_parameterlist<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    parameter_list(tr, node, "desc_parameter", "(");
    Ok(Close::DescParameterList { close: ")" })
}

/// `SX:196-197`.
pub(crate) fn visit_desc_type_parameter_list<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    parameter_list(tr, node, "desc_type_parameter", "[");
    Ok(Close::DescParameterList { close: "]" })
}

/// `SX:151-182`: `required` is the kind of a required parameter.
fn parameter_list(tr: &mut Translator<'_>, node: &Node, required: &str, open: &str) {
    paren(tr, open);
    let groups = node.children.iter();
    let groups: Vec<bool> = groups.map(|child| child.kind == required).collect();
    let multi_line = attrs::flag(node, "multi_line_parameter_list");
    tr.desc = State {
        is_first_param: true,
        optional_param_level: 0,
        max_optional_param_level: tr.desc.max_optional_param_level,
        params_left_at_level: 0,
        param_group_index: 0,
        required_params_left: groups.iter().map(|required| i64::from(*required)).sum(),
        list_is_required_param: groups,
        param_separator: if multi_line { "," } else { ", " },
        multi_line_parameter_list: multi_line,
        trailing_comma: attrs::flag(node, "multi_line_trailing_comma"),
    };
    if multi_line {
        tr.body.push_str("\n\n");
        tr.starttag(node, "dl", "\n", Atts::new());
    }
}

/// `SX:184-188`.
pub(crate) fn depart_parameter_list(
    tr: &mut Translator<'_>,
    node: &Node,
    close: &'static str,
) -> Result<(), SphinxCrash> {
    if attrs::flag(node, "multi_line_parameter_list") {
        tr.body.push_str("</dl>\n\n");
    }
    paren(tr, close);
    Ok(())
}

fn paren(tr: &mut Translator<'_>, paren: &str) {
    tr.body.push_str("<span class=\"sig-paren\">");
    tr.body.push_str(paren);
    tr.body.push_str("</span>");
}

/// `SX:209-224`: while required parameters are to come, the separator is
/// written after a parameter, later before it: `f([a, ]b, c[, d])`.
pub(crate) fn visit_desc_parameter<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let multi_line = tr.desc.multi_line_parameter_list;
    // The bracket of a group that begins the list has opened the line.
    if multi_line && !(tr.desc.is_first_param && tr.desc.optional_param_level > 0) {
        tr.starttag(node, "dd", "", Atts::new());
    }
    if tr.desc.is_first_param {
        tr.desc.is_first_param = false;
    } else if !multi_line && tr.desc.required_params_left == 0 {
        tr.body.push_str(tr.desc.param_separator);
    }
    if tr.desc.optional_param_level == 0 {
        tr.desc.required_params_left -= 1;
    } else {
        tr.desc.params_left_at_level -= 1;
    }
    if node.get("noemph").is_none() {
        tr.body.push_str(PARAMETER_BEGIN);
    }
    Ok(Close::DescParameter)
}

/// `SX:226-251`.
pub(crate) fn depart_desc_parameter(
    tr: &mut Translator<'_>,
    node: &Node,
) -> Result<(), SphinxCrash> {
    if node.get("noemph").is_none() {
        tr.body.push_str("</em>");
    }
    let state = &mut tr.desc;
    let is_required = state.is_required(state.param_group_index);
    if state.multi_line_parameter_list {
        let is_last_group = state.is_last_group();
        let next_is_required = state.is_required(state.param_group_index + 1);
        let left_at_level = state.params_left_at_level > 0;
        if left_at_level || (is_required && (is_last_group || next_is_required)) {
            if !is_last_group || left_at_level || state.trailing_comma {
                tr.body.push_str(state.param_separator);
            }
            tr.body.push_str("</dd>\n");
        }
    } else if state.required_params_left != 0 {
        tr.body.push_str(state.param_separator);
    }
    if is_required {
        state.param_group_index += 1;
    }
    Ok(())
}

/// `SX:259-283`.
pub(crate) fn visit_desc_optional<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let children = node.children.iter();
    let parameters = children.filter(|child| child.kind == "desc_parameter");
    tr.desc.params_left_at_level = parameters.count() as i64;
    tr.desc.optional_param_level += 1;
    tr.desc.max_optional_param_level = tr.desc.optional_param_level;
    let separator = tr.desc.param_separator;
    if !tr.desc.multi_line_parameter_list {
        tr.body.push_str(OPTIONAL_OPEN);
    } else if tr.desc.is_first_param {
        tr.starttag(node, "dd", "", Atts::new());
        tr.body.push_str(OPTIONAL_OPEN);
    } else {
        // The bracket ends the line of the parameter before the group.
        let parts = if tr.desc.required_params_left != 0 {
            [separator, OPTIONAL_OPEN]
        } else {
            [OPTIONAL_OPEN, separator]
        };
        tr.body.extend(parts);
        tr.body.push_str("</dd>\n");
    }
    Ok(Close::DescOptional)
}

/// `SX:285-307`.
pub(crate) fn depart_desc_optional(
    tr: &mut Translator<'_>,
    _node: &Node,
) -> Result<(), SphinxCrash> {
    let state = &mut tr.desc;
    state.optional_param_level -= 1;
    let level = state.optional_param_level;
    let multi_line = state.multi_line_parameter_list;
    // The first bracket that closes after the innermost group.
    if multi_line
        && level == state.max_optional_param_level - 1
        && (!state.is_last_group() || level > 0 || state.trailing_comma)
    {
        tr.body.push_str(state.param_separator);
    }
    tr.body.push_str(OPTIONAL_CLOSE);
    if level == 0 {
        if multi_line {
            tr.body.push_str("</dd>\n");
        }
        state.param_group_index += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctree::{AttrValue, Span};
    use crate::html::translator::golden::{mismatches, translate_source, translate_tree};

    // oracle: `S5b/plan5b2/probes/p05_census.out`, section C: the built
    // snippet cases whose resolved tree holds only the kinds of the files
    // before this one and of this file, at least one of this file.
    #[rustfmt::skip]
    const DESC_CASES: [&str; 151] = [
        "core/docutils_snippets/docutils-0378", "core/docutils_snippets/docutils-0528",
        "core/docutils_snippets/docutils-0529", "core/docutils_snippets/docutils-0530",
        "core/docutils_snippets/docutils-0531", "core/docutils_snippets/docutils-0532",
        "core/docutils_snippets/docutils-0715", "core/sphinx_read_snippets/sphinx_read-0299",
        "core/sphinx_read_snippets/sphinx_read-0300", "core/sphinx_read_snippets/sphinx_read-0301",
        "core/sphinx_read_snippets/sphinx_read-0302", "core/sphinx_read_snippets/sphinx_read-0303",
        "core/sphinx_read_snippets/sphinx_read-0304", "core/sphinx_read_snippets/sphinx_read-0305",
        "core/sphinx_read_snippets/sphinx_read-0306", "core/sphinx_read_snippets/sphinx_read-0307",
        "core/sphinx_read_snippets/sphinx_read-0308", "core/sphinx_read_snippets/sphinx_read-0309",
        "core/sphinx_read_snippets/sphinx_read-0310", "core/sphinx_read_snippets/sphinx_read-0311",
        "core/sphinx_read_snippets/sphinx_read-0312", "core/sphinx_read_snippets/sphinx_read-0313",
        "core/sphinx_read_snippets/sphinx_read-0314", "core/sphinx_read_snippets/sphinx_read-0315",
        "core/sphinx_read_snippets/sphinx_read-0316", "core/sphinx_read_snippets/sphinx_read-0319",
        "core/sphinx_read_snippets/sphinx_read-0320", "core/sphinx_read_snippets/sphinx_read-0321",
        "core/sphinx_read_snippets/sphinx_read-0336", "core/sphinx_read_snippets/sphinx_read-0337",
        "core/sphinx_read_snippets/sphinx_read-0338", "core/sphinx_read_snippets/sphinx_read-0341",
        "core/sphinx_read_snippets/sphinx_read-0342", "core/sphinx_read_snippets/sphinx_read-0343",
        "core/sphinx_read_snippets/sphinx_read-0344", "core/sphinx_read_snippets/sphinx_read-0345",
        "core/sphinx_read_snippets/sphinx_read-0346", "core/sphinx_read_snippets/sphinx_read-0363",
        "core/sphinx_read_snippets/sphinx_read-0368", "core/sphinx_read_snippets/sphinx_read-0369",
        "core/sphinx_read_snippets/sphinx_read-0370", "core/sphinx_read_snippets/sphinx_read-0371",
        "core/sphinx_read_snippets/sphinx_read-0372", "core/sphinx_read_snippets/sphinx_read-0373",
        "core/sphinx_read_snippets/sphinx_read-0374", "core/sphinx_read_snippets/sphinx_read-0375",
        "core/sphinx_read_snippets/sphinx_read-0376", "core/sphinx_read_snippets/sphinx_read-0377",
        "core/sphinx_read_snippets/sphinx_read-0378", "core/sphinx_read_snippets/sphinx_read-0379",
        "core/sphinx_read_snippets/sphinx_read-0380", "core/sphinx_read_snippets/sphinx_read-0381",
        "core/sphinx_read_snippets/sphinx_read-0382", "core/sphinx_read_snippets/sphinx_read-0388",
        "core/sphinx_read_snippets/sphinx_read-0389", "core/sphinx_read_snippets/sphinx_read-0390",
        "core/sphinx_read_snippets/sphinx_read-0391", "core/sphinx_read_snippets/sphinx_read-0392",
        "core/sphinx_read_snippets/sphinx_read-0393", "core/sphinx_read_snippets/sphinx_read-0394",
        "core/sphinx_read_snippets/sphinx_read-0395", "core/sphinx_read_snippets/sphinx_read-0396",
        "core/sphinx_read_snippets/sphinx_read-0397", "core/sphinx_read_snippets/sphinx_read-0398",
        "core/sphinx_read_snippets/sphinx_read-0399", "core/sphinx_read_snippets/sphinx_read-0400",
        "core/sphinx_read_snippets/sphinx_read-0401", "core/sphinx_read_snippets/sphinx_read-0402",
        "core/sphinx_read_snippets/sphinx_read-0403", "core/sphinx_read_snippets/sphinx_read-0404",
        "core/sphinx_read_snippets/sphinx_read-0405", "core/sphinx_read_snippets/sphinx_read-0406",
        "core/sphinx_read_snippets/sphinx_read-0407", "core/sphinx_read_snippets/sphinx_read-0408",
        "core/sphinx_read_snippets/sphinx_read-0409", "core/sphinx_read_snippets/sphinx_read-0411",
        "core/sphinx_read_snippets/sphinx_read-0412", "core/sphinx_read_snippets/sphinx_read-0413",
        "core/sphinx_read_snippets/sphinx_read-0414", "core/sphinx_read_snippets/sphinx_read-0415",
        "core/sphinx_read_snippets/sphinx_read-0421", "core/sphinx_read_snippets/sphinx_read-0422",
        "core/sphinx_read_snippets/sphinx_read-0423", "core/sphinx_read_snippets/sphinx_read-0425",
        "core/sphinx_read_snippets/sphinx_read-0426", "core/sphinx_read_snippets/sphinx_read-0427",
        "core/sphinx_read_snippets/sphinx_read-0428", "core/sphinx_read_snippets/sphinx_read-0429",
        "core/sphinx_read_snippets/sphinx_read-0430", "core/sphinx_read_snippets/sphinx_read-0431",
        "core/sphinx_read_snippets/sphinx_read-0432", "core/sphinx_read_snippets/sphinx_read-0433",
        "core/sphinx_read_snippets/sphinx_read-0434", "core/sphinx_read_snippets/sphinx_read-0435",
        "core/sphinx_read_snippets/sphinx_read-0436", "core/sphinx_read_snippets/sphinx_read-0437",
        "core/sphinx_read_snippets/sphinx_read-0438", "core/sphinx_read_snippets/sphinx_read-0439",
        "core/sphinx_read_snippets/sphinx_read-0440", "core/sphinx_read_snippets/sphinx_read-0441",
        "core/sphinx_read_snippets/sphinx_read-0442", "core/sphinx_read_snippets/sphinx_read-0443",
        "core/sphinx_read_snippets/sphinx_read-0444", "core/sphinx_read_snippets/sphinx_read-0445",
        "core/sphinx_read_snippets/sphinx_read-0446", "core/sphinx_read_snippets/sphinx_read-0447",
        "core/sphinx_read_snippets/sphinx_read-0448", "core/sphinx_read_snippets/sphinx_read-0449",
        "core/sphinx_read_snippets/sphinx_read-0450", "core/sphinx_read_snippets/sphinx_read-0451",
        "core/sphinx_read_snippets/sphinx_read-0452", "core/sphinx_read_snippets/sphinx_read-0453",
        "core/sphinx_read_snippets/sphinx_read-0454", "core/sphinx_read_snippets/sphinx_read-0455",
        "core/sphinx_read_snippets/sphinx_read-0456", "core/sphinx_read_snippets/sphinx_read-0457",
        "core/sphinx_read_snippets/sphinx_read-0458", "core/sphinx_read_snippets/sphinx_read-0459",
        "core/sphinx_read_snippets/sphinx_read-0460", "core/sphinx_read_snippets/sphinx_read-0461",
        "core/sphinx_read_snippets/sphinx_read-0462", "core/sphinx_read_snippets/sphinx_read-0463",
        "core/sphinx_read_snippets/sphinx_read-0464", "core/sphinx_read_snippets/sphinx_read-0465",
        "core/sphinx_read_snippets/sphinx_read-0466", "core/sphinx_read_snippets/sphinx_read-0467",
        "core/sphinx_read_snippets/sphinx_read-0468", "core/sphinx_read_snippets/sphinx_read-0469",
        "core/sphinx_read_snippets/sphinx_read-0470", "core/sphinx_read_snippets/sphinx_read-0471",
        "core/sphinx_read_snippets/sphinx_read-0472", "core/sphinx_read_snippets/sphinx_read-0473",
        "core/sphinx_read_snippets/sphinx_read-0474", "core/sphinx_read_snippets/sphinx_read-0475",
        "core/sphinx_read_snippets/sphinx_read-0476", "core/sphinx_read_snippets/sphinx_read-0477",
        "core/sphinx_read_snippets/sphinx_read-0478", "core/sphinx_read_snippets/sphinx_read-0481",
        "core/sphinx_read_snippets/sphinx_read-0482", "core/sphinx_read_snippets/sphinx_read-0483",
        "core/sphinx_read_snippets/sphinx_read-0484", "core/sphinx_read_snippets/sphinx_read-0485",
        "core/sphinx_read_snippets/sphinx_read-0486", "core/sphinx_read_snippets/sphinx_read-0487",
        "core/sphinx_read_snippets/sphinx_read-0488", "core/sphinx_read_snippets/sphinx_read-0489",
        "core/sphinx_read_snippets/sphinx_read-0490", "core/sphinx_read_snippets/sphinx_read-0514",
        "core/sphinx_read_snippets/sphinx_read-0567", "core/sphinx_read_snippets/sphinx_read-0768",
        "core/sphinx_read_snippets/sphinx_read-0769",
    ];

    /// The name, the lines added to `conf.py`, the source and the body.
    //
    // oracle: `S5b/plan5b2/probes/p05_desc.out`, section "Rust rows".
    #[rustfmt::skip]
    const DESC_ROWS: &[(&str, &str, &str, &str)] = &[
        ("f1(a, b)", "maximum_signature_line_length = 1\n",
         ".. py:function:: f1(a, b)\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f1\">\n<span class=\"sig-name descname\"><span class=\"pre\">f1</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em>,</dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f1\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f2(a)", "maximum_signature_line_length = 1\n",
         ".. py:function:: f2(a)\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f2\">\n<span class=\"sig-name descname\"><span class=\"pre\">f2</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>,</dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f2\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f3(a[, b[, c]])", "maximum_signature_line_length = 1\n",
         ".. py:function:: f3(a[, b[, c]])\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f3\">\n<span class=\"sig-name descname\"><span class=\"pre\">f3</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em><span class=\"optional\">[</span>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em><span class=\"optional\">[</span>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em>,<span class=\"optional\">]</span><span class=\"optional\">]</span></dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f3\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f4([a, b])", "maximum_signature_line_length = 1\n",
         ".. py:function:: f4([a, b])\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f4\">\n<span class=\"sig-name descname\"><span class=\"pre\">f4</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em>,<span class=\"optional\">]</span></dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f4\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f5([a], b)", "maximum_signature_line_length = 1\n",
         ".. py:function:: f5([a], b)\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f5\">\n<span class=\"sig-name descname\"><span class=\"pre\">f5</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>,<span class=\"optional\">]</span></dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em>,</dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f5\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f6[T, U](x)", "maximum_signature_line_length = 1\n",
         ".. py:function:: f6[T, U](x)\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f6\">\n<span class=\"sig-name descname\"><span class=\"pre\">f6</span></span><span class=\"sig-paren\">[</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">T</span></span></em>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">U</span></span></em>,</dd>\n</dl>\n\n<span class=\"sig-paren\">]</span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">x</span></span></em>,</dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f6\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("g(a, b[, c])", "maximum_signature_line_length = 1\n",
         ".. py:function:: g(a, b[, c])\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"g\">\n<span class=\"sig-name descname\"><span class=\"pre\">g</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em><span class=\"optional\">[</span>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em>,<span class=\"optional\">]</span></dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#g\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("g1([a, ]b, c[, d])", "maximum_signature_line_length = 1\n",
         ".. py:function:: g1([a, ]b, c[, d])\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"g1\">\n<span class=\"sig-name descname\"><span class=\"pre\">g1</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>,<span class=\"optional\">]</span></dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em><span class=\"optional\">[</span>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">d</span></span></em>,<span class=\"optional\">]</span></dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#g1\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("h([a[, b]], c)", "maximum_signature_line_length = 1\n",
         ".. py:function:: h([a[, b]], c)\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"h\">\n<span class=\"sig-name descname\"><span class=\"pre\">h</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>,<span class=\"optional\">[</span></dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em>,<span class=\"optional\">]</span><span class=\"optional\">]</span></dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em>,</dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#h\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f7(a) single-line-parameter-list", "maximum_signature_line_length = 1\n",
         ".. py:function:: f7(a)\n   :single-line-parameter-list:\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f7\">\n<span class=\"sig-name descname\"><span class=\"pre\">f7</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f7\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("K[T](x) single-line-type-parameter-list", "maximum_signature_line_length = 1\n",
         ".. py:class:: K[T](x)\n   :single-line-type-parameter-list:\n",
         "<dl class=\"py class\">\n<dt class=\"sig sig-object py\" id=\"K\">\n<span class=\"property\"><span class=\"k\"><span class=\"pre\">class</span></span><span class=\"w\"> </span></span><span class=\"sig-name descname\"><span class=\"pre\">K</span></span><span class=\"sig-paren\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">T</span></span></em><span class=\"sig-paren\">]</span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">x</span></span></em>,</dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#K\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f8()", "maximum_signature_line_length = 1\n",
         ".. py:function:: f8()\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f8\">\n<span class=\"sig-name descname\"><span class=\"pre\">f8</span></span><span class=\"sig-paren\">(</span><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f8\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f9(a: int = 1, *args, b: str = 'x', **kw) -> None", "maximum_signature_line_length = 1\n",
         ".. py:function:: f9(a: int = 1, *args, b: str = 'x', **kw) -> None\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f9\">\n<span class=\"sig-name descname\"><span class=\"pre\">f9</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span><span class=\"p\"><span class=\"pre\">:</span></span><span class=\"w\"> </span><span class=\"n\"><span class=\"pre\">int</span></span><span class=\"w\"> </span><span class=\"o\"><span class=\"pre\">=</span></span><span class=\"w\"> </span><span class=\"default_value\"><span class=\"pre\">1</span></span></em>,</dd>\n<dd><em class=\"sig-param\"><span class=\"o\"><span class=\"pre\">*</span></span><span class=\"n\"><span class=\"pre\">args</span></span></em>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span><span class=\"p\"><span class=\"pre\">:</span></span><span class=\"w\"> </span><span class=\"n\"><span class=\"pre\">str</span></span><span class=\"w\"> </span><span class=\"o\"><span class=\"pre\">=</span></span><span class=\"w\"> </span><span class=\"default_value\"><span class=\"pre\">'x'</span></span></em>,</dd>\n<dd><em class=\"sig-param\"><span class=\"o\"><span class=\"pre\">**</span></span><span class=\"n\"><span class=\"pre\">kw</span></span></em>,</dd>\n</dl>\n\n<span class=\"sig-paren\">)</span> <span class=\"sig-return\"><span class=\"sig-return-icon\">&#x2192;</span> <span class=\"sig-return-typehint\"><span class=\"pre\">None</span></span></span><a class=\"headerlink\" href=\"#f9\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f1(a, b)", "maximum_signature_line_length = 1\npython_trailing_comma_in_multi_line_signatures = False\n",
         ".. py:function:: f1(a, b)\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f1\">\n<span class=\"sig-name descname\"><span class=\"pre\">f1</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em></dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f1\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f2(a)", "maximum_signature_line_length = 1\npython_trailing_comma_in_multi_line_signatures = False\n",
         ".. py:function:: f2(a)\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f2\">\n<span class=\"sig-name descname\"><span class=\"pre\">f2</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em></dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f2\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f3(a[, b[, c]])", "maximum_signature_line_length = 1\npython_trailing_comma_in_multi_line_signatures = False\n",
         ".. py:function:: f3(a[, b[, c]])\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f3\">\n<span class=\"sig-name descname\"><span class=\"pre\">f3</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em><span class=\"optional\">[</span>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em><span class=\"optional\">[</span>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em>,<span class=\"optional\">]</span><span class=\"optional\">]</span></dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f3\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f4([a, b])", "maximum_signature_line_length = 1\npython_trailing_comma_in_multi_line_signatures = False\n",
         ".. py:function:: f4([a, b])\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f4\">\n<span class=\"sig-name descname\"><span class=\"pre\">f4</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em><span class=\"optional\">]</span></dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f4\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f5([a], b)", "maximum_signature_line_length = 1\npython_trailing_comma_in_multi_line_signatures = False\n",
         ".. py:function:: f5([a], b)\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f5\">\n<span class=\"sig-name descname\"><span class=\"pre\">f5</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>,<span class=\"optional\">]</span></dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em></dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f5\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f6[T, U](x)", "maximum_signature_line_length = 1\npython_trailing_comma_in_multi_line_signatures = False\n",
         ".. py:function:: f6[T, U](x)\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f6\">\n<span class=\"sig-name descname\"><span class=\"pre\">f6</span></span><span class=\"sig-paren\">[</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">T</span></span></em>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">U</span></span></em></dd>\n</dl>\n\n<span class=\"sig-paren\">]</span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">x</span></span></em></dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f6\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("g(a, b[, c])", "maximum_signature_line_length = 1\npython_trailing_comma_in_multi_line_signatures = False\n",
         ".. py:function:: g(a, b[, c])\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"g\">\n<span class=\"sig-name descname\"><span class=\"pre\">g</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em><span class=\"optional\">[</span>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em><span class=\"optional\">]</span></dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#g\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("g1([a, ]b, c[, d])", "maximum_signature_line_length = 1\npython_trailing_comma_in_multi_line_signatures = False\n",
         ".. py:function:: g1([a, ]b, c[, d])\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"g1\">\n<span class=\"sig-name descname\"><span class=\"pre\">g1</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>,<span class=\"optional\">]</span></dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em><span class=\"optional\">[</span>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">d</span></span></em><span class=\"optional\">]</span></dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#g1\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("h([a[, b]], c)", "maximum_signature_line_length = 1\npython_trailing_comma_in_multi_line_signatures = False\n",
         ".. py:function:: h([a[, b]], c)\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"h\">\n<span class=\"sig-name descname\"><span class=\"pre\">h</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>,<span class=\"optional\">[</span></dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em>,<span class=\"optional\">]</span><span class=\"optional\">]</span></dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em></dd>\n</dl>\n\n<span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#h\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f3(a[, b[, c]])", "",
         ".. py:function:: f3(a[, b[, c]])\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f3\">\n<span class=\"sig-name descname\"><span class=\"pre\">f3</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em><span class=\"optional\">[</span>, <em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em><span class=\"optional\">[</span>, <em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em><span class=\"optional\">]</span><span class=\"optional\">]</span><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f3\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f4([a, b])", "",
         ".. py:function:: f4([a, b])\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f4\">\n<span class=\"sig-name descname\"><span class=\"pre\">f4</span></span><span class=\"sig-paren\">(</span><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>, <em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em><span class=\"optional\">]</span><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f4\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f5([a], b)", "",
         ".. py:function:: f5([a], b)\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f5\">\n<span class=\"sig-name descname\"><span class=\"pre\">f5</span></span><span class=\"sig-paren\">(</span><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>, <span class=\"optional\">]</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f5\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("f6[T, U](x)", "",
         ".. py:function:: f6[T, U](x)\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f6\">\n<span class=\"sig-name descname\"><span class=\"pre\">f6</span></span><span class=\"sig-paren\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">T</span></span></em>, <em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">U</span></span></em><span class=\"sig-paren\">]</span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">x</span></span></em><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f6\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("g(a, b[, c])", "",
         ".. py:function:: g(a, b[, c])\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"g\">\n<span class=\"sig-name descname\"><span class=\"pre\">g</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>, <em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em><span class=\"optional\">[</span>, <em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em><span class=\"optional\">]</span><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#g\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("g1([a, ]b, c[, d])", "",
         ".. py:function:: g1([a, ]b, c[, d])\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"g1\">\n<span class=\"sig-name descname\"><span class=\"pre\">g1</span></span><span class=\"sig-paren\">(</span><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>, <span class=\"optional\">]</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em>, <em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em><span class=\"optional\">[</span>, <em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">d</span></span></em><span class=\"optional\">]</span><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#g1\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("h([a[, b]], c)", "",
         ".. py:function:: h([a[, b]], c)\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"h\">\n<span class=\"sig-name descname\"><span class=\"pre\">h</span></span><span class=\"sig-paren\">(</span><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>, <span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em>, <span class=\"optional\">]</span><span class=\"optional\">]</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#h\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("permalinks off", "html_permalinks = False\n",
         ".. py:function:: f(x)\n\n   Text.\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f\">\n<span class=\"sig-name descname\"><span class=\"pre\">f</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">x</span></span></em><span class=\"sig-paren\">)</span></dt>\n<dd><p>Text.</p>\n</dd></dl>\n\n"),
        ("no-index: no id, no permalink", "",
         ".. py:function:: f(x)\n   :no-index:\n\n   Text.\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\">\n<span class=\"sig-name descname\"><span class=\"pre\">f</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">x</span></span></em><span class=\"sig-paren\">)</span></dt>\n<dd><p>Text.</p>\n</dd></dl>\n\n"),
        ("describe: runs of spaces are protected", "",
         ".. describe:: a  b   c <d> & \"e\"\n\n   Body.\n",
         "<dl class=\"describe\">\n<dt class=\"sig sig-object\">\n<span class=\"sig-name descname\"><span class=\"pre\">a</span>&#160; <span class=\"pre\">b</span>&#160;&#160; <span class=\"pre\">c</span> <span class=\"pre\">&lt;d&gt;</span> <span class=\"pre\">&amp;</span> <span class=\"pre\">&quot;e&quot;</span></span></dt>\n<dd><p>Body.</p>\n</dd></dl>\n\n"),
        ("class with a method and an attribute", "",
         ".. py:class:: Outer(x)\n\n   Doc.\n\n   .. py:method:: run(self, n=1)\n\n      Method doc.\n\n   .. py:attribute:: name\n      :type: str\n      :value: 'x'\n",
         "<dl class=\"py class\">\n<dt class=\"sig sig-object py\" id=\"Outer\">\n<span class=\"property\"><span class=\"k\"><span class=\"pre\">class</span></span><span class=\"w\"> </span></span><span class=\"sig-name descname\"><span class=\"pre\">Outer</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">x</span></span></em><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#Outer\" title=\"Link to this definition\">¶</a></dt>\n<dd><p>Doc.</p>\n<dl class=\"py method\">\n<dt class=\"sig sig-object py\" id=\"Outer.run\">\n<span class=\"sig-name descname\"><span class=\"pre\">run</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">self</span></span></em>, <em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">n</span></span><span class=\"o\"><span class=\"pre\">=</span></span><span class=\"default_value\"><span class=\"pre\">1</span></span></em><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#Outer.run\" title=\"Link to this definition\">¶</a></dt>\n<dd><p>Method doc.</p>\n</dd></dl>\n\n<dl class=\"py attribute\">\n<dt class=\"sig sig-object py\" id=\"Outer.name\">\n<span class=\"sig-name descname\"><span class=\"pre\">name</span></span><span class=\"property\"><span class=\"p\"><span class=\"pre\">:</span></span><span class=\"w\"> </span><span class=\"pre\">str</span></span><span class=\"property\"><span class=\"w\"> </span><span class=\"p\"><span class=\"pre\">=</span></span><span class=\"w\"> </span><span class=\"pre\">'x'</span></span><a class=\"headerlink\" href=\"#Outer.name\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n</dd></dl>\n\n"),
        ("two signatures in one description", "",
         ".. py:function:: one(a)\n                 two(b)\n\n   Shared.\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"one\">\n<span class=\"sig-name descname\"><span class=\"pre\">one</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#one\" title=\"Link to this definition\">¶</a></dt>\n<dt class=\"sig sig-object py\" id=\"two\">\n<span class=\"sig-name descname\"><span class=\"pre\">two</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#two\" title=\"Link to this definition\">¶</a></dt>\n<dd><p>Shared.</p>\n</dd></dl>\n\n"),
        ("module prefix and return annotation", "",
         ".. py:function:: mymod.func(a, b=1) -> list[int]\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"mymod.func\">\n<span class=\"sig-prename descclassname\"><span class=\"pre\">mymod.</span></span><span class=\"sig-name descname\"><span class=\"pre\">func</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>, <em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span><span class=\"o\"><span class=\"pre\">=</span></span><span class=\"default_value\"><span class=\"pre\">1</span></span></em><span class=\"sig-paren\">)</span> <span class=\"sig-return\"><span class=\"sig-return-icon\">&#x2192;</span> <span class=\"sig-return-typehint\"><span class=\"pre\">list</span><span class=\"p\"><span class=\"pre\">[</span></span><span class=\"pre\">int</span><span class=\"p\"><span class=\"pre\">]</span></span></span></span><a class=\"headerlink\" href=\"#mymod.func\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("async, classmethod, staticmethod, property, decorator", "",
         ".. py:function:: co()\n   :async:\n\n.. py:classmethod:: K.make()\n\n.. py:staticmethod:: K.util()\n\n.. py:property:: K.size\n   :type: int\n\n.. py:decorator:: deco(arg)\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"co\">\n<span class=\"property\"><span class=\"k\"><span class=\"pre\">async</span></span><span class=\"w\"> </span></span><span class=\"sig-name descname\"><span class=\"pre\">co</span></span><span class=\"sig-paren\">(</span><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#co\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n<dl class=\"py method\">\n<dt class=\"sig sig-object py\" id=\"K.make\">\n<span class=\"property\"><span class=\"k\"><span class=\"pre\">classmethod</span></span><span class=\"w\"> </span></span><span class=\"sig-prename descclassname\"><span class=\"pre\">K.</span></span><span class=\"sig-name descname\"><span class=\"pre\">make</span></span><span class=\"sig-paren\">(</span><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#K.make\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n<dl class=\"py method\">\n<dt class=\"sig sig-object py\" id=\"K.util\">\n<span class=\"property\"><span class=\"k\"><span class=\"pre\">static</span></span><span class=\"w\"> </span></span><span class=\"sig-prename descclassname\"><span class=\"pre\">K.</span></span><span class=\"sig-name descname\"><span class=\"pre\">util</span></span><span class=\"sig-paren\">(</span><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#K.util\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n<dl class=\"py property\">\n<dt class=\"sig sig-object py\" id=\"K.size\">\n<span class=\"property\"><span class=\"k\"><span class=\"pre\">property</span></span><span class=\"w\"> </span></span><span class=\"sig-prename descclassname\"><span class=\"pre\">K.</span></span><span class=\"sig-name descname\"><span class=\"pre\">size</span></span><span class=\"property\"><span class=\"p\"><span class=\"pre\">:</span></span><span class=\"w\"> </span><span class=\"pre\">int</span></span><a class=\"headerlink\" href=\"#K.size\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"deco\">\n<span class=\"sig-prename descclassname\"><span class=\"pre\">&#64;</span></span><span class=\"sig-name descname\"><span class=\"pre\">deco</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">arg</span></span></em><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#deco\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("positional-only and keyword-only separators", "",
         ".. py:function:: f(a, /, b, *, c)\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f\">\n<span class=\"sig-name descname\"><span class=\"pre\">f</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>, <em class=\"sig-param\"><span class=\"positional-only-separator o\"><abbr title=\"Positional-only parameter separator (PEP 570)\"><span class=\"pre\">/</span></abbr></span></em>, <em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em>, <em class=\"sig-param\"><span class=\"keyword-only-separator o\"><abbr title=\"Keyword-only parameters separator (PEP 3102)\"><span class=\"pre\">*</span></abbr></span></em>, <em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("type parameters", "",
         ".. py:class:: C[T, *Ts, **P]\n\n.. py:function:: f[T: int = bool](x: T) -> T\n",
         "<dl class=\"py class\">\n<dt class=\"sig sig-object py\" id=\"C\">\n<span class=\"property\"><span class=\"k\"><span class=\"pre\">class</span></span><span class=\"w\"> </span></span><span class=\"sig-name descname\"><span class=\"pre\">C</span></span><span class=\"sig-paren\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">T</span></span></em>, <em class=\"sig-param\"><span class=\"o\"><span class=\"pre\">*</span></span><span class=\"n\"><span class=\"pre\">Ts</span></span></em>, <em class=\"sig-param\"><span class=\"o\"><span class=\"pre\">**</span></span><span class=\"n\"><span class=\"pre\">P</span></span></em><span class=\"sig-paren\">]</span><a class=\"headerlink\" href=\"#C\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f\">\n<span class=\"sig-name descname\"><span class=\"pre\">f</span></span><span class=\"sig-paren\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">T</span></span><span class=\"p\"><span class=\"pre\">:</span></span><span class=\"w\"> </span><span class=\"n\"><span class=\"pre\">int</span></span><span class=\"w\"> </span><span class=\"o\"><span class=\"pre\">=</span></span><span class=\"w\"> </span><span class=\"default_value\"><span class=\"pre\">bool</span></span></em><span class=\"sig-paren\">]</span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">x</span></span><span class=\"p\"><span class=\"pre\">:</span></span><span class=\"w\"> </span><span class=\"n\"><span class=\"pre\">T</span></span></em><span class=\"sig-paren\">)</span> <span class=\"sig-return\"><span class=\"sig-return-icon\">&#x2192;</span> <span class=\"sig-return-typehint\"><span class=\"pre\">T</span></span></span><a class=\"headerlink\" href=\"#f\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("literal numbers and strings in annotations", "",
         ".. py:function:: f(x: Literal[1, 'a', -2.5] = 0x10) -> Literal[\"s\"]\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f\">\n<span class=\"sig-name descname\"><span class=\"pre\">f</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">x</span></span><span class=\"p\"><span class=\"pre\">:</span></span><span class=\"w\"> </span><span class=\"n\"><span class=\"pre\">Literal</span><span class=\"p\"><span class=\"pre\">[</span></span><span class=\"m\"><span class=\"pre\">1</span></span><span class=\"p\"><span class=\"pre\">,</span></span><span class=\"w\"> </span><span class=\"s\"><span class=\"pre\">'a'</span></span><span class=\"p\"><span class=\"pre\">,</span></span><span class=\"w\"> </span><span class=\"p\"><span class=\"pre\">-</span></span><span class=\"pre\">2.5</span><span class=\"p\"><span class=\"pre\">]</span></span></span><span class=\"w\"> </span><span class=\"o\"><span class=\"pre\">=</span></span><span class=\"w\"> </span><span class=\"default_value\"><span class=\"pre\">0x10</span></span></em><span class=\"sig-paren\">)</span> <span class=\"sig-return\"><span class=\"sig-return-icon\">&#x2192;</span> <span class=\"sig-return-typehint\"><span class=\"pre\">Literal</span><span class=\"p\"><span class=\"pre\">[</span></span><span class=\"s\"><span class=\"pre\">'s'</span></span><span class=\"p\"><span class=\"pre\">]</span></span></span></span><a class=\"headerlink\" href=\"#f\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("data and exception", "",
         ".. py:data:: LIMIT\n   :type: int\n   :value: 10\n\n.. py:exception:: Boom(msg)\n",
         "<dl class=\"py data\">\n<dt class=\"sig sig-object py\" id=\"LIMIT\">\n<span class=\"sig-name descname\"><span class=\"pre\">LIMIT</span></span><span class=\"property\"><span class=\"p\"><span class=\"pre\">:</span></span><span class=\"w\"> </span><span class=\"pre\">int</span></span><span class=\"property\"><span class=\"w\"> </span><span class=\"p\"><span class=\"pre\">=</span></span><span class=\"w\"> </span><span class=\"pre\">10</span></span><a class=\"headerlink\" href=\"#LIMIT\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n<dl class=\"py exception\">\n<dt class=\"sig sig-object py\" id=\"Boom\">\n<span class=\"property\"><span class=\"k\"><span class=\"pre\">exception</span></span><span class=\"w\"> </span></span><span class=\"sig-name descname\"><span class=\"pre\">Boom</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">msg</span></span></em><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#Boom\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n"),
        ("std option: two names, an argument", "",
         ".. option:: -f FILE, --file=FILE\n\n   Use the file.\n",
         "<dl class=\"std option\">\n<dt class=\"sig sig-object std\" id=\"cmdoption-f\">\n<span id=\"cmdoption-file\"></span><span class=\"sig-name descname\"><span class=\"pre\">-f</span></span><span class=\"sig-prename descclassname\"> <span class=\"pre\">FILE</span></span><span class=\"sig-prename descclassname\"><span class=\"pre\">,</span> </span><span class=\"sig-name descname\"><span class=\"pre\">--file</span></span><span class=\"sig-prename descclassname\"><span class=\"pre\">=FILE</span></span><a class=\"headerlink\" href=\"#cmdoption-f\" title=\"Link to this definition\">¶</a></dt>\n<dd><p>Use the file.</p>\n</dd></dl>\n\n"),
        ("std option under a program", "",
         ".. program:: tool\n\n.. option:: -v\n\n   Verbose.\n",
         "<dl class=\"std option\">\n<dt class=\"sig sig-object std\" id=\"cmdoption-tool-v\">\n<span class=\"sig-name descname\"><span class=\"pre\">-v</span></span><span class=\"sig-prename descclassname\"></span><a class=\"headerlink\" href=\"#cmdoption-tool-v\" title=\"Link to this definition\">¶</a></dt>\n<dd><p>Verbose.</p>\n</dd></dl>\n\n"),
        ("envvar", "",
         ".. envvar:: MY_VAR\n\n   Text.\n",
         "<dl class=\"std envvar\">\n<dt class=\"sig sig-object std\" id=\"envvar-MY_VAR\">\n<span class=\"sig-name descname\"><span class=\"pre\">MY_VAR</span></span><a class=\"headerlink\" href=\"#envvar-MY_VAR\" title=\"Link to this definition\">¶</a></dt>\n<dd><p>Text.</p>\n</dd></dl>\n\n"),
        ("confval with type and default", "",
         ".. confval:: my_value\n   :type: ``int``\n   :default: ``3``\n\n   Text.\n",
         "<dl class=\"std confval\">\n<dt class=\"sig sig-object std\" id=\"confval-my_value\">\n<span class=\"sig-name descname\"><span class=\"pre\">my_value</span></span><a class=\"headerlink\" href=\"#confval-my_value\" title=\"Link to this definition\">¶</a></dt>\n<dd><dl class=\"field-list\">\n<dt class=\"field-odd\">Type<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><code class=\"docutils literal notranslate\"><span class=\"pre\">int</span></code></dd>\n<dt class=\"field-even\">Default<span class=\"colon\">:</span></dt>\n<dd class=\"field-even\"><code class=\"docutils literal notranslate\"><span class=\"pre\">3</span></code></dd>\n</dl>\n<p>Text.</p>\n</dd></dl>\n\n"),
        ("docfields", "",
         ".. py:function:: f(a, b)\n\n   Intro.\n\n   :param a: first\n   :type a: int\n   :param str b: second\n   :returns: a thing\n   :rtype: bool\n   :raises ValueError: when bad\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f\">\n<span class=\"sig-name descname\"><span class=\"pre\">f</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>, <em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f\" title=\"Link to this definition\">¶</a></dt>\n<dd><p>Intro.</p>\n<dl class=\"field-list simple\">\n<dt class=\"field-odd\">Parameters<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><ul class=\"simple\">\n<li><p><strong>a</strong> (<em>int</em>) -- first</p></li>\n<li><p><strong>b</strong> (<em>str</em>) -- second</p></li>\n</ul>\n</dd>\n<dt class=\"field-even\">Returns<span class=\"colon\">:</span></dt>\n<dd class=\"field-even\"><p>a thing</p>\n</dd>\n<dt class=\"field-odd\">Return type<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p>bool</p>\n</dd>\n<dt class=\"field-even\">Raises<span class=\"colon\">:</span></dt>\n<dd class=\"field-even\"><p><strong>ValueError</strong> -- when bad</p>\n</dd>\n</dl>\n</dd></dl>\n\n"),
        ("one param docfield and a custom field", "",
         ".. py:function:: f(a)\n\n   :param a: only\n   :meta private:\n   :custom: kept\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"f\">\n<span class=\"sig-name descname\"><span class=\"pre\">f</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#f\" title=\"Link to this definition\">¶</a></dt>\n<dd><dl class=\"field-list simple\">\n<dt class=\"field-odd\">Parameters<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><p><strong>a</strong> -- only</p>\n</dd>\n<dt class=\"field-even\">Custom<span class=\"colon\">:</span></dt>\n<dd class=\"field-even\"><p>kept</p>\n</dd>\n</dl>\n</dd></dl>\n\n"),
        ("content with a list and a nested description", "",
         ".. py:class:: A\n\n   - one\n   - two\n\n   .. py:class:: B\n\n      Inner.\n",
         "<dl class=\"py class\">\n<dt class=\"sig sig-object py\" id=\"A\">\n<span class=\"property\"><span class=\"k\"><span class=\"pre\">class</span></span><span class=\"w\"> </span></span><span class=\"sig-name descname\"><span class=\"pre\">A</span></span><a class=\"headerlink\" href=\"#A\" title=\"Link to this definition\">¶</a></dt>\n<dd><ul class=\"simple\">\n<li><p>one</p></li>\n<li><p>two</p></li>\n</ul>\n<dl class=\"py class\">\n<dt class=\"sig sig-object py\" id=\"A.B\">\n<span class=\"property\"><span class=\"k\"><span class=\"pre\">class</span></span><span class=\"w\"> </span></span><span class=\"sig-name descname\"><span class=\"pre\">B</span></span><a class=\"headerlink\" href=\"#A.B\" title=\"Link to this definition\">¶</a></dt>\n<dd><p>Inner.</p>\n</dd></dl>\n\n</dd></dl>\n\n"),
        ("signature with a class and a name on the directive", "",
         ".. py:function:: f(x)\n   :module: pkg.mod\n\n   Text.\n",
         "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"pkg.mod.f\">\n<span class=\"sig-prename descclassname\"><span class=\"pre\">pkg.mod.</span></span><span class=\"sig-name descname\"><span class=\"pre\">f</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">x</span></span></em><span class=\"sig-paren\">)</span><a class=\"headerlink\" href=\"#pkg.mod.f\" title=\"Link to this definition\">¶</a></dt>\n<dd><p>Text.</p>\n</dd></dl>\n\n"),
    ];

    const MULTI_LINE: &str = "maximum_signature_line_length = 1\n";
    const NO_TRAILING_COMMA: &str = "python_trailing_comma_in_multi_line_signatures = False\n";

    /// Signatures `DESC_ROWS` does not hold: the text between the name and
    /// the permalink in the notation of [`expand`], over several lines, the
    /// same without a trailing comma, and on one line.
    //
    // oracle: `S5b/t21/probe_shapes.out`. In the last one the number of
    // parameters left at a level goes below zero.
    const SHAPES: [(&str, &str, &str, &str); 4] = [
        (
            "j(a[, b], c)",
            "(NLNL<dl>NL<dd>{a},[</dd>NL<dd>{b},]</dd>NL<dd>{c},</dd>NL</dl>NLNL)",
            "(NLNL<dl>NL<dd>{a},[</dd>NL<dd>{b},]</dd>NL<dd>{c}</dd>NL</dl>NLNL)",
            "({a}, [{b}, ]{c})",
        ),
        (
            "i([a[, b]])",
            "(NLNL<dl>NL<dd>[{a}[,</dd>NL<dd>{b},]]</dd>NL</dl>NLNL)",
            "(NLNL<dl>NL<dd>[{a}[,</dd>NL<dd>{b},]]</dd>NL</dl>NLNL)",
            "([{a}[, {b}]])",
        ),
        (
            "m[T]()",
            "<[>NLNL<dl>NL<dd>{T},</dd>NL</dl>NLNL<]>()",
            "<[>NLNL<dl>NL<dd>{T}</dd>NL</dl>NLNL<]>()",
            "<[>{T}<]>()",
        ),
        (
            "n([a[, b], c])",
            "(NLNL<dl>NL<dd>[{a},</dd>NL[,</dd>NL<dd>{b},]<dd>{c}]</dd>NL</dl>NLNL)",
            "(NLNL<dl>NL<dd>[{a},</dd>NL[,</dd>NL<dd>{b},]<dd>{c}]</dd>NL</dl>NLNL)",
            "([{a}[, {b}], {c}])",
        ),
    ];

    /// `{x}` is a parameter, `[` and `]` the brackets of an optional group,
    /// `(`, `)`, `<[>` and `<]>` those of a list, `NL` a newline.
    fn expand(shape: &str) -> String {
        const TOKENS: [(&str, &str); 9] = [
            ("NL", "\n"),
            ("<[>", "<span class=\"sig-paren\">[</span>"),
            ("<]>", "<span class=\"sig-paren\">]</span>"),
            ("(", "<span class=\"sig-paren\">(</span>"),
            (")", "<span class=\"sig-paren\">)</span>"),
            ("[", "<span class=\"optional\">[</span>"),
            ("]", "<span class=\"optional\">]</span>"),
            (
                "{",
                "<em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">",
            ),
            ("}", "</span></span></em>"),
        ];
        let mut out = String::new();
        let mut rest = shape;
        while let Some(first) = rest.chars().next() {
            let token = TOKENS.iter().find(|(token, _)| rest.starts_with(token));
            match token {
                Some((token, html)) => {
                    out.push_str(html);
                    rest = &rest[token.len()..];
                }
                None => {
                    out.push(first);
                    rest = &rest[first.len_utf8()..];
                }
            }
        }
        out
    }

    fn body_of(rst: &str, conf: &str) -> String {
        translate_source(rst, conf).unwrap().output.body
    }

    #[test]
    fn desc_cases() {
        let mismatches = mismatches(&DESC_CASES);
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    #[test]
    fn desc_rows() {
        for (name, conf, rst, body) in DESC_ROWS {
            assert_eq!(body_of(rst, conf), *body, "{name}, {conf:?}");
        }
        let no_trailing_comma = format!("{MULTI_LINE}{NO_TRAILING_COMMA}");
        for (signature, multi_line, without_comma, one_line) in SHAPES {
            let name = &signature[..1];
            for (conf, shape) in [
                (MULTI_LINE, multi_line),
                (&no_trailing_comma, without_comma),
                ("", one_line),
            ] {
                let expected = format!(
                    "<dl class=\"py function\">\n<dt class=\"sig sig-object py\" id=\"{name}\">\n<span class=\"sig-name descname\"><span class=\"pre\">{name}</span></span>{}<a class=\"headerlink\" href=\"#{name}\" title=\"Link to this definition\">¶</a></dt>\n<dd></dd></dl>\n\n",
                    expand(shape)
                );
                let body = body_of(&format!(".. py:function:: {signature}\n"), conf);
                assert_eq!(body, expected, "{signature}, {conf:?}");
            }
        }
    }

    /// The icon of a permalink is not encoded.
    //
    // oracle: `S5b/t21/probe_shapes.out`, "permalink icon".
    #[test]
    fn the_permalink_icon_is_markup() {
        let body = body_of(
            ".. py:function:: f(x)\n",
            "html_permalinks_icon = '<b>&</b>'\n",
        );
        let link = "<a class=\"headerlink\" href=\"#f\" title=\"Link to this definition\"><b>&</b></a></dt>\n";
        assert!(body.contains(link), "{body}");
    }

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

    fn with_int(mut node: Node, key: &'static str, value: i64) -> Node {
        node.set(key, AttrValue::Int(value));
        node
    }

    fn text(text: &str) -> Node {
        Node::text_node(text, Span::ZERO)
    }

    fn body(node: Node) -> String {
        let translated = translate_tree(elem("document", vec![node])).unwrap();
        assert_eq!(translated.records, []);
        translated.output.body
    }

    fn parameter(name: &str) -> Node {
        let name = classed(elem("desc_sig_name", vec![text(name)]), &["n"]);
        elem("desc_parameter", vec![name])
    }

    /// Hand-built trees. Whether a source builds each is not claimed here.
    //
    // oracle: `S5b/t21/probe_handbuilt.out`.
    #[test]
    fn hand_built_rows() {
        let sig = |child| classed(elem("desc_signature", vec![child]), &["sig", "sig-object"]);
        let named = |ids: &[&str]| {
            let name = elem("desc_name", vec![text("f")]);
            with_ids(sig(classed(name, &["sig-name", "descname"])), ids)
        };
        let plain = |name| with_int(parameter(name), "noemph", 1);
        let list = elem("desc_parameterlist", vec![plain("a"), plain("b")]);
        let list = with_int(list, "multi_line_parameter_list", 0);
        let parameter = with_ids(classed(parameter("a"), &["pc"]), &["pid"]);
        let lines = elem("desc_parameterlist", vec![parameter]);
        let lines = with_ids(classed(lines, &["pl"]), &["plid"]);
        let lines = with_int(lines, "multi_line_parameter_list", 1);
        let lines = with_int(lines, "multi_line_trailing_comma", 1);
        let content = elem("desc_content", vec![elem("paragraph", vec![text("Text.")])]);
        let content = with_ids(classed(content, &["cc"]), &["c1", "c2"]);
        let desc = classed(elem("desc", vec![content]), &["py", "class"]);
        let x = |kind| elem(kind, vec![text("x")]);
        let rows = [
            (
                with_int(named(&["f"]), "is_multiline", 1),
                "<dt class=\"sig sig-object\" id=\"f\">\n<span class=\"sig-name descname\"><span class=\"pre\">f</span></span></dt>\n",
            ),
            (
                with_int(named(&["f"]), "is_multiline", 0),
                "<dt class=\"sig sig-object\" id=\"f\">\n<span class=\"sig-name descname\"><span class=\"pre\">f</span></span><a class=\"headerlink\" href=\"#f\" title=\"Link to this definition\">¶</a></dt>\n",
            ),
            (
                named(&["f", "g"]),
                "<dt class=\"sig sig-object\" id=\"f\">\n<span id=\"g\"></span><span class=\"sig-name descname\"><span class=\"pre\">f</span></span><a class=\"headerlink\" href=\"#f\" title=\"Link to this definition\">¶</a></dt>\n",
            ),
            (
                sig(list),
                "<dt class=\"sig sig-object\">\n<span class=\"sig-paren\">(</span><span class=\"n\"><span class=\"pre\">a</span></span>, <span class=\"n\"><span class=\"pre\">b</span></span><span class=\"sig-paren\">)</span></dt>\n",
            ),
            (
                sig(lines),
                "<dt class=\"sig sig-object\">\n<span class=\"sig-paren\">(</span>\n\n<dl class=\"pl\" id=\"plid\">\n<dd class=\"pc\" id=\"pid\"><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span></em>,</dd>\n</dl>\n\n<span class=\"sig-paren\">)</span></dt>\n",
            ),
            (
                with_ids(desc, &["d1", "d2"]),
                "<dl class=\"py class\" id=\"d1\">\n<span id=\"d2\"></span><dd class=\"cc\" id=\"c1\"><span id=\"c2\"></span><p>Text.</p>\n</dd></dl>\n\n",
            ),
            (
                classed(x("desc_annotation"), &["ann"]),
                "<span class=\"ann property\">x</span>",
            ),
            (
                with_ids(classed(x("desc_returns"), &["r"]), &["rid"]),
                " <span class=\"sig-return\"><span class=\"sig-return-icon\">&#x2192;</span> <span class=\"sig-return-typehint\">x</span></span>",
            ),
        ];
        for (node, expected) in rows {
            assert_eq!(body(node), expected);
        }
    }

    /// `[a(x *)], [b], c`, the group of `a` holding a list of its own: the
    /// inner list's state stays for the rest of the outer one, whose groups
    /// end at the level -1. No source builds it. The `*` is no parameter; it
    /// keeps the group index inside the inner list, past which Python raises.
    //
    // oracle: `S5b/t21/probe_nested.out`, section 2.
    #[test]
    fn a_parameter_list_inside_an_optional_parameter() {
        let list = |multi_line, children| {
            let list = elem("desc_parameterlist", children);
            let list = with_int(list, "multi_line_parameter_list", multi_line);
            with_int(list, "multi_line_trailing_comma", multi_line)
        };
        for (outer, inner, expected) in [
            (
                0,
                0,
                "<dt class=\"sig sig-object\">\n<span class=\"sig-paren\">(</span><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">x</span></span></em><span class=\"o\"><span class=\"pre\">*</span></span><span class=\"sig-paren\">)</span></em><span class=\"optional\">]</span><span class=\"optional\">[</span>, <em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em>, <span class=\"optional\">]</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em>, <span class=\"sig-paren\">)</span></dt>\n",
            ),
            (
                0,
                1,
                "<dt class=\"sig sig-object\">\n<span class=\"sig-paren\">(</span><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">x</span></span></em><span class=\"o\"><span class=\"pre\">*</span></span></dl>\n\n<span class=\"sig-paren\">)</span></em><span class=\"optional\">]</span><span class=\"optional\">[</span>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em>,</dd>\n,<span class=\"optional\">]</span><dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em><span class=\"sig-paren\">)</span></dt>\n",
            ),
            (
                1,
                0,
                "<dt class=\"sig sig-object\">\n<span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span><span class=\"sig-paren\">(</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">x</span></span></em><span class=\"o\"><span class=\"pre\">*</span></span><span class=\"sig-paren\">)</span></em><span class=\"optional\">]</span><span class=\"optional\">[</span>, <em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em>, <span class=\"optional\">]</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em>, </dl>\n\n<span class=\"sig-paren\">)</span></dt>\n",
            ),
            (
                1,
                1,
                "<dt class=\"sig sig-object\">\n<span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><span class=\"optional\">[</span><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">a</span></span><span class=\"sig-paren\">(</span>\n\n<dl>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">x</span></span></em><span class=\"o\"><span class=\"pre\">*</span></span></dl>\n\n<span class=\"sig-paren\">)</span></em><span class=\"optional\">]</span><span class=\"optional\">[</span>,</dd>\n<dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">b</span></span></em>,</dd>\n,<span class=\"optional\">]</span><dd><em class=\"sig-param\"><span class=\"n\"><span class=\"pre\">c</span></span></em></dl>\n\n<span class=\"sig-paren\">)</span></dt>\n",
            ),
        ] {
            let star = classed(elem("desc_sig_operator", vec![text("*")]), &["o"]);
            let mut a = parameter("a");
            a.children.push(list(inner, vec![parameter("x"), star]));
            let groups = vec![
                elem("desc_optional", vec![a]),
                elem("desc_optional", vec![parameter("b")]),
                parameter("c"),
            ];
            let signature = elem("desc_signature", vec![list(outer, groups)]);
            let signature = classed(signature, &["sig", "sig-object"]);
            assert_eq!(body(signature), expected, "outer {outer}, inner {inner}");
        }
    }

    /// Python raises an `AttributeError` for the first two and an
    /// `IndexError` for the last; no producer builds them.
    #[test]
    fn trees_python_raises_for_are_written() {
        let mut nested = parameter("a");
        let inner = elem("desc_parameterlist", vec![parameter("x")]);
        nested.children.push(inner);
        let group = elem("desc_optional", vec![nested]);
        for node in [
            parameter("a"),
            elem("desc_optional", vec![parameter("a")]),
            elem("desc_parameterlist", vec![group]),
        ] {
            let body = body(node);
            assert!(body.contains("<em class=\"sig-param\">"), "{body}");
        }
    }
}
