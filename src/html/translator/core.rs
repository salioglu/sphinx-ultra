//! The document's blocks that hold text (sections, titles, paragraphs,
//! transitions), the text itself and the simple inline elements.
//!
//! `B` is `SP/docutils/writers/_html_base.py`, `H5`
//! `SP/docutils/writers/html5_polyglot/__init__.py`, `SX`
//! `SP/sphinx/writers/html5.py`.

use super::escape::{cloak_email, encode, push_encoded, push_protected};
use super::tag::Atts;
use super::{attrs, kinds, messages, numbering, Close, Translator};
use crate::doctree::kinds as node_kinds;
use crate::doctree::{Node, Span};
use crate::rst::SphinxCrash;

/// `B:951-983`: what docutils adds is the page around the fragment.
pub(crate) fn visit_document<'t>(
    _tr: &mut Translator<'t>,
    _node: &'t Node,
) -> Result<Close, SphinxCrash> {
    Ok(Close::None)
}

/// `H5:343-346`.
pub(crate) fn visit_section<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.section_level += 1;
    tr.starttag(node, "section", "\n", Atts::new());
    Ok(Close::Section)
}

/// `H5:348-350`.
pub(crate) fn depart_section(tr: &mut Translator<'_>, _node: &Node) -> Result<(), SphinxCrash> {
    tr.section_level -= 1;
    tr.body.push_str("</section>\n");
    Ok(())
}

/// `B:1751-1780` and `SX:516-551`: the parent selects what a title is. Under
/// any other parent, where docutils asserts, the title prints its children.
pub(crate) fn visit_title<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    match tr.parent().map(|parent| parent.kind) {
        Some(node_kinds::SECTION) => section_title(tr, node),
        Some(node_kinds::DOCUMENT) => document_title(tr, node),
        Some(node_kinds::COMPACT_PARAGRAPH) => toctree_caption(tr, node),
        Some(node_kinds::TABLE) => table_caption(tr, node),
        Some("topic" | "sidebar") => block_title(tr, node),
        Some(kind) if kinds::is_admonition(kind) => block_title(tr, node),
        _ => Ok(Close::None),
    }
}

/// `section_title_tags` (`B:1732-1749`). `initial_header_level` is 1, so the
/// level of the heading is the depth of the section.
fn section_title<'t>(tr: &mut Translator<'t>, node: &'t Node) -> Result<Close, SphinxCrash> {
    const TAGS: [&str; 6] = ["h1", "h2", "h3", "h4", "h5", "h6"];
    let level = tr.section_level;
    let tag = level.clamp(1, TAGS.len());
    let mut atts = Atts::new();
    if level > TAGS.len() {
        atts = atts.attr("aria-level", level.to_string());
    }
    tr.starttag(node, TAGS[tag - 1], "", atts);
    let refid = attrs::text(node, "refid");
    if let Some(refid) = refid {
        let link = Node::elem(node_kinds::REFERENCE, Span::ZERO);
        let atts = Atts::new()
            .class("toc-backref")
            .attr("role", "doc-backlink")
            .attr("href", format!("#{refid}"));
        tr.starttag(&link, "a", "", atts);
    }
    numbering::add_secnumber(tr, node);
    Ok(Close::Heading {
        tag: tag as u8,
        backref: refid.is_some(),
    })
}

/// The title of a partial render (`SP/docutils/writers/_html_base.py:1774-1786`,
/// `SX:516-538`). docutils writes a heading around it, which `visitor.title`
/// does not hold: [`Close::DocumentTitle`].
fn document_title<'t>(tr: &mut Translator<'t>, node: &'t Node) -> Result<Close, SphinxCrash> {
    let start = tr.body.len();
    numbering::add_secnumber(tr, node);
    Ok(Close::DocumentTitle { start })
}

/// The caption of a resolved toctree (`SX:517-525`). In a `compact_paragraph`
/// of no toctree, where docutils asserts, the title prints its children.
fn toctree_caption<'t>(tr: &mut Translator<'t>, node: &'t Node) -> Result<Close, SphinxCrash> {
    if !tr
        .parent()
        .is_some_and(|parent| attrs::flag(parent, "toctree"))
    {
        return Ok(Close::None);
    }
    let atts = Atts::new().class("caption").attr("role", "heading");
    tr.starttag(node, "p", "", atts);
    tr.body.push_str("<span class=\"caption-text\">");
    Ok(Close::Tag("</span></p>\n"))
}

/// The title of a topic, a sidebar or an admonition (`B:1751-1766`,
/// `SX:526-534`). Sphinx takes back the link to `#top` docutils writes in the
/// title of a table of contents (`SX:541-551`).
fn block_title<'t>(tr: &mut Translator<'t>, node: &'t Node) -> Result<Close, SphinxCrash> {
    let parent = tr.parent();
    let class = match parent.map(|parent| parent.kind) {
        Some("topic") => "topic-title",
        Some("sidebar") => "sidebar-title",
        _ => "admonition-title",
    };
    let atts = Atts::new().class(class);
    let is_summary = parent.is_some_and(|parent| {
        kinds::is_admonition(parent.kind) && parent.get("collapsible").is_some()
    });
    if is_summary {
        tr.starttag(node, "summary", "", atts);
        return Ok(Close::Tag("</summary>\n"));
    }
    tr.starttag(node, "p", "", atts);
    Ok(Close::Tag("</p>\n"))
}

/// The caption of a table (`B:1768-1770`, `SX:516-538`).
fn table_caption<'t>(tr: &mut Translator<'t>, node: &'t Node) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "caption", "", Atts::new());
    numbering::add_fignumber(tr)?;
    tr.body.push_str("<span class=\"caption-text\">");
    Ok(Close::TableCaption)
}

/// `SX:553-577` for a heading `h<tag>`, whose text is inside a link to the
/// table of contents when `backref`. Sphinx encodes neither the id nor the
/// icon of the permalink.
pub(crate) fn depart_heading(
    tr: &mut Translator<'_>,
    _node: &Node,
    tag: u8,
    backref: bool,
) -> Result<(), SphinxCrash> {
    let config = tr.cx.config;
    if backref {
        tr.body.push_str("</a>");
    }
    let id = tr.parent().and_then(|parent| parent.attrs.ids.first());
    if let Some(id) = id.filter(|_| config.html_permalinks) {
        let icon = &config.html_permalinks_icon;
        tr.body.push_str(&format!(
            "<a class=\"headerlink\" href=\"#{id}\" title=\"Link to this heading\">{icon}</a>"
        ));
    }
    tr.body.push_str(&format!("</h{tag}>\n"));
    Ok(())
}

/// `B:1482-1483`.
pub(crate) fn visit_paragraph<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "p", "", Atts::new());
    Ok(Close::Paragraph)
}

/// `B:1485-1490`.
pub(crate) fn depart_paragraph(tr: &mut Translator<'_>, _node: &Node) -> Result<(), SphinxCrash> {
    tr.body.push_str("</p>");
    let alone = tr.parent().is_some_and(|parent| {
        matches!(parent.kind, node_kinds::LIST_ITEM | node_kinds::ENTRY)
            && parent.children.len() == 1
    });
    if !alone {
        tr.body.push('\n');
        messages::report_messages(tr, tr.parent().map(|parent| parent.kind));
    }
    Ok(())
}

/// `B:1803-1804`.
pub(crate) fn visit_transition<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.emptytag(node, "hr", "\n", Atts::new().class("docutils"));
    Ok(Close::None)
}

/// `SX:841-860`.
pub(crate) fn visit_text<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let text = node.text.as_deref().unwrap_or_default();
    if tr.protect_literal_text > 0 {
        push_protected(&mut tr.body, &encode(text));
    } else if tr.in_mailto {
        tr.body.push_str(&cloak_email(&encode(text)));
    } else {
        push_encoded(&mut tr.body, text);
    }
    Ok(Close::None)
}

/// `B:985-989`.
pub(crate) fn visit_emphasis<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "em", "", Atts::new());
    Ok(Close::Tag("</em>"))
}

/// `B:1589-1593`.
pub(crate) fn visit_strong<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "strong", "", Atts::new());
    Ok(Close::Tag("</strong>"))
}

/// `B:1791-1795`.
pub(crate) fn visit_title_reference<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "cite", "", Atts::new());
    Ok(Close::Tag("</cite>"))
}

/// `B:1595-1599`.
pub(crate) fn visit_subscript<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "sub", "", Atts::new());
    Ok(Close::Tag("</sub>"))
}

/// `B:1631-1635`.
pub(crate) fn visit_superscript<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "sup", "", Atts::new());
    Ok(Close::Tag("</sup>"))
}

/// `H5:249-277`. Sphinx empties `supported_inline_tags` (`SX:53`), so a
/// class never becomes the tag. The line numbers of a `code` block (the
/// class `ln`) are written by [`super::blocks::visit_literal_block`].
pub(crate) fn visit_inline<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "span", "", Atts::new());
    Ok(Close::Tag("</span>"))
}

/// `SX:928-938`.
pub(crate) fn visit_abbreviation<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let mut atts = Atts::new();
    if let Some(explanation) = attrs::text(node, "explanation").filter(|text| !text.is_empty()) {
        atts = atts.attr("title", explanation);
    }
    tr.starttag(node, "abbr", "", atts);
    Ok(Close::Tag("</abbr>"))
}

/// `H5:135-140`.
pub(crate) fn visit_acronym<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.starttag(node, "abbr", "", Atts::new());
    Ok(Close::Tag("</abbr>"))
}

#[cfg(test)]
mod tests {
    use crate::doctree::{Node, Span};
    use crate::html::translator::golden::{mismatches, translate_source, translate_tree};

    // oracle: Sphinx 9.1.0's output for the built
    // snippet cases whose resolved tree holds only the kinds of this file.
    #[rustfmt::skip]
    const CORE_BLOCK_CASES: [&str; 206] = [
        "core/docutils_snippets/docutils-0003", "core/docutils_snippets/docutils-0004",
        "core/docutils_snippets/docutils-0005", "core/docutils_snippets/docutils-0006",
        "core/docutils_snippets/docutils-0008", "core/docutils_snippets/docutils-0009",
        "core/docutils_snippets/docutils-0010", "core/docutils_snippets/docutils-0011",
        "core/docutils_snippets/docutils-0012", "core/docutils_snippets/docutils-0013",
        "core/docutils_snippets/docutils-0014", "core/docutils_snippets/docutils-0015",
        "core/docutils_snippets/docutils-0016", "core/docutils_snippets/docutils-0017",
        "core/docutils_snippets/docutils-0018", "core/docutils_snippets/docutils-0019",
        "core/docutils_snippets/docutils-0020", "core/docutils_snippets/docutils-0021",
        "core/docutils_snippets/docutils-0022", "core/docutils_snippets/docutils-0023",
        "core/docutils_snippets/docutils-0024", "core/docutils_snippets/docutils-0025",
        "core/docutils_snippets/docutils-0026", "core/docutils_snippets/docutils-0027",
        "core/docutils_snippets/docutils-0028", "core/docutils_snippets/docutils-0029",
        "core/docutils_snippets/docutils-0030", "core/docutils_snippets/docutils-0031",
        "core/docutils_snippets/docutils-0032", "core/docutils_snippets/docutils-0033",
        "core/docutils_snippets/docutils-0034", "core/docutils_snippets/docutils-0059",
        "core/docutils_snippets/docutils-0061", "core/docutils_snippets/docutils-0062",
        "core/docutils_snippets/docutils-0063", "core/docutils_snippets/docutils-0094",
        "core/docutils_snippets/docutils-0126", "core/docutils_snippets/docutils-0127",
        "core/docutils_snippets/docutils-0128", "core/docutils_snippets/docutils-0130",
        "core/docutils_snippets/docutils-0131", "core/docutils_snippets/docutils-0149",
        "core/docutils_snippets/docutils-0150", "core/docutils_snippets/docutils-0152",
        "core/docutils_snippets/docutils-0156", "core/docutils_snippets/docutils-0160",
        "core/docutils_snippets/docutils-0161", "core/docutils_snippets/docutils-0166",
        "core/docutils_snippets/docutils-0175", "core/docutils_snippets/docutils-0177",
        "core/docutils_snippets/docutils-0178", "core/docutils_snippets/docutils-0179",
        "core/docutils_snippets/docutils-0180", "core/docutils_snippets/docutils-0181",
        "core/docutils_snippets/docutils-0182", "core/docutils_snippets/docutils-0188",
        "core/docutils_snippets/docutils-0189", "core/docutils_snippets/docutils-0190",
        "core/docutils_snippets/docutils-0191", "core/docutils_snippets/docutils-0195",
        "core/docutils_snippets/docutils-0196", "core/docutils_snippets/docutils-0197",
        "core/docutils_snippets/docutils-0198", "core/docutils_snippets/docutils-0202",
        "core/docutils_snippets/docutils-0211", "core/docutils_snippets/docutils-0234",
        "core/docutils_snippets/docutils-0235", "core/docutils_snippets/docutils-0240",
        "core/docutils_snippets/docutils-0241", "core/docutils_snippets/docutils-0246",
        "core/docutils_snippets/docutils-0247", "core/docutils_snippets/docutils-0249",
        "core/docutils_snippets/docutils-0254", "core/docutils_snippets/docutils-0256",
        "core/docutils_snippets/docutils-0258", "core/docutils_snippets/docutils-0259",
        "core/docutils_snippets/docutils-0260", "core/docutils_snippets/docutils-0261",
        "core/docutils_snippets/docutils-0262", "core/docutils_snippets/docutils-0279",
        "core/docutils_snippets/docutils-0297", "core/docutils_snippets/docutils-0298",
        "core/docutils_snippets/docutils-0299", "core/docutils_snippets/docutils-0307",
        "core/docutils_snippets/docutils-0310", "core/docutils_snippets/docutils-0312",
        "core/docutils_snippets/docutils-0317", "core/docutils_snippets/docutils-0318",
        "core/docutils_snippets/docutils-0319", "core/docutils_snippets/docutils-0320",
        "core/docutils_snippets/docutils-0321", "core/docutils_snippets/docutils-0350",
        "core/docutils_snippets/docutils-0354", "core/docutils_snippets/docutils-0357",
        "core/docutils_snippets/docutils-0421", "core/docutils_snippets/docutils-0423",
        "core/docutils_snippets/docutils-0610", "core/docutils_snippets/docutils-0623",
        "core/docutils_snippets/docutils-0624", "core/docutils_snippets/docutils-0625",
        "core/docutils_snippets/docutils-0626", "core/docutils_snippets/docutils-0627",
        "core/docutils_snippets/docutils-0628", "core/docutils_snippets/docutils-0629",
        "core/docutils_snippets/docutils-0651", "core/docutils_snippets/docutils-0653",
        "core/docutils_snippets/docutils-0654", "core/docutils_snippets/docutils-0659",
        "core/docutils_snippets/docutils-0660", "core/docutils_snippets/docutils-0661",
        "core/docutils_snippets/docutils-0667", "core/docutils_snippets/docutils-0679",
        "core/docutils_snippets/docutils-0730", "core/docutils_snippets/docutils-0731",
        "core/docutils_snippets/docutils-0754", "core/docutils_snippets/docutils-0755",
        "core/docutils_snippets/docutils-0756", "core/docutils_snippets/docutils-0757",
        "core/docutils_snippets/docutils-0762", "core/docutils_snippets/docutils-0764",
        "core/docutils_snippets/docutils-0768", "core/docutils_snippets/docutils-0798",
        "core/sphinx_read_snippets/sphinx_read-0001", "core/sphinx_read_snippets/sphinx_read-0002",
        "core/sphinx_read_snippets/sphinx_read-0003", "core/sphinx_read_snippets/sphinx_read-0004",
        "core/sphinx_read_snippets/sphinx_read-0005", "core/sphinx_read_snippets/sphinx_read-0006",
        "core/sphinx_read_snippets/sphinx_read-0007", "core/sphinx_read_snippets/sphinx_read-0008",
        "core/sphinx_read_snippets/sphinx_read-0009", "core/sphinx_read_snippets/sphinx_read-0010",
        "core/sphinx_read_snippets/sphinx_read-0011", "core/sphinx_read_snippets/sphinx_read-0012",
        "core/sphinx_read_snippets/sphinx_read-0013", "core/sphinx_read_snippets/sphinx_read-0014",
        "core/sphinx_read_snippets/sphinx_read-0015", "core/sphinx_read_snippets/sphinx_read-0016",
        "core/sphinx_read_snippets/sphinx_read-0017", "core/sphinx_read_snippets/sphinx_read-0035",
        "core/sphinx_read_snippets/sphinx_read-0036", "core/sphinx_read_snippets/sphinx_read-0078",
        "core/sphinx_read_snippets/sphinx_read-0080", "core/sphinx_read_snippets/sphinx_read-0081",
        "core/sphinx_read_snippets/sphinx_read-0082", "core/sphinx_read_snippets/sphinx_read-0083",
        "core/sphinx_read_snippets/sphinx_read-0084", "core/sphinx_read_snippets/sphinx_read-0085",
        "core/sphinx_read_snippets/sphinx_read-0086", "core/sphinx_read_snippets/sphinx_read-0087",
        "core/sphinx_read_snippets/sphinx_read-0094", "core/sphinx_read_snippets/sphinx_read-0100",
        "core/sphinx_read_snippets/sphinx_read-0102", "core/sphinx_read_snippets/sphinx_read-0103",
        "core/sphinx_read_snippets/sphinx_read-0104", "core/sphinx_read_snippets/sphinx_read-0107",
        "core/sphinx_read_snippets/sphinx_read-0142", "core/sphinx_read_snippets/sphinx_read-0143",
        "core/sphinx_read_snippets/sphinx_read-0250", "core/sphinx_read_snippets/sphinx_read-0322",
        "core/sphinx_read_snippets/sphinx_read-0494", "core/sphinx_read_snippets/sphinx_read-0495",
        "core/sphinx_read_snippets/sphinx_read-0496", "core/sphinx_read_snippets/sphinx_read-0497",
        "core/sphinx_read_snippets/sphinx_read-0498", "core/sphinx_read_snippets/sphinx_read-0500",
        "core/sphinx_read_snippets/sphinx_read-0501", "core/sphinx_read_snippets/sphinx_read-0502",
        "core/sphinx_read_snippets/sphinx_read-0503", "core/sphinx_read_snippets/sphinx_read-0504",
        "core/sphinx_read_snippets/sphinx_read-0505", "core/sphinx_read_snippets/sphinx_read-0530",
        "core/sphinx_read_snippets/sphinx_read-0531", "core/sphinx_read_snippets/sphinx_read-0534",
        "core/sphinx_read_snippets/sphinx_read-0579", "core/sphinx_read_snippets/sphinx_read-0582",
        "core/sphinx_read_snippets/sphinx_read-0583", "core/sphinx_read_snippets/sphinx_read-0584",
        "core/sphinx_read_snippets/sphinx_read-0591", "core/sphinx_read_snippets/sphinx_read-0605",
        "core/sphinx_read_snippets/sphinx_read-0606", "core/sphinx_read_snippets/sphinx_read-0623",
        "core/sphinx_read_snippets/sphinx_read-0624", "core/sphinx_read_snippets/sphinx_read-0653",
        "core/sphinx_read_snippets/sphinx_read-0654", "core/sphinx_read_snippets/sphinx_read-0662",
        "core/sphinx_read_snippets/sphinx_read-0672", "core/sphinx_read_snippets/sphinx_read-0689",
        "core/sphinx_read_snippets/sphinx_read-0690", "core/sphinx_read_snippets/sphinx_read-0691",
        "core/sphinx_read_snippets/sphinx_read-0692", "core/sphinx_read_snippets/sphinx_read-0696",
        "core/sphinx_read_snippets/sphinx_read-0697", "core/sphinx_read_snippets/sphinx_read-0714",
        "core/sphinx_read_snippets/sphinx_read-0721", "core/sphinx_read_snippets/sphinx_read-0767",
        "core/sphinx_read_snippets/sphinx_read-0781", "core/sphinx_read_snippets/sphinx_read-0782",
        "core/sphinx_read_snippets/sphinx_read-0783", "core/sphinx_read_snippets/sphinx_read-0784",
        "core/sphinx_read_snippets/sphinx_read-0785", "core/sphinx_read_snippets/sphinx_read-0786",
        "core/sphinx_read_snippets/sphinx_read-0787", "core/sphinx_read_snippets/sphinx_read-0788",
        "core/sphinx_read_snippets/sphinx_read-0789", "core/sphinx_read_snippets/sphinx_read-0790",
    ];

    /// The lines added to `conf.py`, the source and the body.
    //
    // oracle: Sphinx 9.1.0.
    #[rustfmt::skip]
    const ROWS: &[(&str, &str, &str)] = &[
          // permalinks off
          ("html_permalinks = False\n",
           "T\n=\n\ntext\n\nSub\n---\n\nmore\n",
           "<section id=\"t\">\n<h1>T</h1>\n<p>text</p>\n<section id=\"sub\">\n<h2>Sub</h2>\n<p>more</p>\n</section>\n</section>\n"),
          // permalinks icon is raw
          ("html_permalinks_icon = '<span>#</span> & \"q\"'\n",
           "T\n=\n\ntext\n",
           "<section id=\"t\">\n<h1>T<a class=\"headerlink\" href=\"#t\" title=\"Link to this heading\"><span>#</span> & \"q\"</a></h1>\n<p>text</p>\n</section>\n"),
          // permalinks icon empty
          ("html_permalinks_icon = ''\n",
           "T\n=\n\ntext\n",
           "<section id=\"t\">\n<h1>T<a class=\"headerlink\" href=\"#t\" title=\"Link to this heading\"></a></h1>\n<p>text</p>\n</section>\n"),
          // section with two targets
          ("",
           ".. _explicit-a:\n.. _explicit-b:\n\nSection With Targets\n====================\n\ntext\n",
           "<section id=\"section-with-targets\">\n<span id=\"explicit-b\"></span><span id=\"explicit-a\"></span><h1>Section With Targets<a class=\"headerlink\" href=\"#section-with-targets\" title=\"Link to this heading\">¶</a></h1>\n<p>text</p>\n</section>\n"),
          // section, title and paragraph classes
          ("",
           ".. rst-class:: sec-a sec-b\n\nTitle\n=====\n\n.. rst-class:: special other\n\nParagraph with classes.\n\n.. rst-class:: language-python\n\nPara with language class.\n",
           "<section class=\"sec-a sec-b\" id=\"title\">\n<h1>Title<a class=\"headerlink\" href=\"#title\" title=\"Link to this heading\">¶</a></h1>\n<p class=\"special other\">Paragraph with classes.</p>\n<p lang=\"python\">Para with language class.</p>\n</section>\n"),
          // transition with a class
          ("",
           "Para.\n\n.. rst-class:: mytrans\n\n----\n\nMore.\n",
           "<p>Para.</p>\n<hr class=\"mytrans docutils\" />\n<p>More.</p>\n"),
          // text characters
          ("",
           "a & b < c > d \" e ' f @ g \u{a0} h — i\n",
           "<p>a &amp; b &lt; c &gt; d &quot; e ' f &#64; g \u{a0} h — i</p>\n"),
          // title needs escaping
          ("",
           "A & B <C> \"D\" @E\n==================\n\ntext\n",
           "<section id=\"a-b-c-d-e\">\n<h1>A &amp; B &lt;C&gt; &quot;D&quot; &#64;E<a class=\"headerlink\" href=\"#a-b-c-d-e\" title=\"Link to this heading\">¶</a></h1>\n<p>text</p>\n</section>\n"),
          // role classes on simple inline
          ("",
           ".. role:: myemph(emphasis)\n.. role:: mystrong(strong)\n.. role:: mysub(subscript)\n.. role:: mysup(superscript)\n.. role:: myt(title-reference)\n\n:myemph:`a` :mystrong:`b` :mysub:`c` :mysup:`d` :myt:`e`\n",
           "<p><em class=\"myemph\">a</em> <strong class=\"mystrong\">b</strong> <sub class=\"mysub\">c</sub> <sup class=\"mysup\">d</sup> <cite class=\"myt\">e</cite></p>\n"),
          // inline with classes and a language class
          ("",
           ".. role:: custom\n   :class: one language-fr two\n\n:custom:`x`\n",
           "<p><span class=\"one two\" lang=\"fr\">x</span></p>\n"),
          // abbreviation with markup characters
          ("",
           ":abbr:`A&B (x \"y\" <z> @w)`\n",
           "<p><abbr title=\"x &quot;y&quot; &lt;z&gt; &#64;w\">A&amp;B</abbr></p>\n"),
          // paragraph with three ids
          ("",
           ".. _a:\n.. _b:\n.. _c:\n\nPara with three ids.\n",
           "<p id=\"c\"><span id=\"b\"></span><span id=\"a\"></span>Para with three ids.</p>\n"),
          // ten levels
          ("",
           "L1\n===\n\nL2\n---\n\nL3\n~~~\n\nL4\n^^^\n\nL5\n\"\"\"\n\nL6\n'''\n\nL7\n+++\n\nL8\n:::\n\nL9\n###\n\nL10\n***\n\ntext\n",
           "<section id=\"l1\">\n<h1>L1<a class=\"headerlink\" href=\"#l1\" title=\"Link to this heading\">¶</a></h1>\n<section id=\"l2\">\n<h2>L2<a class=\"headerlink\" href=\"#l2\" title=\"Link to this heading\">¶</a></h2>\n<section id=\"l3\">\n<h3>L3<a class=\"headerlink\" href=\"#l3\" title=\"Link to this heading\">¶</a></h3>\n<section id=\"l4\">\n<h4>L4<a class=\"headerlink\" href=\"#l4\" title=\"Link to this heading\">¶</a></h4>\n<section id=\"l5\">\n<h5>L5<a class=\"headerlink\" href=\"#l5\" title=\"Link to this heading\">¶</a></h5>\n<section id=\"l6\">\n<h6>L6<a class=\"headerlink\" href=\"#l6\" title=\"Link to this heading\">¶</a></h6>\n<section id=\"l7\">\n<h6 aria-level=\"7\">L7<a class=\"headerlink\" href=\"#l7\" title=\"Link to this heading\">¶</a></h6>\n<section id=\"l8\">\n<h6 aria-level=\"8\">L8<a class=\"headerlink\" href=\"#l8\" title=\"Link to this heading\">¶</a></h6>\n<section id=\"l9\">\n<h6 aria-level=\"9\">L9<a class=\"headerlink\" href=\"#l9\" title=\"Link to this heading\">¶</a></h6>\n<section id=\"l10\">\n<h6 aria-level=\"10\">L10<a class=\"headerlink\" href=\"#l10\" title=\"Link to this heading\">¶</a></h6>\n<p>text</p>\n</section>\n</section>\n</section>\n</section>\n</section>\n</section>\n</section>\n</section>\n</section>\n</section>\n"),
      ];

    #[test]
    fn core_block_cases() {
        let mismatches = mismatches(&CORE_BLOCK_CASES);
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    fn body_of(rst: &str, conf: &str) -> String {
        translate_source(rst, conf).unwrap().output.body
    }

    #[test]
    fn core_block_rows() {
        for (conf, rst, body) in ROWS {
            assert_eq!(body_of(rst, conf), *body, "{rst}");
        }

        // "title with a contents backlink"
        let contents = ".. contents:: Table of Contents\n\nFirst\n=====\n\na\n\nSecond\n======\n\nSub\n---\n\nb\n";
        let body = body_of(contents, "");
        for title in [
            "<h1><a class=\"toc-backref\" href=\"#id1\" role=\"doc-backlink\">First</a><a class=\"headerlink\" href=\"#first\" title=\"Link to this heading\">¶</a></h1>\n",
            "<h2><a class=\"toc-backref\" href=\"#id3\" role=\"doc-backlink\">Sub</a><a class=\"headerlink\" href=\"#sub\" title=\"Link to this heading\">¶</a></h2>\n",
        ] {
            assert!(body.contains(title), "{body}");
        }

        // oracle: Sphinx 9.1.0.
        let body = body_of(contents, "html_permalinks = False\n");
        let title =
            "<h1><a class=\"toc-backref\" href=\"#id1\" role=\"doc-backlink\">First</a></h1>\n";
        assert!(body.contains(title), "{body}");
    }

    fn elem(kind: &'static str, children: Vec<Node>) -> Node {
        let mut node = Node::elem(kind, Span::ZERO);
        node.children = children;
        node
    }

    fn text(text: &str) -> Node {
        Node::text_node(text, Span::ZERO)
    }

    #[test]
    fn a_parent_renders_its_children() {
        let paragraph = elem("paragraph", vec![text("x")]);
        let root = elem("document", vec![elem("compound", vec![paragraph])]);
        let translated = translate_tree(root).unwrap();
        assert_eq!(
            translated.output.body,
            "<div class=\"compound\">\n<p>x</p>\n</div>\n"
        );
        assert_eq!(translated.records, []);
    }

    #[test]
    fn a_title_outside_the_ported_contexts_prints_its_text() {
        // A parent `visit_title` has no arm for.
        let compound = elem("compound", vec![elem("title", vec![text("T")])]);
        let translated = translate_tree(elem("document", vec![compound])).unwrap();
        assert_eq!(
            translated.output.body,
            "<div class=\"compound\">\nT</div>\n"
        );
    }

    /// What Sphinx writes inside the element that holds the paragraph.
    //
    // oracle: Sphinx 9.1.0.
    #[test]
    fn a_paragraph_alone_in_an_item_or_an_entry_ends_without_a_newline() {
        let p = |content| elem("paragraph", vec![text(content)]);
        let rows = [
            ("list_item", vec![p("a")], "<p>a</p>"),
            ("list_item", vec![p("a"), p("b")], "<p>a</p>\n<p>b</p>\n"),
            (
                "list_item",
                vec![p("a"), elem("comment", vec![])],
                "<p>a</p>\n",
            ),
            ("entry", vec![p("a")], "<p>a</p>"),
            ("entry", vec![p("b"), p("c")], "<p>b</p>\n<p>c</p>\n"),
            ("block_quote", vec![p("a")], "<p>a</p>\n"),
        ];
        for (kind, children, expected) in rows {
            let root = elem("document", vec![elem(kind, children)]);
            let body = translate_tree(root).unwrap().output.body;
            assert!(body.contains(expected), "{kind}: {body}");
            let newlines = body.matches("</p>\n").count();
            assert_eq!(newlines, expected.matches('\n').count(), "{kind}: {body}");
        }
    }
}
