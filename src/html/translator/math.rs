//! Mathematics, written for MathJax.
//!
//! `MJ` is `SP/sphinx/ext/mathjax.py`, `SX` `SP/sphinx/writers/html5.py`,
//! whose visitors (`SX:994-1022`) call the ones of the math renderer.
//! MathJax is the only renderer ported.

use super::escape::{encode, push_encoded};
use super::tag::Atts;
use super::{attrs, Close, Translator};
use crate::doctree::Node;
use crate::rst::SphinxCrash;
use crate::utils::py_isspace;

const CLASS: &str = "math notranslate nohighlight";

/// `mathjax_inline[0]` and `[1]`, or those of `mathjax_display`: the text
/// before and after an equation, written as it stands. A configured list may
/// be shorter.
fn delimiters<'d>(
    tr: &Translator<'_>,
    configured: &'d [String],
) -> Result<(&'d str, &'d str), SphinxCrash> {
    match configured {
        [open, close, ..] => Ok((open, close)),
        _ => Err(list_index_error(tr)),
    }
}

/// Python's end of a read past the items of a list.
fn list_index_error(tr: &Translator<'_>) -> SphinxCrash {
    tr.crash("IndexError", "list index out of range".to_string())
}

/// `html_visit_math` (`MJ:36-46`).
pub(crate) fn visit_math<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.has_maths = true;
    tr.starttag(node, "span", "", Atts::new().class(CLASS));
    let (open, close) = delimiters(tr, &tr.cx.config.mathjax_inline)?;
    tr.body.push_str(open);
    push_encoded(&mut tr.body, &node.astext_docutils());
    tr.body.push_str(close);
    tr.body.push_str("</span>");
    Ok(Close::Skip)
}

/// `html_visit_displaymath` (`MJ:49-78`).
pub(crate) fn visit_math_block<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.has_maths = true;
    tr.starttag(node, "div", "\n", Atts::new().class(CLASS));
    let text = node.astext_docutils();
    // `node.get('no-wrap', node.get('nowrap', False))`
    let key = match node.get("no-wrap") {
        Some(_) => "no-wrap",
        None => "nowrap",
    };
    if attrs::flag(node, key) {
        push_encoded(&mut tr.body, &text);
        tr.body.push_str("</div>");
        return Ok(Close::Skip);
    }

    // Python's `None`, the number of an equation without a label, reads as
    // no integer.
    if let Some(number) = attrs::int(node, "number").filter(|number| *number != 0) {
        push_number(tr, node, number)?;
    }
    let (open, close) = delimiters(tr, &tr.cx.config.mathjax_display)?;
    tr.body.push_str(open);
    push_equation(&mut tr.body, &text);
    tr.body.push_str(close);
    tr.body.push_str("</div>\n");
    Ok(Close::Skip)
}

/// The number of an equation, with its permalink: `get_node_equation_number`
/// (`SP/sphinx/util/math.py:14-27`) and `add_permalink_ref` (`SX:461-466`).
///
/// An equation can have a number and no id in Sphinx: the transform that
/// gives it the id of its target passes over a target in a paragraph, which
/// is where a description's `:returns:` field and `versionadded` put it
/// (`S5b/t24/probe_noid.out`), and so it is in this crate's read.
fn push_number(tr: &mut Translator<'_>, node: &Node, number: i64) -> Result<(), SphinxCrash> {
    let cx = tr.cx;
    let id = node.attrs.ids.first();
    let text = if cx.config.math_numfig && cx.config.numfig {
        // `node['ids'][0]`
        let id = id.ok_or_else(|| list_index_error(tr))?;
        let figures = cx.env.toc_fignumbers.get(cx.docname);
        let equations = figures.and_then(|figures| figures.get("displaymath"));
        let numbers = equations.and_then(|numbers| numbers.get(id));
        // A document outside the toctrees has no numbers.
        let numbers = numbers.map_or(&[][..], Vec::as_slice);
        equation_number(numbers, &cx.config.math_numsep)
    } else {
        number.to_string()
    };
    tr.body.push_str(&format!("<span class=\"eqno\">({text})"));
    if let Some(id) = id.filter(|_| cx.config.html_permalinks) {
        let icon = &cx.config.html_permalinks_icon;
        tr.body.push_str(&format!(
            "<a class=\"headerlink\" href=\"#{id}\" title=\"Link to this equation\">{icon}</a>"
        ));
    }
    tr.body.push_str("</span>");
    Ok(())
}

/// A number of the figure numbering as an equation prints it
/// (`SP/sphinx/util/math.py:21-25`): `numsep` stands before the last part.
pub(crate) fn equation_number(number: &[u32], numsep: &str) -> String {
    let mut text = String::new();
    for (at, part) in number.iter().enumerate() {
        if at > 0 {
            text.push_str(if at + 1 == number.len() { numsep } else { "." });
        }
        text.push_str(&part.to_string());
    }
    text
}

/// The equations of a block, which blank lines separate: more than one are
/// aligned, and one that has line breaks is split at them.
fn push_equation(body: &mut String, text: &str) {
    let parts = text.split("\n\n");
    let parts: Vec<&str> = parts.filter(|part| !part.chars().all(py_isspace)).collect();
    let aligned = parts.len() > 1;
    if aligned {
        body.push_str(r" \begin{align}\begin{aligned}");
    }
    for (at, part) in parts.iter().enumerate() {
        let part = encode(part);
        if part.contains(r"\\") {
            body.push_str(r"\begin{split}");
            body.push_str(&part);
            body.push_str(r"\end{split}");
        } else {
            body.push_str(&part);
        }
        if at + 1 < parts.len() {
            body.push_str(r"\\");
        }
    }
    if aligned {
        body.push_str(r"\end{aligned}\end{align} ");
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::doctree::{kinds, AttrValue, Doctree, Span};
    use crate::env::BuildEnvironment;
    use crate::html::config::{HtmlConfig, WriterConfig};
    use crate::html::context::test_config;
    use crate::html::translator::golden::{
        mismatches, translate_doctree, translate_source, translated,
    };

    // oracle: `S5b/plan5b2/probes/p06_goldens.out`, "T24 math": the built
    // snippet cases whose tree holds a formula.
    #[rustfmt::skip]
    const MATH_CASES: [&str; 14] = [
        "core/docutils_snippets/docutils-0273", "core/docutils_snippets/docutils-0511",
        "core/docutils_snippets/docutils-0512", "core/docutils_snippets/docutils-0513",
        "core/docutils_snippets/docutils-0514", "core/docutils_snippets/docutils-0515",
        "core/docutils_snippets/docutils-0516", "core/sphinx_read_snippets/sphinx_read-0105",
        "core/sphinx_read_snippets/sphinx_read-0258", "core/sphinx_read_snippets/sphinx_read-0259",
        "core/sphinx_read_snippets/sphinx_read-0260", "core/sphinx_read_snippets/sphinx_read-0261",
        "core/sphinx_read_snippets/sphinx_read-0516", "core/sphinx_read_snippets/sphinx_read-0560",
    ];

    #[test]
    fn math_cases() {
        let mismatches = mismatches(&MATH_CASES);
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
        for case in MATH_CASES {
            assert!(translated(case, "index").output.has_maths, "{case}");
        }
    }

    /// The lines added to `conf.py`, the source and the body.
    //
    // oracle: `S5b/plan5b2/probes/p06_math.out`, "the single-document rows
    // as one constant".
    #[rustfmt::skip]
    const ROWS: &[(&str, &str, &str)] = &[
        // inline math is encoded
        ("",
         "a :math:`a < b & c > d \"q\" @x` b :math:`x^2`\n",
         "<p>a <span class=\"math notranslate nohighlight\">\\(a &lt; b &amp; c &gt; d &quot;q&quot; &#64;x\\)</span> b <span class=\"math notranslate nohighlight\">\\(x^2\\)</span></p>\n"),
        // inline math with a role class
        ("",
         ".. role:: m(math)\n   :class: big language-fr\n\n:m:`x`\n",
         "<p><span class=\"big math notranslate nohighlight\" lang=\"fr\">\\(x\\)</span></p>\n"),
        // mathjax_inline
        ("mathjax_inline = ['$', '$']\n",
         ":math:`x` and :math:`y`\n",
         "<p><span class=\"math notranslate nohighlight\">$x$</span> and <span class=\"math notranslate nohighlight\">$y$</span></p>\n"),
        // mathjax_inline needs no escaping
        ("mathjax_inline = ['<b>&', '\"</b>']\n",
         ":math:`x`\n",
         "<p><span class=\"math notranslate nohighlight\"><b>&x\"</b></span></p>\n"),
        // mathjax_inline as a tuple with three items
        ("mathjax_inline = ('(', ')', 'unused')\n",
         ":math:`x`\n",
         "<p><span class=\"math notranslate nohighlight\">(x)</span></p>\n"),
        // no math: has_maths is false
        ("",
         "text\n",
         "<p>text</p>\n"),
        // inline math in a title
        ("",
         "T :math:`x`\n============\n\ntext\n",
         "<section id=\"t-x\">\n<h1>T <span class=\"math notranslate nohighlight\">\\(x\\)</span><a class=\"headerlink\" href=\"#t-x\" title=\"Link to this heading\">¶</a></h1>\n<p>text</p>\n</section>\n"),
        // plain
        ("",
         ".. math::\n\n   a + b\n",
         "<div class=\"math notranslate nohighlight\">\n\\[a + b\\]</div>\n"),
        // labelled
        ("",
         ".. math::\n   :label: eq1\n\n   E = mc^2\n",
         "<div class=\"math notranslate nohighlight\" id=\"equation-eq1\">\n<span class=\"eqno\">(1)<a class=\"headerlink\" href=\"#equation-eq1\" title=\"Link to this equation\">¶</a></span>\\[E = mc^2\\]</div>\n"),
        // labelled, permalinks off
        ("html_permalinks = False\n",
         ".. math::\n   :label: eq1\n\n   E = mc^2\n",
         "<div class=\"math notranslate nohighlight\" id=\"equation-eq1\">\n<span class=\"eqno\">(1)</span>\\[E = mc^2\\]</div>\n"),
        // labelled, permalinks icon
        ("html_permalinks_icon = '<b>#</b>'\n",
         ".. math::\n   :label: eq1\n\n   E = mc^2\n",
         "<div class=\"math notranslate nohighlight\" id=\"equation-eq1\">\n<span class=\"eqno\">(1)<a class=\"headerlink\" href=\"#equation-eq1\" title=\"Link to this equation\"><b>#</b></a></span>\\[E = mc^2\\]</div>\n"),
        // label needing an id
        ("",
         ".. math::\n   :label: My Eq.1\n\n   x\n",
         "<div class=\"math notranslate nohighlight\" id=\"equation-my-eq-1\">\n<span class=\"eqno\">(1)<a class=\"headerlink\" href=\"#equation-my-eq-1\" title=\"Link to this equation\">¶</a></span>\\[x\\]</div>\n"),
        // two labelled and one plain: numbers
        ("",
         ".. math::\n   :label: a\n\n   x\n\n.. math::\n\n   y\n\n.. math::\n   :label: b\n\n   z\n",
         "<div class=\"math notranslate nohighlight\" id=\"equation-a\">\n<span class=\"eqno\">(1)<a class=\"headerlink\" href=\"#equation-a\" title=\"Link to this equation\">¶</a></span>\\[x\\]</div>\n<div class=\"math notranslate nohighlight\">\n\\[y\\]</div>\n<div class=\"math notranslate nohighlight\" id=\"equation-b\">\n<span class=\"eqno\">(2)<a class=\"headerlink\" href=\"#equation-b\" title=\"Link to this equation\">¶</a></span>\\[z\\]</div>\n"),
        // nowrap
        ("",
         ".. math::\n   :nowrap:\n\n   \\begin{eqnarray}\n   a & < & b\n   \\end{eqnarray}\n\nafter\n",
         "<div class=\"math notranslate nohighlight\">\n\\begin{eqnarray}\na &amp; &lt; &amp; b\n\\end{eqnarray}</div><p>after</p>\n"),
        // nowrap with a label: no number
        ("",
         ".. math::\n   :nowrap:\n   :label: nw\n\n   x\n",
         "<div class=\"math notranslate nohighlight\" id=\"equation-nw\">\nx</div>"),
        // no-wrap spelling
        ("",
         ".. math::\n   :no-wrap:\n\n   x\n",
         "<div class=\"math notranslate nohighlight\">\nx</div>"),
        // class and name
        ("",
         ".. math::\n   :class: eq language-fr\n   :name: my eq\n\n   x^2\n",
         "<div class=\"eq math notranslate nohighlight\" id=\"my-eq\" lang=\"fr\">\n<span id=\"equation-my-eq\"></span><span class=\"eqno\">(1)<a class=\"headerlink\" href=\"#my-eq\" title=\"Link to this equation\">¶</a></span>\\[x^2\\]</div>\n"),
        // two parts
        ("",
         ".. math::\n\n   a = 1\n\n   b = 2\n",
         "<div class=\"math notranslate nohighlight\">\n\\[ \\begin{align}\\begin{aligned}a = 1\\\\b = 2\\end{aligned}\\end{align} \\]</div>\n"),
        // three parts, one with a line break
        ("",
         ".. math::\n\n   a = 1\n\n   b = 2 \\\\\n   c = 3\n\n   d < e\n",
         "<div class=\"math notranslate nohighlight\">\n\\[ \\begin{align}\\begin{aligned}a = 1\\\\\\begin{split}b = 2 \\\\\nc = 3\\end{split}\\\\d &lt; e\\end{aligned}\\end{align} \\]</div>\n"),
        // one part with a line break
        ("",
         ".. math::\n\n   a = 1 \\\\\n   b = 2\n",
         "<div class=\"math notranslate nohighlight\">\n\\[\\begin{split}a = 1 \\\\\nb = 2\\end{split}\\]</div>\n"),
        // argument and content
        ("",
         ".. math:: e^{i\\pi} + 1 = 0\n\n   second\n",
         "<div class=\"math notranslate nohighlight\">\n\\[ \\begin{align}\\begin{aligned}e^{i\\pi} + 1 = 0\\\\second\\end{aligned}\\end{align} \\]</div>\n"),
        // argument only
        ("",
         ".. math:: a & b < c\n",
         "<div class=\"math notranslate nohighlight\">\n\\[a &amp; b &lt; c\\]</div>\n"),
        // mathjax_display
        ("mathjax_display = ['$$', '$$']\n",
         ".. math::\n   :label: l\n\n   x\n",
         "<div class=\"math notranslate nohighlight\" id=\"equation-l\">\n<span class=\"eqno\">(1)<a class=\"headerlink\" href=\"#equation-l\" title=\"Link to this equation\">¶</a></span>$$x$$</div>\n"),
        // math_number_all
        ("math_number_all = True\n",
         ".. math::\n\n   x\n\n.. math::\n\n   y\n",
         "<div class=\"math notranslate nohighlight\" id=\"equation-index-0\">\n<span class=\"eqno\">(1)<a class=\"headerlink\" href=\"#equation-index-0\" title=\"Link to this equation\">¶</a></span>\\[x\\]</div>\n<div class=\"math notranslate nohighlight\" id=\"equation-index-1\">\n<span class=\"eqno\">(2)<a class=\"headerlink\" href=\"#equation-index-1\" title=\"Link to this equation\">¶</a></span>\\[y\\]</div>\n"),
        // math in a list item and in a table cell
        ("",
         "- .. math::\n\n     x\n\n- :math:`y`\n\n+------------+\n| :math:`z`  |\n+------------+\n",
         "<ul>\n<li><div class=\"math notranslate nohighlight\">\n\\[x\\]</div>\n</li>\n<li><p><span class=\"math notranslate nohighlight\">\\(y\\)</span></p></li>\n</ul>\n<table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td><p><span class=\"math notranslate nohighlight\">\\(z\\)</span></p></td>\n</tr>\n</tbody>\n</table>\n"),
        // empty label
        ("",
         ".. math::\n   :label:\n\n   x\n",
         "<div class=\"math notranslate nohighlight\" id=\"equation-index-0\">\n<span class=\"eqno\">(1)<a class=\"headerlink\" href=\"#equation-index-0\" title=\"Link to this equation\">¶</a></span>\\[x\\]</div>\n"),
        // no content
        ("",
         ".. math::\n\ntext\n",
         "<div class=\"math notranslate nohighlight\">\n\\[\\]</div>\n<p>text</p>\n"),
        // an empty part between two blank-line pairs is dropped
        ("",
         ".. math::\n\n   a\n\n\n\n   b\n\n\n   c\n",
         "<div class=\"math notranslate nohighlight\">\n\\[ \\begin{align}\\begin{aligned}a\\\\b\\\\\nc\\end{aligned}\\end{align} \\]</div>\n"),
        // a block in a header sets has_maths
        ("",
         ".. header::\n\n   .. math::\n\n      h\n\nbody\n",
         "<p>body</p>\n"),
        // numfig without sections: the number of the figure numbering
        ("numfig = True\n",
         ".. math::\n   :label: a\n\n   x\n\n.. math::\n   :label: b\n\n   y\n",
         "<div class=\"math notranslate nohighlight\" id=\"equation-a\">\n<span class=\"eqno\">(1)<a class=\"headerlink\" href=\"#equation-a\" title=\"Link to this equation\">¶</a></span>\\[x\\]</div>\n<div class=\"math notranslate nohighlight\" id=\"equation-b\">\n<span class=\"eqno\">(2)<a class=\"headerlink\" href=\"#equation-b\" title=\"Link to this equation\">¶</a></span>\\[y\\]</div>\n"),
        // numfig, math_numfig off: the equation's own number
        ("numfig = True\nmath_numfig = False\n",
         ".. math::\n   :label: a\n\n   x\n\n.. math::\n   :label: b\n\n   y\n",
         "<div class=\"math notranslate nohighlight\" id=\"equation-a\">\n<span class=\"eqno\">(1)<a class=\"headerlink\" href=\"#equation-a\" title=\"Link to this equation\">¶</a></span>\\[x\\]</div>\n<div class=\"math notranslate nohighlight\" id=\"equation-b\">\n<span class=\"eqno\">(2)<a class=\"headerlink\" href=\"#equation-b\" title=\"Link to this equation\">¶</a></span>\\[y\\]</div>\n"),
    ];

    #[test]
    fn math_rows() {
        for (conf, rst, body) in ROWS {
            let translated = translate_source(rst, conf).unwrap();
            assert_eq!(translated.output.body, *body, "{conf}{rst}");
            assert_eq!(translated.output.has_maths, *rst != "text\n", "{rst}");
            assert_eq!(translated.records, [], "{rst}");
        }
    }

    // oracle: `S5b/plan5b2/probes/p06_math.out`, the numbered rows.
    #[test]
    fn equation_number_rows() {
        for (number, numsep, expected) in [
            (&[1, 1][..], ".", "1.1"),
            (&[1, 1], "-", "1-1"),
            (&[1, 1, 2], "::", "1.1::2"),
            (&[3], "-", "3"),
            (&[], "-", ""),
            (&[1, 2, 3], "", "1.23"),
        ] {
            assert_eq!(equation_number(number, numsep), expected, "{number:?}");
        }
    }

    // oracle: `S5b/t24/probe_parts.out`.
    #[test]
    fn a_part_of_white_space_is_dropped() {
        for (text, expected) in [
            (
                "a\n\n \u{1c}\n\nb",
                r" \begin{align}\begin{aligned}a\\b\end{aligned}\end{align} ",
            ),
            (" \u{a0}\n\n c ", " c "),
        ] {
            let mut body = String::new();
            push_equation(&mut body, text);
            assert_eq!(body, expected, "{text:?}");
        }
    }

    // oracle: `S5b/plan5b2/probes/p06_c8.out`, "row 8: delimiters".
    #[test]
    fn a_short_delimiter_list_is_an_index_error() {
        const INLINE: &str = ":math:`x`\n";
        const DISPLAY: &str = ".. math::\n\n   x\n";
        const NOWRAP: &str = ".. math::\n   :nowrap:\n\n   x\n";
        for (rst, conf) in [
            (INLINE, "mathjax_inline = ['$']\n"),
            (INLINE, "mathjax_inline = []\n"),
            (DISPLAY, "mathjax_display = ['$$']\n"),
            (DISPLAY, "mathjax_display = []\n"),
        ] {
            let crash = translate_source(rst, conf).unwrap_err();
            assert_eq!(crash.exception, "IndexError", "{conf}");
            assert_eq!(crash.message, "list index out of range", "{conf}");
            assert_eq!(crash.category, None, "{conf}");
            assert!(!crash.deliberate, "{conf}");
        }
        for (rst, conf) in [
            (NOWRAP, "mathjax_display = ['$$']\n"),
            (INLINE, "mathjax_display = ['$$']\n"),
            (DISPLAY, "mathjax_inline = ['$']\n"),
        ] {
            assert!(translate_source(rst, conf).is_ok(), "{conf}{rst}");
        }
    }

    // oracle: `S5b/t24/probe_noid.out`. The tree is built by hand; the
    // read builds it for an equation in a version change or a `py` field
    // (tests/e2e_cli.rs, `a_numbered_equation_without_an_id_ends_a_numfig_build`).
    #[test]
    fn a_number_without_an_id_has_no_link_and_no_figure_number() {
        let translate = |conf: &str| {
            let (dir, config) = test_config(conf, &[]);
            let mut equation = Node::elem("math_block", Span::ZERO);
            equation.set("number", AttrValue::Int(1));
            equation.children.push(Node::text_node("x", Span::ZERO));
            let mut root = Node::elem(kinds::DOCUMENT, Span::ZERO);
            root.children.push(equation);
            let doctree = Doctree {
                root,
                sources: vec!["<SRCDIR>/index.rst".to_string()],
            };
            translate_doctree(
                &WriterConfig::new(&HtmlConfig::new(&config, dir.path()), &config),
                "index",
                &doctree,
                Path::new("<SRCDIR>/index.rst"),
                Path::new("<SRCDIR>"),
                &BuildEnvironment::default(),
            )
        };
        let page = "<div class=\"math notranslate nohighlight\">\n\
                    <span class=\"eqno\">(1)</span>\\[x\\]</div>\n";
        for conf in ["", "numfig = True\nmath_numfig = False\n"] {
            assert_eq!(translate(conf).unwrap().output.body, page, "{conf}");
        }
        let crash = translate("numfig = True\n").unwrap_err();
        assert_eq!(crash.to_string(), "IndexError: list index out of range");
    }

    // oracle: `S5b/plan5b2/probes/p06_notes.out`, "header and footer".
    #[test]
    fn the_header_and_footer_probe_sets_has_maths() {
        let rst = ".. header:: Head *text* :math:`x`\n\n.. footer:: Foot text [1]_\n\n\
                   Body text [1]_.\n\n.. [1] Note.\n";
        assert!(translate_source(rst, "").unwrap().output.has_maths);
    }
}
