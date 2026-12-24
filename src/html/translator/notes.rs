//! Footnotes and citations.
//!
//! `B` is `SP/docutils/writers/_html_base.py`, `SX`
//! `SP/sphinx/writers/html5.py`. Two settings have docutils' defaults here:
//! `footnote_references` is `brackets` and `footnote_backlinks` is on. Only a
//! `docutils.conf` changes them, which sphinx-ultra does not read.

use super::tag::Atts;
use super::{attrs, Close, Translator};
use crate::doctree::{kinds, Node};
use crate::rst::SphinxCrash;

/// Whether `sibling` belongs to the group of `node`: docutils wraps each run
/// of adjacent notes of one class. A node of any other kind ends the run,
/// also one that prints nothing.
fn continues_group(node: &Node, sibling: Option<&Node>) -> bool {
    sibling.is_some_and(|sibling| sibling.kind == node.kind)
}

/// `B:1100-1109`.
pub(crate) fn visit_footnote<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    if !continues_group(node, tr.previous_sibling()) {
        tr.body
            .push_str("<aside class=\"footnote-list brackets\">\n");
    }
    let atts = Atts::new()
        .classes(&["footnote", "brackets"])
        .attr("role", "doc-footnote");
    tr.starttag(node, "aside", "\n", atts);
    Ok(Close::Note)
}

/// `B:777-784`.
pub(crate) fn visit_citation<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    if !continues_group(node, tr.previous_sibling()) {
        tr.body
            .push_str("<div role=\"list\" class=\"citation-list\">\n");
    }
    let atts = Atts::new()
        .classes(&["citation"])
        .attr("role", "doc-biblioentry");
    tr.starttag(node, "div", "\n", atts);
    Ok(Close::Note)
}

/// `B:1111-1115`, `:786-790`: the group closes with the tag of its notes.
pub(crate) fn depart_note(tr: &mut Translator<'_>, node: &Node) -> Result<(), SphinxCrash> {
    let close = if node.kind == kinds::FOOTNOTE {
        "</aside>\n"
    } else {
        "</div>\n"
    };
    tr.body.push_str(close);
    if !continues_group(node, tr.next_sibling()) {
        tr.body.push_str(close);
    }
    Ok(())
}

/// The ids of the references to the note a label belongs to. docutils does
/// not encode them.
fn backlinks<'t>(tr: &Translator<'t>) -> &'t [String] {
    tr.parent().map_or(&[], |note| &note.attrs.backrefs)
}

/// `B:1229-1237`: a single backlink is the label itself.
pub(crate) fn visit_label<'t>(
    tr: &mut Translator<'t>,
    _node: &'t Node,
) -> Result<Close, SphinxCrash> {
    tr.body
        .push_str("<span class=\"label\"><span class=\"fn-bracket\">[</span>");
    if let [id] = backlinks(tr) {
        tr.body
            .push_str(&format!("<a role=\"doc-backlink\" href=\"#{id}\">"));
    }
    Ok(Close::Label)
}

/// `B:1239-1250`: several backlinks follow the label, numbered from 1.
pub(crate) fn depart_label(tr: &mut Translator<'_>, _node: &Node) -> Result<(), SphinxCrash> {
    let ids = backlinks(tr);
    if ids.len() == 1 {
        tr.body.push_str("</a>");
    }
    tr.body
        .push_str("<span class=\"fn-bracket\">]</span></span>\n");
    if ids.len() > 1 {
        let links: Vec<_> = (1..)
            .zip(ids)
            .map(|(number, id)| format!("<a role=\"doc-backlink\" href=\"#{id}\">{number}</a>"))
            .collect();
        tr.body.push_str(&format!(
            "<span class=\"backrefs\">({})</span>\n",
            links.join(",")
        ));
    }
    Ok(())
}

/// `SX:1026-1034`, `B:1124-1126`. The read of this crate gives every
/// reference it leaves in the tree a `refid`; it makes one without a footnote
/// a `problematic`. Sphinx reaches the `KeyError` by an `include` with
/// `:parser: rst` and by a translated title, neither of which is read here.
pub(crate) fn visit_footnote_reference<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let Some(refid) = attrs::text(node, "refid") else {
        return Err(tr.crash("KeyError", "'refid'".to_string()));
    };
    let atts = Atts::new()
        .classes(&["footnote-reference", "brackets"])
        .attr("role", "doc-noteref")
        .attr("href", format!("#{refid}"));
    tr.starttag(node, "a", "", atts);
    tr.body.push_str("<span class=\"fn-bracket\">[</span>");
    Ok(Close::Tag("<span class=\"fn-bracket\">]</span></a>"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctree::{AttrValue, Span};
    use crate::html::translator::golden::{mismatches, translate_source, translate_tree};

    // oracle: `S5b/plan5b2/probes/p06_goldens.out`, "T23 footnotes and
    // citations": the built snippet cases whose tree holds a kind of this
    // file and otherwise only kinds of `core.rs` and `inline.rs`.
    #[rustfmt::skip]
    const NOTE_CASES: [&str; 24] = [
        "core/docutils_snippets/docutils-0280", "core/docutils_snippets/docutils-0281",
        "core/docutils_snippets/docutils-0282", "core/docutils_snippets/docutils-0283",
        "core/docutils_snippets/docutils-0284", "core/docutils_snippets/docutils-0285",
        "core/docutils_snippets/docutils-0286", "core/docutils_snippets/docutils-0287",
        "core/docutils_snippets/docutils-0289", "core/docutils_snippets/docutils-0291",
        "core/docutils_snippets/docutils-0292", "core/docutils_snippets/docutils-0293",
        "core/docutils_snippets/docutils-0294", "core/docutils_snippets/docutils-0295",
        "core/docutils_snippets/docutils-0368", "core/docutils_snippets/docutils-0375",
        "core/docutils_snippets/docutils-0615", "core/docutils_snippets/docutils-0616",
        "core/docutils_snippets/docutils-0617", "core/sphinx_read_snippets/sphinx_read-0522",
        "core/sphinx_read_snippets/sphinx_read-0647", "core/sphinx_read_snippets/sphinx_read-0648",
        "core/sphinx_read_snippets/sphinx_read-0649", "core/sphinx_read_snippets/sphinx_read-0650",
    ];

    /// The cases that also hold a block quote, a list, a topic or a table.
    const NOTE_CASES_WITH_BLOCKS: [&str; 7] = [
        "core/docutils_snippets/docutils-0288",
        "core/docutils_snippets/docutils-0290",
        "core/docutils_snippets/docutils-0359",
        "core/docutils_snippets/docutils-0360",
        "core/docutils_snippets/docutils-0372",
        "core/sphinx_read_snippets/sphinx_read-0637",
        "core/sphinx_read_snippets/sphinx_read-0652",
    ];

    /// The lines added to `conf.py`, the source and the body.
    //
    // oracle: `S5b/plan5b2/probes/p06_notes.out`, "the rows as one constant".
    #[rustfmt::skip]
    const ROWS: &[(&str, &str, &str)] = &[
        // no reference: a plain label
        ("",
         ".. [1] One.\n",
         "<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id1\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n</aside>\n"),
        // one reference: the label is the backlink
        ("",
         "A [1]_.\n\n.. [1] One.\n",
         "<p>A <a class=\"footnote-reference brackets\" href=\"#id2\" id=\"id1\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a>.</p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id1\">1</a><span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n</aside>\n"),
        // two references: a backrefs span
        ("",
         "A [1]_ and B [1]_.\n\n.. [1] One.\n",
         "<p>A <a class=\"footnote-reference brackets\" href=\"#id3\" id=\"id1\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a> and B <a class=\"footnote-reference brackets\" href=\"#id3\" id=\"id2\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a>.</p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id3\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<span class=\"backrefs\">(<a role=\"doc-backlink\" href=\"#id1\">1</a>,<a role=\"doc-backlink\" href=\"#id2\">2</a>)</span>\n<p>One.</p>\n</aside>\n</aside>\n"),
        // three references
        ("",
         "A [1]_, [1]_ and [1]_.\n\n.. [1] One.\n",
         "<p>A <a class=\"footnote-reference brackets\" href=\"#id4\" id=\"id1\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a>, <a class=\"footnote-reference brackets\" href=\"#id4\" id=\"id2\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a> and <a class=\"footnote-reference brackets\" href=\"#id4\" id=\"id3\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a>.</p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id4\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<span class=\"backrefs\">(<a role=\"doc-backlink\" href=\"#id1\">1</a>,<a role=\"doc-backlink\" href=\"#id2\">2</a>,<a role=\"doc-backlink\" href=\"#id3\">3</a>)</span>\n<p>One.</p>\n</aside>\n</aside>\n"),
        // auto-numbered, named, symbol
        ("",
         "a [#]_ b [#n]_ c [*]_ d [*]_ e [#n]_\n\n.. [#] auto\n.. [#n] named\n.. [*] sym1\n.. [*] sym2\n",
         "<p>a <a class=\"footnote-reference brackets\" href=\"#id6\" id=\"id1\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a> b <a class=\"footnote-reference brackets\" href=\"#n\" id=\"id2\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></a> c <a class=\"footnote-reference brackets\" href=\"#id7\" id=\"id3\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>*<span class=\"fn-bracket\">]</span></a> d <a class=\"footnote-reference brackets\" href=\"#id8\" id=\"id4\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>†<span class=\"fn-bracket\">]</span></a> e <a class=\"footnote-reference brackets\" href=\"#n\" id=\"id5\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></a></p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id6\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id1\">1</a><span class=\"fn-bracket\">]</span></span>\n<p>auto</p>\n</aside>\n<aside class=\"footnote brackets\" id=\"n\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<span class=\"backrefs\">(<a role=\"doc-backlink\" href=\"#id2\">1</a>,<a role=\"doc-backlink\" href=\"#id5\">2</a>)</span>\n<p>named</p>\n</aside>\n<aside class=\"footnote brackets\" id=\"id7\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id3\">*</a><span class=\"fn-bracket\">]</span></span>\n<p>sym1</p>\n</aside>\n<aside class=\"footnote brackets\" id=\"id8\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id4\">†</a><span class=\"fn-bracket\">]</span></span>\n<p>sym2</p>\n</aside>\n</aside>\n"),
        // footnote body: two paragraphs and a list; an empty footnote
        ("",
         "x [1]_ y [2]_\n\n.. [1] First para.\n\n   Second para.\n\n   - item\n\n.. [2]\n",
         "<p>x <a class=\"footnote-reference brackets\" href=\"#id3\" id=\"id1\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a> y <a class=\"footnote-reference brackets\" href=\"#id4\" id=\"id2\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></a></p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id3\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id1\">1</a><span class=\"fn-bracket\">]</span></span>\n<p>First para.</p>\n<p>Second para.</p>\n<ul class=\"simple\">\n<li><p>item</p></li>\n</ul>\n</aside>\n<aside class=\"footnote brackets\" id=\"id4\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id2\">2</a><span class=\"fn-bracket\">]</span></span>\n</aside>\n</aside>\n"),
        // two adjacent footnotes: one wrapper
        ("",
         ".. [1] One.\n.. [2] Two.\n",
         "<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id1\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<p>Two.</p>\n</aside>\n</aside>\n"),
        // a comment between two footnotes splits the group
        ("",
         ".. [1] One.\n\n.. a comment\n\n.. [2] Two.\n",
         "<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id1\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n</aside>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<p>Two.</p>\n</aside>\n</aside>\n"),
        // an inline-less target between two footnotes splits the group
        ("",
         ".. [1] One.\n\n.. _tgt: https://example.org/\n\n.. [2] Two.\n",
         "<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id1\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n</aside>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<p>Two.</p>\n</aside>\n</aside>\n"),
        // a target with an id of its own between two footnotes
        ("",
         ".. [1] One.\n\n.. _tgt:\n\n.. [2] Two.\n",
         "<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id1\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n</aside>\n<span class=\"target\" id=\"tgt\"></span><aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<p>Two.</p>\n</aside>\n</aside>\n"),
        // a substitution definition between two footnotes
        ("",
         ".. [1] One.\n\n.. |s| replace:: text\n\n.. [2] Two.\n",
         "<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id1\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n</aside>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<p>Two.</p>\n</aside>\n</aside>\n"),
        // a paragraph between two footnotes
        ("",
         ".. [1] One.\n\npara\n\n.. [2] Two.\n",
         "<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id1\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n</aside>\n<p>para</p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<p>Two.</p>\n</aside>\n</aside>\n"),
        // a footnote, a citation, a footnote: three wrappers
        ("",
         ".. [1] One.\n.. [CIT] Cit.\n.. [2] Two.\n",
         "<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id1\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n</aside>\n<div role=\"list\" class=\"citation-list\">\n<div class=\"citation\" id=\"cit\" role=\"doc-biblioentry\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>CIT<span class=\"fn-bracket\">]</span></span>\n<p>Cit.</p>\n</div>\n</div>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<p>Two.</p>\n</aside>\n</aside>\n"),
        // two citations: one wrapper; a comment splits
        ("",
         ".. [A1] a\n.. [B2] b\n\n.. c\n\n.. [C3] c\n",
         "<div role=\"list\" class=\"citation-list\">\n<div class=\"citation\" id=\"a1\" role=\"doc-biblioentry\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>A1<span class=\"fn-bracket\">]</span></span>\n<p>a</p>\n</div>\n<div class=\"citation\" id=\"b2\" role=\"doc-biblioentry\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>B2<span class=\"fn-bracket\">]</span></span>\n<p>b</p>\n</div>\n</div>\n<div role=\"list\" class=\"citation-list\">\n<div class=\"citation\" id=\"c3\" role=\"doc-biblioentry\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>C3<span class=\"fn-bracket\">]</span></span>\n<p>c</p>\n</div>\n</div>\n"),
        // footnotes in a block quote and after it
        ("",
         "text\n\n   quoted [1]_\n\n   .. [1] In quote.\n   .. [2] Also.\n\n.. [3] Outside.\n",
         "<p>text</p>\n<blockquote>\n<div><p>quoted <a class=\"footnote-reference brackets\" href=\"#id2\" id=\"id1\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a></p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id1\">1</a><span class=\"fn-bracket\">]</span></span>\n<p>In quote.</p>\n</aside>\n<aside class=\"footnote brackets\" id=\"id3\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<p>Also.</p>\n</aside>\n</aside>\n</div></blockquote>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id4\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>3<span class=\"fn-bracket\">]</span></span>\n<p>Outside.</p>\n</aside>\n</aside>\n"),
        // index directive between two footnotes
        ("",
         ".. [1] One.\n\n.. index:: x\n\n.. [2] Two.\n",
         "<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id1\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n</aside>\n<span class=\"target\" id=\"index-0\"></span><aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<p>Two.</p>\n</aside>\n</aside>\n"),
        // rst-class on a footnote and on a citation
        ("",
         ".. rst-class:: myfoot language-fr\n\n.. [1] One.\n\n.. rst-class:: mycit\n\n.. [CIT] Cit.\n",
         "<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets myfoot\" id=\"id1\" lang=\"fr\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n</aside>\n<div role=\"list\" class=\"citation-list\">\n<div class=\"citation mycit\" id=\"cit\" role=\"doc-biblioentry\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>CIT<span class=\"fn-bracket\">]</span></span>\n<p>Cit.</p>\n</div>\n</div>\n"),
        // a named footnote has one id; a target before a footnote
        ("",
         "x [#note]_ and note_\n\n.. [#note] Named.\n\n.. _before:\n\n.. [5] Five.\n",
         "<p>x <a class=\"footnote-reference brackets\" href=\"#note\" id=\"id1\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a> and <a class=\"reference internal\" href=\"#note\">note</a></p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"note\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id1\">1</a><span class=\"fn-bracket\">]</span></span>\n<p>Named.</p>\n</aside>\n</aside>\n<span class=\"target\" id=\"before\"></span><aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>5<span class=\"fn-bracket\">]</span></span>\n<p>Five.</p>\n</aside>\n</aside>\n"),
        // a citation with two references
        ("",
         "See [CIT2002]_ and [CIT2002]_.\n\n.. [CIT2002] Body & <more>.\n",
         "<p>See <a class=\"reference internal\" href=\"#cit2002\" id=\"id1\"><span>[CIT2002]</span></a> and <a class=\"reference internal\" href=\"#cit2002\" id=\"id2\"><span>[CIT2002]</span></a>.</p>\n<div role=\"list\" class=\"citation-list\">\n<div class=\"citation\" id=\"cit2002\" role=\"doc-biblioentry\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>CIT2002<span class=\"fn-bracket\">]</span></span>\n<span class=\"backrefs\">(<a role=\"doc-backlink\" href=\"#id1\">1</a>,<a role=\"doc-backlink\" href=\"#id2\">2</a>)</span>\n<p>Body &amp; &lt;more&gt;.</p>\n</div>\n</div>\n"),
        // citation labels need escaping? (a label is a name)
        ("",
         "See [a.b-c_d]_.\n\n.. [a.b-c_d] Body.\n",
         "<p>See <a class=\"reference internal\" href=\"#a-b-c-d\" id=\"id1\"><span>[a.b-c_d]</span></a>.</p>\n<div role=\"list\" class=\"citation-list\">\n<div class=\"citation\" id=\"a-b-c-d\" role=\"doc-biblioentry\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id1\">a.b-c_d</a><span class=\"fn-bracket\">]</span></span>\n<p>Body.</p>\n</div>\n</div>\n"),
        // a footnote reference in a title, in emphasis-free text, and next to punctuation
        ("",
         "Title [1]_\n==========\n\ntext[1]_, more [#]_.\n\n.. [1] One.\n.. [#] Auto.\n",
         "<section id=\"title-1\">\n<h1>Title <a class=\"footnote-reference brackets\" href=\"#id3\" id=\"id1\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a><a class=\"headerlink\" href=\"#title-1\" title=\"Link to this heading\">¶</a></h1>\n<p>text[1]_, more <a class=\"footnote-reference brackets\" href=\"#id4\" id=\"id2\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></a>.</p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id3\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id1\">1</a><span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n<aside class=\"footnote brackets\" id=\"id4\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id2\">2</a><span class=\"fn-bracket\">]</span></span>\n<p>Auto.</p>\n</aside>\n</aside>\n</section>\n"),
        // missing footnotes and citations
        ("",
         "a [9]_ b [#]_ c [#nope]_ d [*]_ e [NOCIT]_\n",
         "<p>a <a href=\"#id10\"><span class=\"problematic\" id=\"id1\">[9]_</span></a> b <a href=\"#id6\"><span class=\"problematic\" id=\"id7\"><span id=\"id2\"></span>[#]_</span></a> c <a href=\"#id11\"><span class=\"problematic\" id=\"id3\">[#nope]_</span></a> d <a href=\"#id8\"><span class=\"problematic\" id=\"id9\"><span id=\"id4\"></span>[*]_</span></a> e <span id=\"id5\">[NOCIT]</span></p>\n"),
        // trim_footnote_reference_space is not set: the space stays
        ("",
         "word [1]_ end\n\n.. [1] One.\n",
         "<p>word <a class=\"footnote-reference brackets\" href=\"#id2\" id=\"id1\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a> end</p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id1\">1</a><span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n</aside>\n"),
        // header and footer
        ("",
         ".. header:: Head *text* :math:`x`\n\n.. footer:: Foot text [1]_\n\nBody text [1]_.\n\n.. [1] Note.\n",
         "<p>Body text <a class=\"footnote-reference brackets\" href=\"#id3\" id=\"id2\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a>.</p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id3\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<span class=\"backrefs\">(<a role=\"doc-backlink\" href=\"#id1\">1</a>,<a role=\"doc-backlink\" href=\"#id2\">2</a>)</span>\n<p>Note.</p>\n</aside>\n</aside>\n"),
    ];

    /// Notes inside other blocks, and blocks inside notes; the columns are
    /// those of [`ROWS`].
    //
    // oracle: `S5b/t23/probe_shapes.out`, "the rows as one constant".
    #[rustfmt::skip]
    const SHAPES: &[(&str, &str, &str)] = &[
        // in list items
        ("",
         "- item [1]_\n\n  .. [1] One.\n\n- .. [2] Two.\n  .. [3] Three.\n\n- plain\n",
         "<ul>\n<li><p>item <a class=\"footnote-reference brackets\" href=\"#id2\" id=\"id1\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a></p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id1\">1</a><span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n</aside>\n</li>\n<li><aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id3\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<p>Two.</p>\n</aside>\n<aside class=\"footnote brackets\" id=\"id4\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>3<span class=\"fn-bracket\">]</span></span>\n<p>Three.</p>\n</aside>\n</aside>\n</li>\n<li><p>plain</p></li>\n</ul>\n"),
        // in a list whose class is compact
        ("",
         ".. rst-class:: compact\n\n- item\n\n  .. [1] One.\n\n     More.\n\n- .. [2] Two.\n",
         "<ul class=\"compact simple\">\n<li><p>item</p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id1\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n<p>More.</p>\n</aside>\n</aside>\n</li>\n<li><aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<p>Two.</p>\n</aside>\n</aside>\n</li>\n</ul>\n"),
        // in a field body, a definition, a note
        ("",
         "p\n\n:f: .. [1] One.\n\nterm\n   .. [2] Two.\n\n.. note::\n\n   .. [3] Three.\n   .. [C] Cit.\n",
         "<p>p</p>\n<dl class=\"field-list\">\n<dt class=\"field-odd\">f<span class=\"colon\">:</span></dt>\n<dd class=\"field-odd\"><aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id1\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n</aside>\n</dd>\n</dl>\n<dl>\n<dt>term</dt><dd><aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<p>Two.</p>\n</aside>\n</aside>\n</dd>\n</dl>\n<div class=\"admonition note\">\n<p class=\"admonition-title\">Note</p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id3\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>3<span class=\"fn-bracket\">]</span></span>\n<p>Three.</p>\n</aside>\n</aside>\n<div role=\"list\" class=\"citation-list\">\n<div class=\"citation\" id=\"c\" role=\"doc-biblioentry\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>C<span class=\"fn-bracket\">]</span></span>\n<p>Cit.</p>\n</div>\n</div>\n</div>\n"),
        // in table cells
        ("",
         "+----------+-----------+\n| x [1]_   | .. [1] A  |\n|          | .. [2] B  |\n+----------+-----------+\n| .. [3] C | y         |\n|          |           |\n|          | .. [K] D  |\n+----------+-----------+\n",
         "<table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td><p>x <a class=\"footnote-reference brackets\" href=\"#id2\" id=\"id1\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a></p></td>\n<td><aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id1\">1</a><span class=\"fn-bracket\">]</span></span>\n<p>A</p>\n</aside>\n<aside class=\"footnote brackets\" id=\"id3\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<p>B</p>\n</aside>\n</aside>\n</td>\n</tr>\n<tr class=\"row-even\"><td><aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id4\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>3<span class=\"fn-bracket\">]</span></span>\n<p>C</p>\n</aside>\n</aside>\n</td>\n<td><p>y</p>\n<div role=\"list\" class=\"citation-list\">\n<div class=\"citation\" id=\"k\" role=\"doc-biblioentry\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>K<span class=\"fn-bracket\">]</span></span>\n<p>D</p>\n</div>\n</div>\n</td>\n</tr>\n</tbody>\n</table>\n"),
        // the first child is no paragraph
        ("highlight_language = 'none'\n",
         "a [1]_ b [1]_ c [2]_ d [K]_ e [K]_\n\n.. [1]\n   - item\n\n.. [2] ::\n\n      code\n\n.. [K]\n   +---+\n   | t |\n   +---+\n",
         "<p>a <a class=\"footnote-reference brackets\" href=\"#id6\" id=\"id1\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a> b <a class=\"footnote-reference brackets\" href=\"#id6\" id=\"id2\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a> c <a class=\"footnote-reference brackets\" href=\"#id7\" id=\"id3\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></a> d <a class=\"reference internal\" href=\"#k\" id=\"id4\"><span>[K]</span></a> e <a class=\"reference internal\" href=\"#k\" id=\"id5\"><span>[K]</span></a></p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id6\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<span class=\"backrefs\">(<a role=\"doc-backlink\" href=\"#id1\">1</a>,<a role=\"doc-backlink\" href=\"#id2\">2</a>)</span>\n<ul class=\"simple\">\n<li><p>item</p></li>\n</ul>\n</aside>\n<aside class=\"footnote brackets\" id=\"id7\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id3\">2</a><span class=\"fn-bracket\">]</span></span>\n<p>code</p>\n</aside>\n</aside>\n<div role=\"list\" class=\"citation-list\">\n<div class=\"citation\" id=\"k\" role=\"doc-biblioentry\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>K<span class=\"fn-bracket\">]</span></span>\n<span class=\"backrefs\">(<a role=\"doc-backlink\" href=\"#id4\">1</a>,<a role=\"doc-backlink\" href=\"#id5\">2</a>)</span>\n<table class=\"docutils align-default\">\n<tbody>\n<tr class=\"row-odd\"><td><p>t</p></td>\n</tr>\n</tbody>\n</table>\n</div>\n</div>\n"),
        // a footnote in a footnote, a citation in a footnote
        ("",
         ".. [1] One.\n\n   .. [2] Two.\n   .. [3] Three.\n\n   .. [C] Cit.\n.. [4] Four.\n",
         "<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id1\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<p>Two.</p>\n</aside>\n<aside class=\"footnote brackets\" id=\"id3\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>3<span class=\"fn-bracket\">]</span></span>\n<p>Three.</p>\n</aside>\n</aside>\n<div role=\"list\" class=\"citation-list\">\n<div class=\"citation\" id=\"c\" role=\"doc-biblioentry\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>C<span class=\"fn-bracket\">]</span></span>\n<p>Cit.</p>\n</div>\n</div>\n</aside>\n<aside class=\"footnote brackets\" id=\"id4\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>4<span class=\"fn-bracket\">]</span></span>\n<p>Four.</p>\n</aside>\n</aside>\n"),
        // an empty citation; empty footnotes
        ("",
         "a [K]_ b [1]_ c [1]_\n\n.. [K]\n.. [1]\n.. [2]\n",
         "<p>a <a class=\"reference internal\" href=\"#k\" id=\"id1\"><span>[K]</span></a> b <a class=\"footnote-reference brackets\" href=\"#id4\" id=\"id2\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a> c <a class=\"footnote-reference brackets\" href=\"#id4\" id=\"id3\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a></p>\n<div role=\"list\" class=\"citation-list\">\n<div class=\"citation\" id=\"k\" role=\"doc-biblioentry\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#id1\">K</a><span class=\"fn-bracket\">]</span></span>\n</div>\n</div>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id4\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<span class=\"backrefs\">(<a role=\"doc-backlink\" href=\"#id2\">1</a>,<a role=\"doc-backlink\" href=\"#id3\">2</a>)</span>\n</aside>\n<aside class=\"footnote brackets\" id=\"id5\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n</aside>\n</aside>\n"),
        // only blocks do not split the group
        ("",
         ".. [1] One.\n\n.. only:: html\n\n   .. [2] Two.\n\n.. only:: latex\n\n   .. [3] Three.\n\n.. [4] Four.\n",
         "<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id1\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<p>One.</p>\n</aside>\n<aside class=\"footnote brackets\" id=\"id2\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<p>Two.</p>\n</aside>\n</aside>\n<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id4\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>4<span class=\"fn-bracket\">]</span></span>\n<p>Four.</p>\n</aside>\n</aside>\n"),
        // a citation referred to by a footnote
        ("",
         ".. [#] See [K]_ and [#n]_.\n.. [#n] Also [K]_ and [#n]_.\n\n.. [K] Cit [#n]_.\n",
         "<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"id1\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n<p>See <a class=\"reference internal\" href=\"#k\" id=\"id2\"><span>[K]</span></a> and <a class=\"footnote-reference brackets\" href=\"#n\" id=\"id3\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></a>.</p>\n</aside>\n<aside class=\"footnote brackets\" id=\"n\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></span>\n<span class=\"backrefs\">(<a role=\"doc-backlink\" href=\"#id3\">1</a>,<a role=\"doc-backlink\" href=\"#id5\">2</a>,<a role=\"doc-backlink\" href=\"#id6\">3</a>)</span>\n<p>Also <a class=\"reference internal\" href=\"#k\" id=\"id4\"><span>[K]</span></a> and <a class=\"footnote-reference brackets\" href=\"#n\" id=\"id5\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></a>.</p>\n</aside>\n</aside>\n<div role=\"list\" class=\"citation-list\">\n<div class=\"citation\" id=\"k\" role=\"doc-biblioentry\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>K<span class=\"fn-bracket\">]</span></span>\n<span class=\"backrefs\">(<a role=\"doc-backlink\" href=\"#id2\">1</a>,<a role=\"doc-backlink\" href=\"#id4\">2</a>)</span>\n<p>Cit <a class=\"footnote-reference brackets\" href=\"#n\" id=\"id6\" role=\"doc-noteref\"><span class=\"fn-bracket\">[</span>2<span class=\"fn-bracket\">]</span></a>.</p>\n</div>\n</div>\n"),
    ];

    #[test]
    fn note_cases() {
        let mismatches = mismatches(&NOTE_CASES);
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    #[test]
    fn note_cases_with_blocks() {
        let mismatches = mismatches(&NOTE_CASES_WITH_BLOCKS);
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    fn assert_rows(rows: &[(&str, &str, &str)]) {
        for (conf, rst, body) in rows {
            let translated = translate_source(rst, conf).unwrap();
            assert_eq!(translated.output.body, *body, "{conf}{rst}");
            assert_eq!(translated.records, [], "{conf}{rst}");
        }
    }

    #[test]
    fn note_rows() {
        assert_rows(ROWS);
    }

    #[test]
    fn notes_in_blocks_and_blocks_in_notes() {
        assert_rows(SHAPES);
    }

    fn elem(kind: &'static str, children: Vec<Node>) -> Node {
        let mut node = Node::elem(kind, Span::ZERO);
        node.children = children;
        node
    }

    fn marked(mut node: Node, ids: &[&str], backrefs: &[&str]) -> Node {
        node.attrs.ids = ids.iter().map(|id| id.to_string()).collect();
        node.attrs.backrefs = backrefs.iter().map(|id| id.to_string()).collect();
        node
    }

    fn text(content: &str) -> Node {
        Node::text_node(content, Span::ZERO)
    }

    fn label(content: &str) -> Node {
        elem("label", vec![text(content)])
    }

    fn footnote(content: &str) -> Node {
        elem("footnote", vec![label(content)])
    }

    fn translate_children(children: Vec<Node>) -> Result<String, SphinxCrash> {
        translate_tree(elem("document", children)).map(|translated| {
            assert_eq!(translated.records, []);
            translated.output.body
        })
    }

    // oracle: `S5b/t23/probe_shapes.out`, "hand-built trees".
    #[test]
    fn hand_built_shapes() {
        let mut classed_label = marked(label("1"), &["x"], &[]);
        classed_label.attrs.classes = vec!["y".to_string()];
        let mut reference = marked(
            elem("footnote_reference", vec![text("1")]),
            &["i", "j"],
            &[],
        );
        reference.attrs.classes = vec!["z".to_string()];
        reference.set("refid", AttrValue::Str("a&b".to_string()));
        for (node, expected) in [
            (
                marked(footnote("1"), &["a", "b"], &[]),
                "<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"a\" role=\"doc-footnote\">\n<span id=\"b\"></span><span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n</aside>\n</aside>\n",
            ),
            (
                marked(elem("citation", vec![label("K")]), &["a", "b"], &["r&<\"", "s"]),
                "<div role=\"list\" class=\"citation-list\">\n<div class=\"citation\" id=\"a\" role=\"doc-biblioentry\">\n<span id=\"b\"></span><span class=\"label\"><span class=\"fn-bracket\">[</span>K<span class=\"fn-bracket\">]</span></span>\n<span class=\"backrefs\">(<a role=\"doc-backlink\" href=\"#r&<\"\">1</a>,<a role=\"doc-backlink\" href=\"#s\">2</a>)</span>\n</div>\n</div>\n",
            ),
            (
                label("1"),
                "<span class=\"label\"><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></span>\n",
            ),
            (
                marked(elem("footnote", vec![classed_label]), &["a"], &["r&<\""]),
                "<aside class=\"footnote-list brackets\">\n<aside class=\"footnote brackets\" id=\"a\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span><a role=\"doc-backlink\" href=\"#r&<\"\">1</a><span class=\"fn-bracket\">]</span></span>\n</aside>\n</aside>\n",
            ),
            (
                elem("paragraph", vec![reference]),
                "<p><a class=\"footnote-reference brackets z\" href=\"#a&amp;b\" id=\"i\" role=\"doc-noteref\"><span id=\"j\"></span><span class=\"fn-bracket\">[</span>1<span class=\"fn-bracket\">]</span></a></p>\n",
            ),
        ] {
            assert_eq!(translate_children(vec![node]), Ok(expected.to_string()));
        }

        let without_refid = elem("footnote_reference", vec![text("1")]);
        let crash = translate_children(vec![elem("paragraph", vec![without_refid])]).unwrap_err();
        assert_eq!(crash.exception, "KeyError");
        assert_eq!(crash.message, "'refid'");
    }

    /// A group opens and closes by a note's place among its own parent's
    /// children, which the walk keeps.
    //
    // oracle: `S5b/t23/probe_shapes.out`, "groups".
    #[test]
    fn groups_follow_the_place_among_the_siblings() {
        let opened = "<aside class=\"footnote-list brackets\">\n";
        let note = |content: &str| {
            format!("<aside class=\"footnote brackets\" role=\"doc-footnote\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>{content}<span class=\"fn-bracket\">]</span></span>\n</aside>\n")
        };
        let closed = "</aside>\n";
        let citation = "<div role=\"list\" class=\"citation-list\">\n<div class=\"citation\" role=\"doc-biblioentry\">\n<span class=\"label\"><span class=\"fn-bracket\">[</span>K<span class=\"fn-bracket\">]</span></span>\n</div>\n</div>\n";
        let body = translate_children(vec![
            footnote("1"),
            elem(
                "block_quote",
                vec![
                    elem("paragraph", vec![text("a")]),
                    footnote("2"),
                    footnote("3"),
                ],
            ),
            elem("comment", vec![footnote("4")]),
            footnote("5"),
            elem("citation", vec![label("K")]),
            footnote("6"),
        ])
        .unwrap();
        let expected = [
            opened,
            &note("1"),
            closed,
            "<blockquote>\n<div><p>a</p>\n",
            opened,
            &note("2"),
            &note("3"),
            closed,
            "</div></blockquote>\n",
            opened,
            &note("5"),
            closed,
            citation,
            opened,
            &note("6"),
            closed,
        ];
        assert_eq!(body, expected.concat());
    }
}
