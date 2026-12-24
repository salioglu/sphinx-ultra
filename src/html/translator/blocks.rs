//! Admonitions, topics, sidebars, rubrics and containers, the blocks of
//! Sphinx's own directives, and literal blocks.
//!
//! `B` is `SP/docutils/writers/_html_base.py`, `H5`
//! `SP/docutils/writers/html5_polyglot/__init__.py`, `SX`
//! `SP/sphinx/writers/html5.py`.

use super::escape::push_encoded;
use super::inline::has_class;
use super::tag::Atts;
use super::{attrs, Close, Translator};
use crate::diagnostics::Category;
use crate::doctree::kinds as node_kinds;
use crate::doctree::Node;
use crate::highlight::{highlight_block, parse_highlight_args, HighlightRequest, LineNos};
use crate::rst::SphinxCrash;

/// `admonitionlabels` (`SP/sphinx/locale/__init__.py:228-239`); `None` for
/// the generic admonition, which has a title of its own.
fn admonition_label(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "attention" => "Attention",
        "caution" => "Caution",
        "danger" => "Danger",
        "error" => "Error",
        "hint" => "Hint",
        "important" => "Important",
        "note" => "Note",
        "seealso" => "See also",
        "tip" => "Tip",
        "warning" => "Warning",
        _ => return None,
    })
}

/// `SX:375-404`. Sphinx inserts a title node into a specific admonition; its
/// text is written here. A present but empty `collapsible` gives a `div`
/// with a `summary` (`SX:526-534`).
pub(crate) fn visit_admonition<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let label = admonition_label(node.kind);
    let class = match label {
        Some(_) => format!("admonition {}", node.kind),
        None => "admonition".to_string(),
    };
    let mut atts = Atts::new().class(&class);
    let collapsible = attrs::text(node, "collapsible").unwrap_or_default();
    if collapsible == "open" {
        atts = atts.attr("open", "open");
    }
    let (tag, close) = if collapsible.is_empty() {
        ("div", "</div>\n")
    } else {
        ("details", "</details>\n")
    };
    tr.starttag(node, tag, "\n", atts);
    if let Some(label) = label {
        let tag = if node.get("collapsible").is_some() {
            "summary"
        } else {
            "p"
        };
        tr.body.push_str(&format!(
            "<{tag} class=\"admonition-title\">{label}</{tag}>\n"
        ));
    }
    Ok(Close::Tag(close))
}

/// `H5:365-385`.
pub(crate) fn visit_topic<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    if has_class(node, "contents") {
        let mut atts = Atts::new();
        if tr
            .parent()
            .is_some_and(|parent| parent.kind == node_kinds::DOCUMENT)
        {
            atts = atts.attr("role", "doc-toc");
        }
        tr.starttag(node, "nav", "\n", atts);
        return Ok(Close::Tag("</nav>\n"));
    }
    let atts = Atts::new().classes(&["topic"]);
    let role = if has_class(node, "abstract") {
        "doc-abstract"
    } else if has_class(node, "dedication") {
        "doc-dedication"
    } else {
        tr.starttag(node, "aside", "\n", atts);
        return Ok(Close::Tag("</aside>\n"));
    };
    tr.starttag(node, "div", "\n", atts.attr("role", role));
    Ok(Close::Tag("</div>\n"))
}

/// `H5:353-360`.
pub(crate) fn visit_sidebar<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "aside", "\n", Atts::new().class("sidebar"));
    Ok(Close::Tag("</aside>\n"))
}

/// `B:1612-1623`. Only a sidebar has a subtitle: Sphinx turns docutils'
/// `sectsubtitle_xform` off. Under any other parent its children are printed.
pub(crate) fn visit_subtitle<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    if tr.parent().is_none_or(|parent| parent.kind != "sidebar") {
        return Ok(Close::None);
    }
    let atts = Atts::new().classes(&["sidebar-subtitle"]);
    tr.starttag(node, "p", "", atts);
    Ok(Close::Tag("</p>\n"))
}

/// `SX:580-601`.
pub(crate) fn visit_rubric<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let (tag, close) = match attrs::int(node, "heading-level") {
        Some(1) => ("h1", "</h1>\n"),
        Some(2) => ("h2", "</h2>\n"),
        Some(3) => ("h3", "</h3>\n"),
        Some(4) => ("h4", "</h4>\n"),
        Some(5) => ("h5", "</h5>\n"),
        Some(6) => ("h6", "</h6>\n"),
        _ => {
            if let Some(level) = node.get("heading-level") {
                let level = attrs::py_str(level);
                tr.warn_at_node(
                    format!("unsupported rubric heading level: {level}"),
                    Category::from_parts(Some("html"), None),
                );
            }
            ("p", "</p>\n")
        }
    };
    tr.starttag(node, tag, "", Atts::new().class("rubric"));
    Ok(Close::Tag(close))
}

/// `B:844-848`.
pub(crate) fn visit_compound<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "div", "\n", Atts::new().class("compound"));
    Ok(Close::Tag("</div>\n"))
}

/// `H5:166-182`: a class `ins` or `del`, when it is the only one of the two
/// and there once, becomes the tag.
pub(crate) fn visit_container<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let atts = Atts::new().class("docutils container");
    let classes = &node.attrs.classes;
    let is_tag = |class: &String| matches!(class.as_str(), "ins" | "del");
    let mut tags = (0..classes.len()).filter(|at| is_tag(&classes[*at]));
    let (Some(at), None) = (tags.next(), tags.next()) else {
        tr.starttag(node, "div", "\n", atts);
        return Ok(Close::Tag("</div>\n"));
    };
    let mut shadow = Node::elem(node.kind, node.span);
    shadow.attrs.ids.clone_from(&node.attrs.ids);
    shadow.attrs.classes.clone_from(classes);
    let tag = shadow.attrs.classes.remove(at);
    tr.starttag(&shadow, &tag, "\n", atts);
    Ok(Close::Tag(if tag == "ins" {
        "</ins>\n"
    } else {
        "</del>\n"
    }))
}

/// `SX:317-321`.
pub(crate) fn visit_versionmodified<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let class = attrs::text(node, "type").unwrap_or_default();
    tr.starttag(node, "div", "\n", Atts::new().class(class));
    Ok(Close::Tag("</div>\n"))
}

/// `SX:722-726`.
pub(crate) fn visit_centered<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "p", "\n", Atts::new().class("centered"));
    tr.body.push_str("<strong>");
    Ok(Close::Tag("</strong></p>"))
}

/// `SX:828-832`. Neither the classes nor the ids are printed.
pub(crate) fn visit_hlist<'t>(
    tr: &mut Translator<'t>,
    _node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.body.push_str("<table class=\"hlist\"><tr>");
    Ok(Close::Tag("</tr></table>\n"))
}

/// `SX:834-838`.
pub(crate) fn visit_hlistcol<'t>(
    tr: &mut Translator<'t>,
    _node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.body.push_str("<td>");
    Ok(Close::Tag("</td>"))
}

/// `SX:710-714`.
pub(crate) fn visit_productionlist<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "pre", "\n", Atts::new());
    Ok(Close::Tag("</pre>\n"))
}

/// Whether Sphinx highlights the block (`SX:605`): not one with inline
/// markup, whose text is not its source.
fn highlights(node: &Node) -> bool {
    node.rawsource().unwrap_or("") == node.astext_docutils()
}

/// `SX:604-630`, also of a `doctest_block` (`SX:665-666`).
pub(crate) fn visit_literal_block<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    if !highlights(node) {
        return plain_block(tr, node);
    }
    let language = attrs::text(node, "language").unwrap_or("default");
    let args = attrs::text(node, "highlight_args").and_then(parse_highlight_args);
    // 5b-T38: highlight_options_of(language), the line-number style, the warnings
    let highlighted = highlight_block(&HighlightRequest {
        source: node.rawsource().unwrap_or(""),
        language,
        options: None,
        force: attrs::flag(node, "force"),
        linenos: LineNos::Off,
        args: args.unwrap_or_default(),
    });
    let class = format!("highlight-{language} notranslate");
    tr.starttag(node, "div", "", Atts::new().class(&class));
    tr.body.push_str(&highlighted.html);
    tr.body.push_str("</div>\n");
    Ok(Close::Skip)
}

/// docutils' own `pre` (`B:1307-1315`, `:948-949`).
fn plain_block<'t>(tr: &mut Translator<'t>, node: &'t Node) -> Result<Close, SphinxCrash> {
    let is_code = has_class(node, "code");
    tr.starttag(node, "pre", "", Atts::new().class("literal-block"));
    if node.kind == node_kinds::DOCTEST_BLOCK {
        if is_code {
            tr.body.push_str("<code>");
        }
        return Ok(Close::Tag("\n</pre>\n"));
    }
    if !is_code {
        return Ok(Close::Tag("</pre>\n"));
    }
    if node.children.iter().any(is_line_number) {
        numbered_lines(tr, node)?;
        return Ok(Close::Skip);
    }
    tr.body.push_str("<code>");
    Ok(Close::Tag("</code></pre>\n"))
}

/// A line number docutils puts into a `code` block (`include` with `:code:`
/// and `:number-lines:`).
fn is_line_number(node: &Node) -> bool {
    node.kind == "inline" && node.attrs.classes == ["ln"]
}

/// The lines of a `code` block with line numbers and the end of the block
/// (`H5:249-277`): the numbers are no part of the code, so each closes the
/// `code` before it and opens the one of its line. docutils does not encode
/// the number in the attribute.
fn numbered_lines<'t>(tr: &mut Translator<'t>, node: &'t Node) -> Result<(), SphinxCrash> {
    for (index, child) in node.children.iter().enumerate() {
        let numbered = is_line_number(child);
        match (index, numbered) {
            (0, false) => tr.body.push_str("<code>"),
            (0, true) | (_, false) => {}
            (_, true) => tr.body.push_str("</code>"),
        }
        if numbered {
            let number = child.astext_docutils();
            tr.starttag(child, "small", "", Atts::new());
            push_encoded(&mut tr.body, &number);
            tr.body
                .push_str(&format!("</small><code data-lineno=\"{number}\">"));
        } else {
            tr.walk(child, index)?;
        }
    }
    tr.body.push_str("</code></pre>\n");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctree::{AttrValue, Span};
    use crate::html::translator::golden::{
        mismatches, reference_body, translate_source, translate_tree, translated,
    };

    // oracle: `S5b/plan5b2/probes/p05_census.out`, section B: the built
    // snippet cases whose resolved tree holds only the kinds of `core.rs`,
    // `inline.rs`, `lists.rs` and this file, at least one of this file.
    #[rustfmt::skip]
    const BLOCK_CASES: [&str; 200] = [
        "core/docutils_snippets/docutils-0383", "core/docutils_snippets/docutils-0384",
        "core/docutils_snippets/docutils-0386", "core/docutils_snippets/docutils-0387",
        "core/docutils_snippets/docutils-0388", "core/docutils_snippets/docutils-0389",
        "core/docutils_snippets/docutils-0393", "core/docutils_snippets/docutils-0394",
        "core/docutils_snippets/docutils-0395", "core/docutils_snippets/docutils-0397",
        "core/docutils_snippets/docutils-0398", "core/docutils_snippets/docutils-0399",
        "core/docutils_snippets/docutils-0400", "core/docutils_snippets/docutils-0407",
        "core/docutils_snippets/docutils-0408", "core/docutils_snippets/docutils-0409",
        "core/docutils_snippets/docutils-0410", "core/docutils_snippets/docutils-0411",
        "core/docutils_snippets/docutils-0412", "core/docutils_snippets/docutils-0413",
        "core/docutils_snippets/docutils-0414", "core/docutils_snippets/docutils-0415",
        "core/docutils_snippets/docutils-0417", "core/docutils_snippets/docutils-0418",
        "core/docutils_snippets/docutils-0419", "core/docutils_snippets/docutils-0420",
        "core/docutils_snippets/docutils-0424", "core/docutils_snippets/docutils-0457",
        "core/docutils_snippets/docutils-0459", "core/docutils_snippets/docutils-0461",
        "core/docutils_snippets/docutils-0462", "core/docutils_snippets/docutils-0463",
        "core/docutils_snippets/docutils-0464", "core/docutils_snippets/docutils-0466",
        "core/docutils_snippets/docutils-0467", "core/docutils_snippets/docutils-0468",
        "core/docutils_snippets/docutils-0469", "core/docutils_snippets/docutils-0470",
        "core/docutils_snippets/docutils-0471", "core/docutils_snippets/docutils-0480",
        "core/docutils_snippets/docutils-0482", "core/docutils_snippets/docutils-0483",
        "core/docutils_snippets/docutils-0484", "core/docutils_snippets/docutils-0486",
        "core/docutils_snippets/docutils-0487", "core/docutils_snippets/docutils-0488",
        "core/docutils_snippets/docutils-0706", "core/docutils_snippets/docutils-0736",
        "core/docutils_snippets/docutils-0737", "core/docutils_snippets/docutils-0741",
        "core/docutils_snippets/docutils-0743", "core/docutils_snippets/docutils-0744",
        "core/docutils_snippets/docutils-0758", "core/docutils_snippets/docutils-0760",
        "core/docutils_snippets/docutils-0763", "core/docutils_snippets/docutils-0778",
        "core/docutils_snippets/docutils-0787", "core/docutils_snippets/docutils-0810",
        "core/docutils_snippets/docutils-0823", "core/docutils_snippets/docutils-0829",
        "core/sphinx_read_snippets/sphinx_read-0154", "core/sphinx_read_snippets/sphinx_read-0155",
        "core/sphinx_read_snippets/sphinx_read-0156", "core/sphinx_read_snippets/sphinx_read-0157",
        "core/sphinx_read_snippets/sphinx_read-0160", "core/sphinx_read_snippets/sphinx_read-0161",
        "core/sphinx_read_snippets/sphinx_read-0162", "core/sphinx_read_snippets/sphinx_read-0164",
        "core/sphinx_read_snippets/sphinx_read-0165", "core/sphinx_read_snippets/sphinx_read-0166",
        "core/sphinx_read_snippets/sphinx_read-0167", "core/sphinx_read_snippets/sphinx_read-0172",
        "core/sphinx_read_snippets/sphinx_read-0173", "core/sphinx_read_snippets/sphinx_read-0174",
        "core/sphinx_read_snippets/sphinx_read-0175", "core/sphinx_read_snippets/sphinx_read-0176",
        "core/sphinx_read_snippets/sphinx_read-0177", "core/sphinx_read_snippets/sphinx_read-0178",
        "core/sphinx_read_snippets/sphinx_read-0179", "core/sphinx_read_snippets/sphinx_read-0181",
        "core/sphinx_read_snippets/sphinx_read-0182", "core/sphinx_read_snippets/sphinx_read-0183",
        "core/sphinx_read_snippets/sphinx_read-0184", "core/sphinx_read_snippets/sphinx_read-0185",
        "core/sphinx_read_snippets/sphinx_read-0189", "core/sphinx_read_snippets/sphinx_read-0190",
        "core/sphinx_read_snippets/sphinx_read-0191", "core/sphinx_read_snippets/sphinx_read-0192",
        "core/sphinx_read_snippets/sphinx_read-0194", "core/sphinx_read_snippets/sphinx_read-0196",
        "core/sphinx_read_snippets/sphinx_read-0197", "core/sphinx_read_snippets/sphinx_read-0198",
        "core/sphinx_read_snippets/sphinx_read-0199", "core/sphinx_read_snippets/sphinx_read-0201",
        "core/sphinx_read_snippets/sphinx_read-0202", "core/sphinx_read_snippets/sphinx_read-0203",
        "core/sphinx_read_snippets/sphinx_read-0204", "core/sphinx_read_snippets/sphinx_read-0205",
        "core/sphinx_read_snippets/sphinx_read-0206", "core/sphinx_read_snippets/sphinx_read-0215",
        "core/sphinx_read_snippets/sphinx_read-0217", "core/sphinx_read_snippets/sphinx_read-0218",
        "core/sphinx_read_snippets/sphinx_read-0219", "core/sphinx_read_snippets/sphinx_read-0221",
        "core/sphinx_read_snippets/sphinx_read-0222", "core/sphinx_read_snippets/sphinx_read-0223",
        "core/sphinx_read_snippets/sphinx_read-0233", "core/sphinx_read_snippets/sphinx_read-0234",
        "core/sphinx_read_snippets/sphinx_read-0235", "core/sphinx_read_snippets/sphinx_read-0236",
        "core/sphinx_read_snippets/sphinx_read-0237", "core/sphinx_read_snippets/sphinx_read-0238",
        "core/sphinx_read_snippets/sphinx_read-0239", "core/sphinx_read_snippets/sphinx_read-0240",
        "core/sphinx_read_snippets/sphinx_read-0241", "core/sphinx_read_snippets/sphinx_read-0251",
        "core/sphinx_read_snippets/sphinx_read-0266", "core/sphinx_read_snippets/sphinx_read-0267",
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
        "core/sphinx_read_snippets/sphinx_read-0298", "core/sphinx_read_snippets/sphinx_read-0350",
        "core/sphinx_read_snippets/sphinx_read-0351", "core/sphinx_read_snippets/sphinx_read-0352",
        "core/sphinx_read_snippets/sphinx_read-0353", "core/sphinx_read_snippets/sphinx_read-0354",
        "core/sphinx_read_snippets/sphinx_read-0355", "core/sphinx_read_snippets/sphinx_read-0366",
        "core/sphinx_read_snippets/sphinx_read-0367", "core/sphinx_read_snippets/sphinx_read-0508",
        "core/sphinx_read_snippets/sphinx_read-0513", "core/sphinx_read_snippets/sphinx_read-0515",
        "core/sphinx_read_snippets/sphinx_read-0520", "core/sphinx_read_snippets/sphinx_read-0596",
        "core/sphinx_read_snippets/sphinx_read-0614", "core/sphinx_read_snippets/sphinx_read-0615",
        "core/sphinx_read_snippets/sphinx_read-0616", "core/sphinx_read_snippets/sphinx_read-0617",
        "core/sphinx_read_snippets/sphinx_read-0618", "core/sphinx_read_snippets/sphinx_read-0619",
        "core/sphinx_read_snippets/sphinx_read-0620", "core/sphinx_read_snippets/sphinx_read-0621",
        "core/sphinx_read_snippets/sphinx_read-0622", "core/sphinx_read_snippets/sphinx_read-0625",
        "core/sphinx_read_snippets/sphinx_read-0626", "core/sphinx_read_snippets/sphinx_read-0627",
        "core/sphinx_read_snippets/sphinx_read-0628", "core/sphinx_read_snippets/sphinx_read-0630",
        "core/sphinx_read_snippets/sphinx_read-0631", "core/sphinx_read_snippets/sphinx_read-0632",
        "core/sphinx_read_snippets/sphinx_read-0634", "core/sphinx_read_snippets/sphinx_read-0635",
        "core/sphinx_read_snippets/sphinx_read-0636", "core/sphinx_read_snippets/sphinx_read-0644",
        "core/sphinx_read_snippets/sphinx_read-0645", "core/sphinx_read_snippets/sphinx_read-0657",
        "core/sphinx_read_snippets/sphinx_read-0658", "core/sphinx_read_snippets/sphinx_read-0659",
        "core/sphinx_read_snippets/sphinx_read-0660", "core/sphinx_read_snippets/sphinx_read-0667",
        "core/sphinx_read_snippets/sphinx_read-0668", "core/sphinx_read_snippets/sphinx_read-0670",
        "core/sphinx_read_snippets/sphinx_read-0671", "core/sphinx_read_snippets/sphinx_read-0675",
        "core/sphinx_read_snippets/sphinx_read-0676", "core/sphinx_read_snippets/sphinx_read-0677",
        "core/sphinx_read_snippets/sphinx_read-0678", "core/sphinx_read_snippets/sphinx_read-0679",
        "core/sphinx_read_snippets/sphinx_read-0680", "core/sphinx_read_snippets/sphinx_read-0681",
        "core/sphinx_read_snippets/sphinx_read-0682", "core/sphinx_read_snippets/sphinx_read-0683",
        "core/sphinx_read_snippets/sphinx_read-0685", "core/sphinx_read_snippets/sphinx_read-0686",
        "core/sphinx_read_snippets/sphinx_read-0687", "core/sphinx_read_snippets/sphinx_read-0688",
        "core/sphinx_read_snippets/sphinx_read-0719", "core/sphinx_read_snippets/sphinx_read-0748",
        "core/sphinx_read_snippets/sphinx_read-0749", "core/sphinx_read_snippets/sphinx_read-0750",
        "core/sphinx_read_snippets/sphinx_read-0751", "core/sphinx_read_snippets/sphinx_read-0766",
    ];

    /// The name, the lines added to `conf.py`, the source and the body.
    //
    // oracle: `S5b/plan5b2/probes/p05_blocks.out`, section "Rust rows".
    #[rustfmt::skip]
    const BLOCK_ROWS: &[(&str, &str, &str, &str)] = &[
        ("the nine specific kinds and seealso", "",
         ".. attention::\n\n   attention body\n\n.. caution::\n\n   caution body\n\n.. danger::\n\n   danger body\n\n.. error::\n\n   error body\n\n.. hint::\n\n   hint body\n\n.. important::\n\n   important body\n\n.. note::\n\n   note body\n\n.. tip::\n\n   tip body\n\n.. warning::\n\n   warning body\n\n.. seealso::\n\n   seealso body\n",
         "<div class=\"admonition attention\">\n<p class=\"admonition-title\">Attention</p>\n<p>attention body</p>\n</div>\n<div class=\"admonition caution\">\n<p class=\"admonition-title\">Caution</p>\n<p>caution body</p>\n</div>\n<div class=\"admonition danger\">\n<p class=\"admonition-title\">Danger</p>\n<p>danger body</p>\n</div>\n<div class=\"admonition error\">\n<p class=\"admonition-title\">Error</p>\n<p>error body</p>\n</div>\n<div class=\"admonition hint\">\n<p class=\"admonition-title\">Hint</p>\n<p>hint body</p>\n</div>\n<div class=\"admonition important\">\n<p class=\"admonition-title\">Important</p>\n<p>important body</p>\n</div>\n<div class=\"admonition note\">\n<p class=\"admonition-title\">Note</p>\n<p>note body</p>\n</div>\n<div class=\"admonition tip\">\n<p class=\"admonition-title\">Tip</p>\n<p>tip body</p>\n</div>\n<div class=\"admonition warning\">\n<p class=\"admonition-title\">Warning</p>\n<p>warning body</p>\n</div>\n<div class=\"admonition seealso\">\n<p class=\"admonition-title\">See also</p>\n<p>seealso body</p>\n</div>\n"),
        ("class, name and two ids on a note", "",
         ".. _n1:\n\n.. note::\n   :class: extra\n   :name: named-note\n\n   Body.\n",
         "<div class=\"extra admonition note\" id=\"named-note\">\n<span id=\"n1\"></span><p class=\"admonition-title\">Note</p>\n<p>Body.</p>\n</div>\n"),
        ("generic admonition: markup in the title, class", "",
         ".. admonition:: Custom *Title* & <x>\n   :class: special\n\n   Body.\n",
         "<div class=\"special admonition\">\n<p class=\"admonition-title\">Custom <em>Title</em> &amp; &lt;x&gt;</p>\n<p>Body.</p>\n</div>\n"),
        ("generic admonition without a class option", "",
         ".. admonition:: !!!\n\n   Body.\n",
         "<div class=\"admonition- admonition\">\n<p class=\"admonition-title\">!!!</p>\n<p>Body.</p>\n</div>\n"),
        ("collapsible forms", "",
         ".. note::\n   :collapsible:\n\n   a\n\n.. note::\n   :collapsible: open\n\n   b\n\n.. warning::\n   :collapsible: closed\n\n   c\n\n.. admonition:: Generic *one*\n   :collapsible: closed\n\n   d\n\n.. seealso::\n   :collapsible:\n\n   e\n",
         "<details class=\"admonition note\" open=\"open\">\n<summary class=\"admonition-title\">Note</summary>\n<p>a</p>\n</details>\n<details class=\"admonition note\" open=\"open\">\n<summary class=\"admonition-title\">Note</summary>\n<p>b</p>\n</details>\n<details class=\"admonition warning\">\n<summary class=\"admonition-title\">Warning</summary>\n<p>c</p>\n</details>\n<details class=\"admonition-generic-one admonition\">\n<summary class=\"admonition-title\">Generic <em>one</em></summary>\n<p>d</p>\n</details>\n<details class=\"admonition seealso\" open=\"open\">\n<summary class=\"admonition-title\">See also</summary>\n<p>e</p>\n</details>\n"),
        ("seealso with its content on the first line", "",
         ".. seealso:: Some thing.\n\n   More.\n",
         "<div class=\"admonition seealso\">\n<p class=\"admonition-title\">See also</p>\n<p>Some thing.</p>\n<p>More.</p>\n</div>\n"),
        ("nested admonitions and a list", "",
         ".. note::\n\n   - a\n   - b\n\n   .. warning::\n\n      inner\n",
         "<div class=\"admonition note\">\n<p class=\"admonition-title\">Note</p>\n<ul class=\"simple\">\n<li><p>a</p></li>\n<li><p>b</p></li>\n</ul>\n<div class=\"admonition warning\">\n<p class=\"admonition-title\">Warning</p>\n<p>inner</p>\n</div>\n</div>\n"),
        ("empty-bodied note is an error; a note with only a comment", "",
         ".. note::\n\n   .. comment\n",
         "<div class=\"admonition note\">\n<p class=\"admonition-title\">Note</p>\n</div>\n"),
        ("topic: plain, class and name", "",
         ".. topic:: Topic *Title*\n\n   Body.\n\n.. topic:: Second\n   :class: special\n   :name: my topic\n\n   Body 2.\n",
         "<aside class=\"topic\">\n<p class=\"topic-title\">Topic <em>Title</em></p>\n<p>Body.</p>\n</aside>\n<aside class=\"topic special\" id=\"my-topic\">\n<p class=\"topic-title\">Second</p>\n<p>Body 2.</p>\n</aside>\n"),
        ("topic with two ids", "",
         ".. _t1:\n\n.. topic:: T\n   :name: t2\n\n   Body.\n",
         "<aside class=\"topic\" id=\"t2\">\n<span id=\"t1\"></span><p class=\"topic-title\">T</p>\n<p>Body.</p>\n</aside>\n"),
        ("contents at the top", "",
         ".. contents:: Table of Contents\n\nFirst\n=====\n\na\n\nSecond\n======\n\nSub\n---\n\nb\n",
         "<nav class=\"contents\" id=\"table-of-contents\" role=\"doc-toc\">\n<p class=\"topic-title\">Table of Contents</p>\n<ul class=\"simple\">\n<li><p><a class=\"reference internal\" href=\"#first\" id=\"id1\">First</a></p></li>\n<li><p><a class=\"reference internal\" href=\"#second\" id=\"id2\">Second</a></p>\n<ul>\n<li><p><a class=\"reference internal\" href=\"#sub\" id=\"id3\">Sub</a></p></li>\n</ul>\n</li>\n</ul>\n</nav>\n<section id=\"first\">\n<h1><a class=\"toc-backref\" href=\"#id1\" role=\"doc-backlink\">First</a><a class=\"headerlink\" href=\"#first\" title=\"Link to this heading\">¶</a></h1>\n<p>a</p>\n</section>\n<section id=\"second\">\n<h1><a class=\"toc-backref\" href=\"#id2\" role=\"doc-backlink\">Second</a><a class=\"headerlink\" href=\"#second\" title=\"Link to this heading\">¶</a></h1>\n<section id=\"sub\">\n<h2><a class=\"toc-backref\" href=\"#id3\" role=\"doc-backlink\">Sub</a><a class=\"headerlink\" href=\"#sub\" title=\"Link to this heading\">¶</a></h2>\n<p>b</p>\n</section>\n</section>\n"),
        ("contents local, backlinks top, in a section", "",
         "Top\n===\n\n.. contents::\n   :local:\n   :backlinks: top\n\nA\n-\n\nx\n\nB\n-\n\ny\n",
         "<section id=\"top\">\n<h1>Top<a class=\"headerlink\" href=\"#top\" title=\"Link to this heading\">¶</a></h1>\n<nav class=\"contents local\" id=\"contents\">\n<ul class=\"simple\">\n<li><p><a class=\"reference internal\" href=\"#a\" id=\"id1\">A</a></p></li>\n<li><p><a class=\"reference internal\" href=\"#b\" id=\"id2\">B</a></p></li>\n</ul>\n</nav>\n<section id=\"a\">\n<h2><a class=\"toc-backref\" href=\"#contents\" role=\"doc-backlink\">A</a><a class=\"headerlink\" href=\"#a\" title=\"Link to this heading\">¶</a></h2>\n<p>x</p>\n</section>\n<section id=\"b\">\n<h2><a class=\"toc-backref\" href=\"#contents\" role=\"doc-backlink\">B</a><a class=\"headerlink\" href=\"#b\" title=\"Link to this heading\">¶</a></h2>\n<p>y</p>\n</section>\n</section>\n"),
        ("contents with a class and backlinks none", "",
         ".. contents:: C\n   :class: mytoc\n   :backlinks: none\n\nOne\n===\n\nx\n\nTwo\n===\n\ny\n",
         "<nav class=\"contents mytoc\" id=\"c\" role=\"doc-toc\">\n<p class=\"topic-title\">C</p>\n<ul class=\"simple\">\n<li><p><a class=\"reference internal\" href=\"#one\" id=\"id1\">One</a></p></li>\n<li><p><a class=\"reference internal\" href=\"#two\" id=\"id2\">Two</a></p></li>\n</ul>\n</nav>\n<section id=\"one\">\n<h1>One<a class=\"headerlink\" href=\"#one\" title=\"Link to this heading\">¶</a></h1>\n<p>x</p>\n</section>\n<section id=\"two\">\n<h1>Two<a class=\"headerlink\" href=\"#two\" title=\"Link to this heading\">¶</a></h1>\n<p>y</p>\n</section>\n"),
        ("contents under html_compact_lists = False", "html_compact_lists = False\n",
         ".. contents::\n\nOne\n===\n\nx\n\nTwo\n===\n\ny\n",
         "<nav class=\"contents\" id=\"contents\" role=\"doc-toc\">\n<p class=\"topic-title\">Contents</p>\n<ul>\n<li><p><a class=\"reference internal\" href=\"#one\" id=\"id1\">One</a></p></li>\n<li><p><a class=\"reference internal\" href=\"#two\" id=\"id2\">Two</a></p></li>\n</ul>\n</nav>\n<section id=\"one\">\n<h1><a class=\"toc-backref\" href=\"#id1\" role=\"doc-backlink\">One</a><a class=\"headerlink\" href=\"#one\" title=\"Link to this heading\">¶</a></h1>\n<p>x</p>\n</section>\n<section id=\"two\">\n<h1><a class=\"toc-backref\" href=\"#id2\" role=\"doc-backlink\">Two</a><a class=\"headerlink\" href=\"#two\" title=\"Link to this heading\">¶</a></h1>\n<p>y</p>\n</section>\n"),
        ("abstract and dedication", "",
         ":Dedication: For you.\n:Abstract: Short abstract.\n\nBody text.\n",
         "<div class=\"topic dedication\" role=\"doc-dedication\">\n<p class=\"topic-title\">Dedication</p>\n<p>For you.</p>\n</div>\n<div class=\"topic abstract\" role=\"doc-abstract\">\n<p class=\"topic-title\">Abstract</p>\n<p>Short abstract.</p>\n</div>\n<p>Body text.</p>\n"),
        ("sidebar: title, subtitle, class", "",
         ".. sidebar:: Side *Title*\n   :subtitle: Side Sub\n   :class: myside\n\n   Sidebar body.\n",
         "<aside class=\"myside sidebar\">\n<p class=\"sidebar-title\">Side <em>Title</em></p>\n<p class=\"sidebar-subtitle\">Side Sub</p>\n<p>Sidebar body.</p>\n</aside>\n"),
        ("sidebar without a title", "",
         ".. sidebar::\n\n   Only body.\n",
         "<aside class=\"sidebar\">\n<p>Only body.</p>\n</aside>\n"),
        ("rubric: plain, class and name, heading levels", "",
         ".. rubric:: Plain *rubric*\n\n.. rubric:: Classed\n   :class: extra\n   :name: rub\n\n.. rubric:: H1\n   :heading-level: 1\n\n.. rubric:: H2\n   :heading-level: 2\n   :class: c2\n\n.. rubric:: H6\n   :heading-level: 6\n",
         "<p class=\"rubric\">Plain <em>rubric</em></p>\n<p class=\"extra rubric\" id=\"rub\">Classed</p>\n<h1 class=\"rubric\">H1</h1>\n<h2 class=\"c2 rubric\">H2</h2>\n<h6 class=\"rubric\">H6</h6>\n"),
        ("compound with a class and a name", "",
         ".. compound::\n   :class: custom\n   :name: comp\n\n   First.\n\n   Second.\n",
         "<div class=\"custom compound\" id=\"comp\">\n<p>First.</p>\n<p>Second.</p>\n</div>\n"),
        ("container: plain, classes, name", "",
         ".. container::\n\n   Plain.\n\n.. container:: custom-class another-class\n\n   Classed.\n\n.. container:: cls\n   :name: cont\n\n   Named.\n",
         "<div class=\"docutils container\">\n<p>Plain.</p>\n</div>\n<div class=\"custom-class another-class docutils container\">\n<p>Classed.</p>\n</div>\n<div class=\"cls docutils container\" id=\"cont\">\n<p>Named.</p>\n</div>\n"),
        ("container: ins, del, both", "",
         ".. container:: ins\n\n   inserted\n\n.. container:: other del\n\n   deleted\n\n.. container:: ins del\n\n   both\n\n.. container:: ins ins2\n\n   one ins\n",
         "<ins class=\"docutils container\">\n<p>inserted</p>\n</ins>\n<del class=\"other docutils container\">\n<p>deleted</p>\n</del>\n<div class=\"ins del docutils container\">\n<p>both</p>\n</div>\n<ins class=\"ins2 docutils container\">\n<p>one ins</p>\n</ins>\n"),
        ("version directives", "",
         ".. versionadded:: 1.2\n\n.. versionadded:: 1.3\n   With text.\n\n.. versionchanged:: 2.0\n   First paragraph.\n\n   Second paragraph.\n\n.. deprecated:: 3.0\n   Use *other*.\n\n.. versionremoved:: 4.0\n   Gone.\n",
         "<div class=\"versionadded\">\n<p><span class=\"versionmodified added\">Added in version 1.2.</span></p>\n</div>\n<div class=\"versionadded\">\n<p><span class=\"versionmodified added\">Added in version 1.3: </span>With text.</p>\n</div>\n<div class=\"versionchanged\">\n<p><span class=\"versionmodified changed\">Changed in version 2.0: </span>First paragraph.</p>\n<p>Second paragraph.</p>\n</div>\n<div class=\"deprecated\">\n<p><span class=\"versionmodified deprecated\">Deprecated since version 3.0: </span>Use <em>other</em>.</p>\n</div>\n<div class=\"versionremoved\">\n<p><span class=\"versionmodified removed\">Removed in version 4.0: </span>Gone.</p>\n</div>\n"),
        ("version directive with a list body", "",
         ".. versionchanged:: 2.0\n\n   - a\n   - b\n",
         "<div class=\"versionchanged\">\n<p><span class=\"versionmodified changed\">Changed in version 2.0: </span></p>\n<ul class=\"simple\">\n<li><p>a</p></li>\n<li><p>b</p></li>\n</ul>\n</div>\n"),
        ("centered", "",
         ".. centered:: CENTERED *text*\n\nNext paragraph.\n",
         "<p class=\"centered\">\n<strong>CENTERED <em>text</em></strong></p><p>Next paragraph.</p>\n"),
        ("hlist", "",
         ".. hlist::\n   :columns: 3\n\n   * a\n   * b\n   * c\n   * d\n   * e\n\nAfter.\n",
         "<table class=\"hlist\"><tr><td><ul class=\"simple\">\n<li><p>a</p></li>\n<li><p>b</p></li>\n</ul>\n</td><td><ul class=\"simple\">\n<li><p>c</p></li>\n<li><p>d</p></li>\n</ul>\n</td><td><ul class=\"simple\">\n<li><p>e</p></li>\n</ul>\n</td></tr></table>\n<p>After.</p>\n"),
        ("hlist default columns and a nested item", "",
         ".. hlist::\n\n   * a\n\n     second para\n   * b\n",
         "<table class=\"hlist\"><tr><td><ul>\n<li><p>a</p>\n<p>second para</p>\n</li>\n</ul>\n</td><td><ul class=\"simple\">\n<li><p>b</p></li>\n</ul>\n</td></tr></table>\n"),
        ("acks", "",
         ".. acks::\n\n   * One\n   * Two\n",
         "<ul class=\"simple\">\n<li><p>One</p></li>\n<li><p>Two</p></li>\n</ul>\n"),
        ("glossary", "",
         ".. glossary::\n\n   beta\n   alpha : cls\n      Shared definition.\n\n   gamma\n      Two paragraphs.\n\n      Second.\n",
         "<dl class=\"glossary\">\n<dt id=\"term-beta\">beta<a class=\"headerlink\" href=\"#term-beta\" title=\"Link to this term\">¶</a></dt><dt id=\"term-alpha\">alpha<a class=\"headerlink\" href=\"#term-alpha\" title=\"Link to this term\">¶</a></dt><dd><p>Shared definition.</p>\n</dd>\n<dt id=\"term-gamma\">gamma<a class=\"headerlink\" href=\"#term-gamma\" title=\"Link to this term\">¶</a></dt><dd><p>Two paragraphs.</p>\n<p>Second.</p>\n</dd>\n</dl>\n"),
        ("glossary sorted, permalinks off", "html_permalinks = False\n",
         ".. glossary::\n   :sorted:\n\n   zeta\n      Last.\n\n   eta\n      First.\n",
         "<dl class=\"simple glossary\">\n<dt id=\"term-eta\">eta</dt><dd><p>First.</p>\n</dd>\n<dt id=\"term-zeta\">zeta</dt><dd><p>Last.</p>\n</dd>\n</dl>\n"),
        ("productionlist", "",
         ".. productionlist::\n   try_stmt: try1_stmt | try2_stmt\n           : | `try1_stmt`\n   try1_stmt: \"try\" \":\" `suite`\n\n.. productionlist:: grp\n   a: `b` <&>\n",
         "<pre>\n<strong id=\"grammar-token-try_stmt\">try_stmt</strong>  ::= try1_stmt | try2_stmt\n              | <a class=\"reference internal\" href=\"#grammar-token-try1_stmt\"><code class=\"xref docutils literal notranslate\"><span class=\"pre\">try1_stmt</span></code></a>\n<strong id=\"grammar-token-try1_stmt\">try1_stmt</strong> ::= &quot;try&quot; &quot;:&quot; <code class=\"xref docutils literal notranslate\"><span class=\"pre\">suite</span></code>\n</pre>\n<pre>\n<strong id=\"grammar-token-grp-a\">a</strong> ::= <code class=\"xref docutils literal notranslate\"><span class=\"pre\">b</span></code> &lt;&amp;&gt;\n</pre>\n"),
        ("toctree with a caption and a name", "",
         "Top\n===\n\n.. toctree::\n   :caption: Cap & <b> *x*\n   :name: mytoc\n\n   self\n   Ext Title <https://example.org/>\n",
         "<section id=\"top\">\n<h1>Top<a class=\"headerlink\" href=\"#top\" title=\"Link to this heading\">¶</a></h1>\n<div class=\"toctree-wrapper compound\" id=\"mytoc\">\n<p class=\"caption\" role=\"heading\"><span class=\"caption-text\">Cap &amp; &lt;b&gt; *x*</span></p>\n<ul class=\"current\">\n<li class=\"toctree-l1 current\"><a class=\"current reference internal\" href=\"#\">Top</a></li>\n<li class=\"toctree-l1\"><a class=\"reference external\" href=\"https://example.org/\">Ext Title</a></li>\n</ul>\n</div>\n</section>\n"),
        ("toctree without entries that resolve", "",
         "Top\n===\n\n.. toctree::\n   :hidden:\n\n   self\n",
         "<section id=\"top\">\n<h1>Top<a class=\"headerlink\" href=\"#top\" title=\"Link to this heading\">¶</a></h1>\n<div class=\"toctree-wrapper compound\">\n</div>\n</section>\n"),
        ("parsed-literal with markup, with a class and a name", "",
         ".. parsed-literal::\n\n   Text with *emphasis* and a\n   `link <http://example.com>`_.\n\n.. parsed-literal::\n   :class: code-ish\n   :name: pl1\n\n   plain \\*escaped\\* text\n",
         "<pre class=\"literal-block\">Text with <em>emphasis</em> and a\n<a class=\"reference external\" href=\"http://example.com\">link</a>.</pre>\n<pre class=\"code-ish literal-block\" id=\"pl1\">plain *escaped* text</pre>\n"),
        ("parsed-literal of the class code", "",
         ".. parsed-literal::\n   :class: code\n\n   a *b* c\n",
         "<pre class=\"code literal-block\"><code>a <em>b</em> c</code></pre>\n"),
        ("parsed-literal without markup under highlight none", "",
         ".. highlight:: none\n\n.. parsed-literal::\n\n   no markup <here> & \"q\"\n",
         "<div class=\"highlight-none notranslate\"><div class=\"highlight\"><pre><span></span>no markup &lt;here&gt; &amp; \"q\"\n</pre></div>\n</div>\n"),
        ("code-block text and none", "",
         ".. code-block:: text\n\n   a <b> & \"c\"\n     indented\n\n.. code-block:: none\n\n   plain\n",
         "<div class=\"highlight-text notranslate\"><div class=\"highlight\"><pre><span></span>a &lt;b&gt; &amp; \"c\"\n  indented\n</pre></div>\n</div>\n<div class=\"highlight-none notranslate\"><div class=\"highlight\"><pre><span></span>plain\n</pre></div>\n</div>\n"),
        ("code-block text: class, name, two ids", "",
         ".. _lb1:\n\n.. code-block:: text\n   :class: mycode\n   :name: lb2\n\n   x\n",
         "<div class=\"mycode highlight-text notranslate\" id=\"lb2\"><span id=\"lb1\"></span><div class=\"highlight\"><pre><span></span>x\n</pre></div>\n</div>\n"),
        ("literal block under highlight text", "",
         ".. highlight:: text\n\nPara::\n\n      deep\n   shallow\n",
         "<p>Para:</p>\n<div class=\"highlight-text notranslate\"><div class=\"highlight\"><pre><span></span>   deep\nshallow\n</pre></div>\n</div>\n"),
        ("code directive text", "",
         ".. code:: text\n\n   b = <2>\n",
         "<div class=\"highlight-text notranslate\"><div class=\"highlight\"><pre><span></span>b = &lt;2&gt;\n</pre></div>\n</div>\n"),
        ("quoted literal block (highlight none)", "",
         ".. highlight:: none\n\nPara::\n\n> quoted <one>\n> quoted two\n",
         "<p>Para:</p>\n<div class=\"highlight-none notranslate\"><div class=\"highlight\"><pre><span></span>&gt; quoted &lt;one&gt;\n&gt; quoted two\n</pre></div>\n</div>\n"),
        ("literal block (highlight none), tabs and blank lines", "",
         ".. highlight:: none\n\nPara::\n\n    x\n    \ty\n\n    z\n\n\nnext\n",
         "<p>Para:</p>\n<div class=\"highlight-none notranslate\"><div class=\"highlight\"><pre><span></span>x\n    y\n\nz\n</pre></div>\n</div>\n<p>next</p>\n"),
    ];

    fn body_of(rst: &str, conf: &str) -> String {
        translate_source(rst, conf).unwrap().output.body
    }

    #[test]
    fn block_cases() {
        let mismatches = mismatches(&BLOCK_CASES);
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    #[test]
    fn block_rows() {
        for (name, conf, rst, body) in BLOCK_ROWS {
            assert_eq!(body_of(rst, conf), *body, "{name}");
        }
    }

    /// The path of each producer of a block, and the `rawsource` it stores:
    /// a highlighted block prints its source.
    //
    // oracle: `S5b/plan5b2/probes/p05_rawsource.out` and `p05_pins.out`; what
    // is inside `<pre>` is the plain text of `crate::highlight`, not
    // Sphinx's bytes.
    #[test]
    fn the_six_producers_choose_their_path() {
        for name in [
            "quoted literal block (highlight none)",
            "literal block (highlight none), tabs and blank lines",
            "code-block text and none",
            "code directive text",
        ] {
            let row = BLOCK_ROWS.iter().find(|row| row.0 == name);
            let (_, conf, rst, body) = row.unwrap_or_else(|| panic!("no row {name}"));
            assert_eq!(body_of(rst, conf), *body, "{name}");
        }

        assert_eq!(
            body_of(">>> print(1)\n1\n", ""),
            "<div class=\"doctest highlight-default notranslate\"><div class=\"highlight\"><pre><span></span>&gt;&gt;&gt; print(1)\n1\n</pre></div>\n</div>\n"
        );

        let literalinclude = translated("core/environment_projects/inc_highlight", "index");
        let block = "<div class=\"highlight-python notranslate\"><div class=\"highlight\"><pre><span></span>\"\"\"Example module.\"\"\"\n\nCONST = 1\n</pre></div>\n</div>\n";
        let body = literalinclude.output.body;
        assert!(body.contains(block), "{body}");

        let include = "core/environment_projects/inc_basic";
        let reference = reference_body(include, "b");
        let start = "<pre class=\"code literal-block\"><small class=\"ln\">";
        let (_, numbered) = reference.split_once(start).unwrap();
        let (numbered, _) = numbered.split_once("</pre>\n").unwrap();
        let numbered = format!("{start}{numbered}</pre>\n");
        assert!(
            numbered.starts_with("<pre class=\"code literal-block\"><small class=\"ln\">1 </small><code data-lineno=\"1 \">line one\n</code><small class=\"ln\">2 </small>"),
            "{numbered}"
        );
        assert!(
            numbered.ends_with("<code data-lineno=\"10 \">line ten</code></pre>\n"),
            "{numbered}"
        );
        let body = translated(include, "b").output.body;
        for block in [
            "<div class=\"highlight-default notranslate\" id=\"lit-block\"><div class=\"highlight\"><pre><span></span>Literal alpha.\nLiteral beta.\n</pre></div>\n</div>\n",
            "<div class=\"highlight-default notranslate\"><div class=\"highlight\"><pre><span></span> 1 num one\n 2 num two\n",
            "<div class=\"code highlight-default notranslate\"><div class=\"highlight\"><pre><span></span>plain code line\nsecond code line\n</pre></div>\n</div>\n",
            numbered.as_str(),
        ] {
            assert!(body.contains(block), "{block}\nis not in\n{body}");
        }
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

    fn with_rawsource(mut node: Node, rawsource: &str) -> Node {
        node.set_rawsource(rawsource);
        node
    }

    fn with_attr(mut node: Node, key: &'static str, value: AttrValue) -> Node {
        node.set(key, value);
        node
    }

    fn text(text: &str) -> Node {
        Node::text_node(text, Span::ZERO)
    }

    fn paragraph() -> Node {
        elem("paragraph", vec![text("x")])
    }

    /// `include` with `:code: python` over a text that ends in a blank line.
    /// Sphinx writes `<pre class="code python literal-block"><code>` and
    /// docutils' token inlines there, for the text its lexer gives has lost
    /// the newlines at its ends; the read keeps one text node.
    //
    // oracle: `S5b/plan5b2/probes/p05_code_include.out`, "the file ends in
    // blank lines".
    #[test]
    fn include_code_with_a_language_is_highlighted_for_now() {
        let block = elem("literal_block", vec![text("c = 3\n\n")]);
        let block = with_rawsource(classed(block, &["code", "python"]), "c = 3\n\n");
        let translated = translate_tree(elem("document", vec![block])).unwrap();
        let body = translated.output.body;
        let start = "<div class=\"code python highlight-default notranslate\">";
        assert!(body.starts_with(start), "{body}");
        assert_eq!(translated.records, []);
    }

    /// Trees built by hand; most have no source.
    //
    // oracle: `S5b/plan5b2/probes/p05_handbuilt.out` and
    // `S5b/t20/probe_handbuilt.out`.
    #[test]
    fn hand_built_rows() {
        let str_value = |value: &str| AttrValue::Str(value.to_string());
        let ln = |number| classed(elem("inline", vec![text(number)]), &["ln"]);
        let literal_block = |children| elem("literal_block", children);
        let numbered = |children| {
            let block = classed(literal_block(children), &["code"]);
            with_rawsource(block, "x")
        };
        let hlistcol = elem("hlistcol", vec![paragraph()]);
        let production = elem("production", vec![text("x")]);
        let title = elem("title", vec![text("T")]);
        let rows = [
            (
                with_rawsource(
                    classed(elem("doctest_block", vec![text(">>> a <b>\n1")]), &["doctest"]),
                    "other",
                ),
                "<pre class=\"doctest literal-block\">&gt;&gt;&gt; a &lt;b&gt;\n1\n</pre>\n",
            ),
            (
                with_rawsource(classed(literal_block(vec![text("a <b>")]), &["code"]), "other"),
                "<pre class=\"code literal-block\"><code>a &lt;b&gt;</code></pre>\n",
            ),
            (
                numbered(vec![ln("1 "), text("a\n"), ln("2 "), text("b")]),
                "<pre class=\"code literal-block\"><small class=\"ln\">1 </small><code data-lineno=\"1 \">a\n</code><small class=\"ln\">2 </small><code data-lineno=\"2 \">b</code></pre>\n",
            ),
            (
                with_attr(elem("note", vec![paragraph()]), "collapsible", str_value("")),
                "<div class=\"admonition note\">\n<summary class=\"admonition-title\">Note</summary>\n<p>x</p>\n</div>\n",
            ),
            (
                with_ids(classed(elem("centered", vec![text("C")]), &["cc"]), &["c1", "c2"]),
                "<p class=\"cc centered\" id=\"c1\">\n<span id=\"c2\"></span><strong>C</strong></p>",
            ),
            (
                with_ids(
                    classed(
                        with_attr(
                            elem("versionmodified", vec![paragraph()]),
                            "type",
                            str_value("versionadded"),
                        ),
                        &["vc"],
                    ),
                    &["v1", "v2"],
                ),
                "<div class=\"vc versionadded\" id=\"v1\">\n<span id=\"v2\"></span><p>x</p>\n</div>\n",
            ),
            (
                with_ids(classed(elem("hlist", vec![hlistcol]), &["hc"]), &["hid"]),
                "<table class=\"hlist\"><tr><td><p>x</p>\n</td></tr></table>\n",
            ),
            (
                with_ids(
                    classed(elem("productionlist", vec![production]), &["pc"]),
                    &["p1", "p2"],
                ),
                "<pre class=\"pc\" id=\"p1\">\n<span id=\"p2\"></span>x</pre>\n",
            ),
            (elem("compact_paragraph", vec![title]), "T"),
            // The code before the first number has a `code` of its own.
            (
                numbered(vec![text("a\n"), ln("2 "), text("b")]),
                "<pre class=\"code literal-block\"><code>a\n</code><small class=\"ln\">2 </small><code data-lineno=\"2 \">b</code></pre>\n",
            ),
            (
                numbered(vec![ln("1 "), ln("2 "), text("b")]),
                "<pre class=\"code literal-block\"><small class=\"ln\">1 </small><code data-lineno=\"1 \"></code><small class=\"ln\">2 </small><code data-lineno=\"2 \">b</code></pre>\n",
            ),
            (
                numbered(vec![with_ids(ln("<1> "), &["i"]), text("b")]),
                "<pre class=\"code literal-block\"><small class=\"ln\" id=\"i\">&lt;1&gt; </small><code data-lineno=\"<1> \">b</code></pre>\n",
            ),
            (
                numbered(vec![
                    classed(ln("1 "), &["ln", "z"]),
                    elem("emphasis", vec![text("b")]),
                ]),
                "<pre class=\"code literal-block\"><code><span class=\"ln z\">1 </span><em>b</em></code></pre>\n",
            ),
            (
                classed(numbered(vec![ln("1 "), text("b")]), &[]),
                "<pre class=\"literal-block\"><span class=\"ln\">1 </span>b</pre>\n",
            ),
            (
                with_rawsource(
                    classed(elem("doctest_block", vec![text(">>> a")]), &["code", "doctest"]),
                    "other",
                ),
                "<pre class=\"code doctest literal-block\"><code>&gt;&gt;&gt; a\n</pre>\n",
            ),
            (
                classed(elem("topic", vec![paragraph()]), &["abstract", "contents"]),
                "<nav class=\"abstract contents\" role=\"doc-toc\">\n<p>x</p>\n</nav>\n",
            ),
            (
                classed(elem("topic", vec![paragraph()]), &["dedication", "abstract"]),
                "<div class=\"topic dedication abstract\" role=\"doc-abstract\">\n<p>x</p>\n</div>\n",
            ),
            (
                classed(elem("container", vec![paragraph()]), &["ins", "ins"]),
                "<div class=\"ins docutils container\">\n<p>x</p>\n</div>\n",
            ),
            (
                with_ids(
                    classed(elem("container", vec![paragraph()]), &["a", "ins"]),
                    &["i", "j"],
                ),
                "<ins class=\"a docutils container\" id=\"i\">\n<span id=\"j\"></span><p>x</p>\n</ins>\n",
            ),
            (
                with_attr(
                    elem("admonition", vec![elem("title", vec![text("T")]), paragraph()]),
                    "collapsible",
                    str_value(""),
                ),
                "<div class=\"admonition\">\n<summary class=\"admonition-title\">T</summary>\n<p>x</p>\n</div>\n",
            ),
        ];
        for (node, expected) in rows {
            let translated = translate_tree(elem("document", vec![node])).unwrap();
            assert_eq!(translated.output.body, expected);
            assert_eq!(translated.records, [], "{expected}");
        }

        for level in [0, 7] {
            let rubric = classed(elem("rubric", vec![text("R")]), &["c"]);
            let rubric = with_attr(rubric, "heading-level", AttrValue::Int(level));
            let translated = translate_tree(elem("document", vec![rubric])).unwrap();
            assert_eq!(translated.output.body, "<p class=\"c rubric\">R</p>\n");
            let [record] = translated.records.as_slice() else {
                panic!("{:?}", translated.records);
            };
            let message = format!("unsupported rubric heading level: {level}");
            assert_eq!(record.message, message);
            assert_eq!(record.category, Category::Type("html".to_string()));
        }

        let subtitle = elem("subtitle", vec![text("S")]);
        let section = elem("section", vec![subtitle]);
        let translated = translate_tree(elem("document", vec![section])).unwrap();
        let body = translated.output.body;
        assert!(body.contains('S') && !body.contains("<p"), "{body}");
        assert_eq!(translated.records, []);
    }

    #[test]
    fn highlights_compares_with_astext_docutils() {
        let block = |rawsource, texts: &[&str]| {
            let children = texts.iter().map(|content| text(content)).collect();
            with_rawsource(elem("literal_block", children), rawsource)
        };
        assert!(highlights(&block("a b", &["a", " ", "b"])));
        assert!(!highlights(&block("a  b", &["a", " ", "b"])));
        // `literalinclude` of an empty file.
        assert!(highlights(&elem("literal_block", vec![])));
    }
}
