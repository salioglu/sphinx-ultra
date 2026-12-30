//! Literals, references, targets, raw text, meta lines and the document's
//! decoration.
//!
//! `B` is `SP/docutils/writers/_html_base.py`, `H5`
//! `SP/docutils/writers/html5_polyglot/__init__.py`, `SX`
//! `SP/sphinx/writers/html5.py`.

use super::escape::{cloak_mailto, encode};
use super::tag::{self, Atts};
use super::{attrs, code, numbering, Close, Translator};
use crate::doctree::{is_text_element, kinds as node_kinds, AttrValue, Node};
use crate::rst::SphinxCrash;
use crate::utils::py_split;

const LITERAL_CLASS: &str = "docutils literal notranslate";

pub(crate) fn has_class(node: &Node, class: &str) -> bool {
    node.attrs.classes.iter().any(|name| name == class)
}

/// `isinstance(node.parent, nodes.TextElement)`.
fn in_text_element(tr: &Translator<'_>) -> bool {
    tr.parent()
        .is_some_and(|parent| is_text_element(parent.kind))
}

/// The kinds whose visit half raises `SkipNode` at once: `SX:369-372`,
/// `SX:805-814`, `B:1601-1603`.
pub(crate) fn visit_skipped<'t>(
    _tr: &mut Translator<'t>,
    _node: &'t Node,
) -> Result<Close, SphinxCrash> {
    Ok(Close::Skip)
}

/// `SX:676-701`.
pub(crate) fn visit_literal<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    if has_class(node, "kbd") {
        tr.starttag(node, "kbd", "", Atts::new().class(LITERAL_CLASS));
        return Ok(Close::Tag("</kbd>"));
    }
    let language = attrs::text(node, "language").filter(|language| !language.is_empty());
    let Some(language) = language.filter(|_| has_class(node, "code")) else {
        tr.starttag(node, "code", "", Atts::new().class(LITERAL_CLASS));
        tr.protect_literal_text += 1;
        return Ok(Close::Literal);
    };
    let code = code::inline(tr, node, language)?;
    let class = format!("docutils literal highlight highlight-{language}");
    tr.starttag(node, "code", "", Atts::new().class(&class));
    tr.body.push_str(&code);
    tr.body.push_str("</code>");
    Ok(Close::Skip)
}

/// `SX:703-708`, of a literal whose text is protected.
pub(crate) fn depart_literal(tr: &mut Translator<'_>, _node: &Node) -> Result<(), SphinxCrash> {
    tr.protect_literal_text -= 1;
    tr.body.push_str("</code>");
    Ok(())
}

/// The `href` of a reference to `refuri` (`SX:330-337`). From one that is
/// cloaked on, the translator is in a mailto link.
pub(crate) fn reference_href(tr: &mut Translator<'_>, refuri: &str) -> String {
    if tr.settings.cloak_email_addresses && refuri.starts_with("mailto:") {
        // Set before the tag is built: its attributes are cloaked too.
        tr.in_mailto = true;
        cloak_mailto(refuri)
    } else if refuri.is_empty() {
        "#".to_string()
    } else {
        refuri.to_string()
    }
}

/// `SX:324-360`.
pub(crate) fn visit_reference<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let refuri = attrs::text(node, "refuri");
    let internal = attrs::flag(node, "internal") || refuri.is_none();
    let href = if let Some(refuri) = refuri {
        reference_href(tr, refuri)
    } else if let Some(refid) = attrs::text(node, "refid") {
        format!("#{refid}")
    } else {
        let message = "References must have \"refuri\" or \"refid\" attribute.";
        return Err(tr.crash("AssertionError", message.to_string()));
    };
    let around_image = !in_text_element(tr);
    if around_image
        && !matches!(node.children.as_slice(), [child] if child.kind == node_kinds::IMAGE)
    {
        return Err(tr.crash("AssertionError", String::new()));
    }
    let class = match (internal, around_image) {
        (true, false) => "reference internal",
        (false, false) => "reference external",
        (true, true) => "reference internal image-reference",
        (false, true) => "reference external image-reference",
    };
    let mut atts = Atts::new().class(class).attr("href", href);
    for (attribute, name) in [("reftitle", "title"), ("target", "target"), ("rel", "rel")] {
        if let Some(value) = attrs::text(node, attribute) {
            atts = atts.attr(name, value);
        }
    }
    tr.starttag(node, "a", "", atts);
    numbering::add_link_secnumber(tr, node)?;
    Ok(Close::Reference)
}

/// `B:1539-1543`.
pub(crate) fn depart_reference(tr: &mut Translator<'_>, _node: &Node) -> Result<(), SphinxCrash> {
    tr.body.push_str("</a>");
    if !in_text_element(tr) {
        tr.body.push('\n');
    }
    tr.in_mailto = false;
    Ok(())
}

/// `B:1682-1692`: a target that points elsewhere prints its children only.
pub(crate) fn visit_target<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    if ["refuri", "refid", "refname"]
        .iter()
        .any(|key| node.get(key).is_some())
    {
        return Ok(Close::None);
    }
    tr.starttag(node, "span", "", Atts::new().class("target"));
    Ok(Close::Tag("</span>"))
}

/// `B:1492-1502`. docutils does not encode the `refid`.
pub(crate) fn visit_problematic<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let refid = attrs::text(node, "refid");
    if let Some(refid) = refid {
        tr.body.push_str(&format!("<a href=\"#{refid}\">"));
    }
    tr.starttag(node, "span", "", Atts::new().class("problematic"));
    Ok(Close::Tag(if refid.is_some() {
        "</span></a>"
    } else {
        "</span>"
    }))
}

/// `B:1504-1516`: raw HTML as it stands, in an element only for its classes.
/// No newline follows, and the ids of a node without classes are lost.
pub(crate) fn visit_raw<'t>(tr: &mut Translator<'t>, node: &'t Node) -> Result<Close, SphinxCrash> {
    let format = attrs::text(node, "format").unwrap_or_default();
    if py_split(format).any(|format| format == "html") {
        let html = node.astext_docutils();
        if node.attrs.classes.is_empty() {
            tr.body.push_str(&html);
        } else {
            let tagname = if in_text_element(tr) { "span" } else { "div" };
            tr.starttag(node, tagname, "", Atts::new());
            tr.body.push_str(&format!("{html}</{tagname}>"));
        }
    }
    Ok(Close::Skip)
}

/// `B:1129-1136`: a section number, less its trailing no-break spaces.
pub(crate) fn visit_generated<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    if !has_class(node, "sectnum") {
        return Ok(Close::None);
    }
    let number = node.astext_docutils();
    let number = encode(number.trim_end_matches('\u{a0}'));
    tr.body
        .push_str(&format!("<span class=\"sectnum\">{number} </span>"));
    Ok(Close::Skip)
}

/// `H5:326-333`: a line of the page's head. The attributes, whose names the
/// source chooses, are keywords of docutils' `emptytag`: a `class` is read as
/// one, a `suffix` stands for the newline after the tag, and the name of
/// another parameter ends the build ([`meta_crash`]).
pub(crate) fn visit_meta<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    if let Some((exception, message)) = meta_crash(node) {
        return Err(tr.crash(exception, message));
    }
    let mut atts = Atts::new();
    for (name, value) in &node.attrs.extra {
        atts = match (name.as_ref(), value) {
            ("class", AttrValue::Str(class)) => atts.class(class),
            ("suffix", _) => atts,
            (name, value) => atts.attr(name, attrs::py_str(value)),
        };
    }
    if let Some(lang) = node.get("lang") {
        atts = atts.attr("xml:lang", attrs::py_str(lang));
    }
    let suffix = attrs::text(node, "suffix").unwrap_or("\n");
    let line = tag::emptytag(node, "meta", suffix, atts, tr.in_mailto);
    tr.meta.push_str(&line);
    Ok(Close::None)
}

/// The exception and the message of Python for a `meta` attribute that
/// `emptytag` (`B:616-618`) or `starttag` (`B:550-585`) cannot take as a
/// keyword, in the order they reach the names. Python names the first of
/// `self`, `node` and `tagname` in the source; the doctree keeps attributes
/// sorted, so of two of them this is the first by name.
fn meta_crash(node: &Node) -> Option<(&'static str, String)> {
    let has = |name| node.get(name).is_some();
    if let Some(name) = ["node", "self", "tagname"]
        .into_iter()
        .find(|name| has(name))
    {
        let message =
            format!("HTMLTranslator.emptytag() got multiple values for argument '{name}'");
        return Some(("TypeError", message));
    }
    let (exception, message) = if has("empty") {
        (
            "TypeError",
            "docutils.writers._html_base.HTMLTranslator.starttag() got multiple values for keyword argument 'empty'",
        )
    } else if has("classes") {
        (
            "TypeError",
            "can only concatenate str (not \"list\") to str",
        )
    } else if has("id") {
        ("AssertionError", "")
    } else if has("ids") {
        ("AttributeError", "'str' object has no attribute 'extend'")
    } else {
        return None;
    };
    Some((exception, message.to_string()))
}

/// `B:875-879`.
pub(crate) fn visit_decoration<'t>(
    _tr: &mut Translator<'t>,
    _node: &'t Node,
) -> Result<Close, SphinxCrash> {
    Ok(Close::None)
}

/// The header and the footer (`H5:218-241`), which Sphinx's pages do not
/// print. Their children are walked all the same: a `meta` line, a record or
/// a formula inside counts for the page.
pub(crate) fn visit_discarded<'t>(
    tr: &mut Translator<'t>,
    _node: &'t Node,
) -> Result<Close, SphinxCrash> {
    Ok(Close::Discard {
        start: tr.body.len(),
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::diagnostics::DiagnosticSink;
    use crate::doctree::{AttrValue, Doctree, Node, Span};
    use crate::env::BuildEnvironment;
    use crate::html::config::{HtmlConfig, WriterConfig};
    use crate::html::context::test_config;
    use crate::html::translator::golden::{mismatches, translate_source, translate_tree};
    use crate::html::translator::media::NO_IMAGES;
    use crate::html::translator::{render_partial, translate, WriteCx, VIEWPORT_META};

    // oracle: `S5b/plan5b2/probes/p02_goldens.out`, section B: the built
    // snippet cases whose resolved tree holds only the kinds of `core.rs`
    // and of this file, at least one of this file.
    #[rustfmt::skip]
    const CORE_INLINE_CASES: [&str; 210] = [
        "core/docutils_snippets/docutils-0114", "core/docutils_snippets/docutils-0121",
        "core/docutils_snippets/docutils-0124", "core/docutils_snippets/docutils-0125",
        "core/docutils_snippets/docutils-0144", "core/docutils_snippets/docutils-0145",
        "core/docutils_snippets/docutils-0157", "core/docutils_snippets/docutils-0158",
        "core/docutils_snippets/docutils-0167", "core/docutils_snippets/docutils-0176",
        "core/docutils_snippets/docutils-0183", "core/docutils_snippets/docutils-0184",
        "core/docutils_snippets/docutils-0185", "core/docutils_snippets/docutils-0186",
        "core/docutils_snippets/docutils-0187", "core/docutils_snippets/docutils-0192",
        "core/docutils_snippets/docutils-0193", "core/docutils_snippets/docutils-0194",
        "core/docutils_snippets/docutils-0203", "core/docutils_snippets/docutils-0204",
        "core/docutils_snippets/docutils-0212", "core/docutils_snippets/docutils-0213",
        "core/docutils_snippets/docutils-0214", "core/docutils_snippets/docutils-0215",
        "core/docutils_snippets/docutils-0216", "core/docutils_snippets/docutils-0217",
        "core/docutils_snippets/docutils-0218", "core/docutils_snippets/docutils-0219",
        "core/docutils_snippets/docutils-0220", "core/docutils_snippets/docutils-0221",
        "core/docutils_snippets/docutils-0222", "core/docutils_snippets/docutils-0223",
        "core/docutils_snippets/docutils-0224", "core/docutils_snippets/docutils-0225",
        "core/docutils_snippets/docutils-0226", "core/docutils_snippets/docutils-0227",
        "core/docutils_snippets/docutils-0228", "core/docutils_snippets/docutils-0229",
        "core/docutils_snippets/docutils-0230", "core/docutils_snippets/docutils-0231",
        "core/docutils_snippets/docutils-0232", "core/docutils_snippets/docutils-0233",
        "core/docutils_snippets/docutils-0236", "core/docutils_snippets/docutils-0237",
        "core/docutils_snippets/docutils-0238", "core/docutils_snippets/docutils-0239",
        "core/docutils_snippets/docutils-0242", "core/docutils_snippets/docutils-0243",
        "core/docutils_snippets/docutils-0244", "core/docutils_snippets/docutils-0245",
        "core/docutils_snippets/docutils-0248", "core/docutils_snippets/docutils-0250",
        "core/docutils_snippets/docutils-0251", "core/docutils_snippets/docutils-0252",
        "core/docutils_snippets/docutils-0253", "core/docutils_snippets/docutils-0255",
        "core/docutils_snippets/docutils-0257", "core/docutils_snippets/docutils-0263",
        "core/docutils_snippets/docutils-0264", "core/docutils_snippets/docutils-0265",
        "core/docutils_snippets/docutils-0266", "core/docutils_snippets/docutils-0267",
        "core/docutils_snippets/docutils-0268", "core/docutils_snippets/docutils-0269",
        "core/docutils_snippets/docutils-0270", "core/docutils_snippets/docutils-0271",
        "core/docutils_snippets/docutils-0272", "core/docutils_snippets/docutils-0274",
        "core/docutils_snippets/docutils-0275", "core/docutils_snippets/docutils-0276",
        "core/docutils_snippets/docutils-0277", "core/docutils_snippets/docutils-0302",
        "core/docutils_snippets/docutils-0364", "core/docutils_snippets/docutils-0369",
        "core/docutils_snippets/docutils-0370", "core/docutils_snippets/docutils-0439",
        "core/docutils_snippets/docutils-0440", "core/docutils_snippets/docutils-0517",
        "core/docutils_snippets/docutils-0518", "core/docutils_snippets/docutils-0568",
        "core/docutils_snippets/docutils-0603", "core/docutils_snippets/docutils-0604",
        "core/docutils_snippets/docutils-0605", "core/docutils_snippets/docutils-0606",
        "core/docutils_snippets/docutils-0607", "core/docutils_snippets/docutils-0608",
        "core/docutils_snippets/docutils-0611", "core/docutils_snippets/docutils-0638",
        "core/docutils_snippets/docutils-0640", "core/docutils_snippets/docutils-0642",
        "core/docutils_snippets/docutils-0643", "core/docutils_snippets/docutils-0644",
        "core/docutils_snippets/docutils-0647", "core/docutils_snippets/docutils-0648",
        "core/docutils_snippets/docutils-0656", "core/docutils_snippets/docutils-0657",
        "core/docutils_snippets/docutils-0669", "core/docutils_snippets/docutils-0670",
        "core/docutils_snippets/docutils-0671", "core/docutils_snippets/docutils-0672",
        "core/docutils_snippets/docutils-0673", "core/docutils_snippets/docutils-0674",
        "core/docutils_snippets/docutils-0675", "core/docutils_snippets/docutils-0678",
        "core/docutils_snippets/docutils-0680", "core/docutils_snippets/docutils-0684",
        "core/docutils_snippets/docutils-0700", "core/docutils_snippets/docutils-0702",
        "core/docutils_snippets/docutils-0712", "core/docutils_snippets/docutils-0751",
        "core/docutils_snippets/docutils-0752", "core/docutils_snippets/docutils-0759",
        "core/docutils_snippets/docutils-0761", "core/docutils_snippets/docutils-0766",
        "core/docutils_snippets/docutils-0769", "core/docutils_snippets/docutils-0770",
        "core/docutils_snippets/docutils-0782", "core/docutils_snippets/docutils-0783",
        "core/docutils_snippets/docutils-0794", "core/docutils_snippets/docutils-0808",
        "core/docutils_snippets/docutils-0809", "core/docutils_snippets/docutils-0828",
        "core/docutils_snippets/docutils-0830", "core/sphinx_read_snippets/sphinx_read-0079",
        "core/sphinx_read_snippets/sphinx_read-0088", "core/sphinx_read_snippets/sphinx_read-0095",
        "core/sphinx_read_snippets/sphinx_read-0099", "core/sphinx_read_snippets/sphinx_read-0101",
        "core/sphinx_read_snippets/sphinx_read-0106", "core/sphinx_read_snippets/sphinx_read-0149",
        "core/sphinx_read_snippets/sphinx_read-0152", "core/sphinx_read_snippets/sphinx_read-0153",
        "core/sphinx_read_snippets/sphinx_read-0262", "core/sphinx_read_snippets/sphinx_read-0263",
        "core/sphinx_read_snippets/sphinx_read-0264", "core/sphinx_read_snippets/sphinx_read-0265",
        "core/sphinx_read_snippets/sphinx_read-0288", "core/sphinx_read_snippets/sphinx_read-0289",
        "core/sphinx_read_snippets/sphinx_read-0290", "core/sphinx_read_snippets/sphinx_read-0291",
        "core/sphinx_read_snippets/sphinx_read-0292", "core/sphinx_read_snippets/sphinx_read-0293",
        "core/sphinx_read_snippets/sphinx_read-0294", "core/sphinx_read_snippets/sphinx_read-0317",
        "core/sphinx_read_snippets/sphinx_read-0347", "core/sphinx_read_snippets/sphinx_read-0348",
        "core/sphinx_read_snippets/sphinx_read-0349", "core/sphinx_read_snippets/sphinx_read-0356",
        "core/sphinx_read_snippets/sphinx_read-0357", "core/sphinx_read_snippets/sphinx_read-0358",
        "core/sphinx_read_snippets/sphinx_read-0359", "core/sphinx_read_snippets/sphinx_read-0360",
        "core/sphinx_read_snippets/sphinx_read-0361", "core/sphinx_read_snippets/sphinx_read-0362",
        "core/sphinx_read_snippets/sphinx_read-0383", "core/sphinx_read_snippets/sphinx_read-0385",
        "core/sphinx_read_snippets/sphinx_read-0386", "core/sphinx_read_snippets/sphinx_read-0410",
        "core/sphinx_read_snippets/sphinx_read-0491", "core/sphinx_read_snippets/sphinx_read-0492",
        "core/sphinx_read_snippets/sphinx_read-0499", "core/sphinx_read_snippets/sphinx_read-0511",
        "core/sphinx_read_snippets/sphinx_read-0512", "core/sphinx_read_snippets/sphinx_read-0521",
        "core/sphinx_read_snippets/sphinx_read-0523", "core/sphinx_read_snippets/sphinx_read-0524",
        "core/sphinx_read_snippets/sphinx_read-0525", "core/sphinx_read_snippets/sphinx_read-0526",
        "core/sphinx_read_snippets/sphinx_read-0527", "core/sphinx_read_snippets/sphinx_read-0528",
        "core/sphinx_read_snippets/sphinx_read-0529", "core/sphinx_read_snippets/sphinx_read-0532",
        "core/sphinx_read_snippets/sphinx_read-0533", "core/sphinx_read_snippets/sphinx_read-0535",
        "core/sphinx_read_snippets/sphinx_read-0536", "core/sphinx_read_snippets/sphinx_read-0537",
        "core/sphinx_read_snippets/sphinx_read-0538", "core/sphinx_read_snippets/sphinx_read-0539",
        "core/sphinx_read_snippets/sphinx_read-0540", "core/sphinx_read_snippets/sphinx_read-0542",
        "core/sphinx_read_snippets/sphinx_read-0544", "core/sphinx_read_snippets/sphinx_read-0545",
        "core/sphinx_read_snippets/sphinx_read-0550", "core/sphinx_read_snippets/sphinx_read-0552",
        "core/sphinx_read_snippets/sphinx_read-0558", "core/sphinx_read_snippets/sphinx_read-0559",
        "core/sphinx_read_snippets/sphinx_read-0561", "core/sphinx_read_snippets/sphinx_read-0562",
        "core/sphinx_read_snippets/sphinx_read-0565", "core/sphinx_read_snippets/sphinx_read-0574",
        "core/sphinx_read_snippets/sphinx_read-0593", "core/sphinx_read_snippets/sphinx_read-0594",
        "core/sphinx_read_snippets/sphinx_read-0595", "core/sphinx_read_snippets/sphinx_read-0599",
        "core/sphinx_read_snippets/sphinx_read-0601", "core/sphinx_read_snippets/sphinx_read-0607",
        "core/sphinx_read_snippets/sphinx_read-0608", "core/sphinx_read_snippets/sphinx_read-0609",
        "core/sphinx_read_snippets/sphinx_read-0610", "core/sphinx_read_snippets/sphinx_read-0611",
        "core/sphinx_read_snippets/sphinx_read-0612", "core/sphinx_read_snippets/sphinx_read-0633",
        "core/sphinx_read_snippets/sphinx_read-0638", "core/sphinx_read_snippets/sphinx_read-0639",
        "core/sphinx_read_snippets/sphinx_read-0640", "core/sphinx_read_snippets/sphinx_read-0641",
        "core/sphinx_read_snippets/sphinx_read-0642", "core/sphinx_read_snippets/sphinx_read-0643",
        "core/sphinx_read_snippets/sphinx_read-0674", "core/sphinx_read_snippets/sphinx_read-0693",
    ];

    /// The lines added to `conf.py`, the source and the body.
    //
    // oracle: `S5b/plan5b2/probes/p02_rows.out`, section T15b.
    #[rustfmt::skip]
    const ROWS: &[(&str, &str, &str)] = &[
        // literal whitespace
        ("",
         "``a  b   c`` and ``multi\nline`` and ``user@example.com`` and ``\"q\" <&>``\n",
         "<p><code class=\"docutils literal notranslate\"><span class=\"pre\">a</span>&#160; <span class=\"pre\">b</span>&#160;&#160; <span class=\"pre\">c</span></code> and <code class=\"docutils literal notranslate\"><span class=\"pre\">multi</span>\n<span class=\"pre\">line</span></code> and <code class=\"docutils literal notranslate\"><span class=\"pre\">user&#64;example.com</span></code> and <code class=\"docutils literal notranslate\"><span class=\"pre\">&quot;q&quot;</span> <span class=\"pre\">&lt;&amp;&gt;</span></code></p>\n"),
        // literal with role class
        ("",
         ".. role:: mylit(literal)\n\n:mylit:`x y`\n",
         "<p><code class=\"mylit docutils literal notranslate\"><span class=\"pre\">x</span> <span class=\"pre\">y</span></code></p>\n"),
        // kbd
        ("",
         ":kbd:`Ctrl+X` and :kbd:`M-x  M-s` and :kbd:`Caps Lock` and :kbd:`a  b`\n",
         "<p><kbd class=\"kbd docutils literal notranslate\">Ctrl</kbd>+<kbd class=\"kbd docutils literal notranslate\">X</kbd> and <kbd class=\"kbd docutils literal notranslate\">M</kbd>-<kbd class=\"kbd docutils literal notranslate\">x</kbd>  <kbd class=\"kbd docutils literal notranslate\">M</kbd>-<kbd class=\"kbd docutils literal notranslate\">s</kbd> and <kbd class=\"kbd docutils literal notranslate\">Caps Lock</kbd> and <kbd class=\"kbd docutils literal notranslate\">a</kbd>  <kbd class=\"kbd docutils literal notranslate\">b</kbd></p>\n"),
        // samp and file
        ("",
         ":samp:`print({x}, 1+2)` and :file:`/etc/{name}.conf`\n",
         "<p><code class=\"samp docutils literal notranslate\"><span class=\"pre\">print(</span><em><span class=\"pre\">x</span></em><span class=\"pre\">,</span> <span class=\"pre\">1+2)</span></code> and <code class=\"file docutils literal notranslate\"><span class=\"pre\">/etc/</span><em><span class=\"pre\">name</span></em><span class=\"pre\">.conf</span></code></p>\n"),
        // code role without a language
        ("",
         ":code:`a = 1`\n",
         "<p><code class=\"code docutils literal notranslate\"><span class=\"pre\">a</span> <span class=\"pre\">=</span> <span class=\"pre\">1</span></code></p>\n"),
        // code role, language text
        ("",
         ".. role:: t(code)\n   :language: text\n\n:t:`a <b> & \"c\" @d` and :t:`x`\n",
         "<p><code class=\"code highlight t text docutils literal highlight-text\">a &lt;b&gt; &amp; \"c\" @d</code> and <code class=\"code highlight t text docutils literal highlight-text\">x</code></p>\n"),
        // code role, language text, a newline inside
        ("",
         ".. role:: t(code)\n   :language: text\n\n:t:`a\nb`\n",
         "<p><code class=\"code highlight t text docutils literal highlight-text\">a\nb</code></p>\n"),
        // code role, language none
        ("",
         ".. role:: n(code)\n   :language: none\n\n:n:`a <b> & \"c\"`\n",
         "<p><code class=\"code highlight n none docutils literal highlight-none\">a &lt;b&gt; &amp; \"c\"</code></p>\n"),
        // code role, unknown language
        ("",
         ".. role:: u(code)\n   :language: nosuchlang\n\n:u:`a <b>`\n",
         "<p><code class=\"code highlight u nosuchlang docutils literal highlight-nosuchlang\">a &lt;b&gt;</code></p>\n"),
        // reference shapes
        ("",
         "See `word <https://example.com/a?b=1&c=2>`_ and `self <#>`_ and `frag <#frag>`_ here.\n\n.. _lab:\n\nTarget para.\n\nSee lab_ and `title ref <lab_>`_.\n",
         "<p>See <a class=\"reference external\" href=\"https://example.com/a?b=1&amp;c=2\">word</a> and <a class=\"reference external\" href=\"#\">self</a> and <a class=\"reference external\" href=\"#frag\">frag</a> here.</p>\n<p id=\"lab\">Target para.</p>\n<p>See <a class=\"reference internal\" href=\"#lab\">lab</a> and <a class=\"reference internal\" href=\"#lab\">title ref</a>.</p>\n"),
        // reference whose refuri is empty
        ("",
         ":doc:`index`\n",
         "<p><a class=\"reference internal\" href=\"#\"><span class=\"doc\">&lt;no title&gt;</span></a></p>\n"),
        // mailto
        ("",
         "Write foo.bar-baz@example.com. Done.\n\nSee `mail me <mailto:foo@example.com>`_ now and `*emph* <mailto:a.b@c.org>`_.\n",
         "<p>Write <a class=\"reference external\" href=\"mailto:foo&#46;bar-baz&#37;&#52;&#48;example&#46;com\">foo<span>&#46;</span>bar-baz<span>&#64;</span>example<span>&#46;</span>com</a>. Done.</p>\n<p>See <a class=\"reference external\" href=\"mailto:foo&#37;&#52;&#48;example&#46;com\">mail me</a> now and <a class=\"reference external\" href=\"mailto:a&#46;b&#37;&#52;&#48;c&#46;org\">*emph*</a>.</p>\n"),
        // mailto with markup inside
        ("",
         "`a.b **c.d** e@f <mailto:x@y.org>`_\n",
         "<p><a class=\"reference external\" href=\"mailto:x&#37;&#52;&#48;y&#46;org\">a<span>&#46;</span>b **c<span>&#46;</span>d** e<span>&#64;</span>f</a></p>\n"),
        // inline target and end target
        ("",
         "Here is _`marked text` inline.\n\nPara.\n\n.. _very-end:\n",
         "<p>Here is <span class=\"target\" id=\"marked-text\">marked text</span> inline.</p>\n<p>Para.</p>\n<span class=\"target\" id=\"very-end\"></span>"),
        // target then index role
        ("",
         "Text :index:`indexed text` here.\n",
         "<p>Text <span class=\"target\" id=\"index-0\"></span>indexed text here.</p>\n"),
        // problematic
        ("",
         "*oops and :foo:`bar` end.\n",
         "<p><a href=\"#id1\"><span class=\"problematic\" id=\"id2\">*</span></a>oops and <a href=\"#id3\"><span class=\"problematic\" id=\"id4\">:foo:`bar`</span></a> end.</p>\n"),
        // raw html
        ("",
         ".. raw:: html\n\n   <div class=\"custom\">raw &amp; html</div>\n\n.. raw:: html\n   :class: rawcls\n\n   <b>with class</b>\n\n.. role:: raw-html(raw)\n   :format: html\n\nInline :raw-html:`<i>raw</i>` text.\n\n.. raw:: latex\n\n   \\LaTeX\n\n.. raw:: html latex\n\n   <hr>\n",
         "<div class=\"custom\">raw &amp; html</div><div class=\"rawcls\"><b>with class</b></div><p>Inline <span class=\"raw-html\"><i>raw</i></span> text.</p>\n<hr>"),
        // raw at the end of a section
        ("",
         "T\n=\n\n.. raw:: html\n\n   <i>raw at end</i>\n",
         "<section id=\"t\">\n<h1>T<a class=\"headerlink\" href=\"#t\" title=\"Link to this heading\">¶</a></h1>\n<i>raw at end</i></section>\n"),
        // sectnum
        ("",
         ".. sectnum::\n\nTop\n===\n\nSub\n---\n\ntext\n",
         "<section id=\"top\">\n<h1><span class=\"sectnum\">1 </span>Top<a class=\"headerlink\" href=\"#top\" title=\"Link to this heading\">¶</a></h1>\n<section id=\"sub\">\n<h2><span class=\"sectnum\">1.1 </span>Sub<a class=\"headerlink\" href=\"#sub\" title=\"Link to this heading\">¶</a></h2>\n<p>text</p>\n</section>\n</section>\n"),
        // substitution and comment
        ("",
         ".. |s| replace:: *replaced*\n\n.. comment - - with -- dashes\n\nText |s| here.\n",
         "<p>Text <em>replaced</em> here.</p>\n"),
        // literal_emphasis, literal_strong, manpage
        ("",
         ":command:`rm` :mailheader:`Content-Type` :dfn:`term` :manpage:`ls(1)` :program:`git`\n",
         "<p><strong class=\"command\">rm</strong> <em class=\"mailheader\">Content-Type</em> <em class=\"dfn\">term</em> <em class=\"manpage\">ls(1)</em> <strong class=\"program\">git</strong></p>\n"),
        // manpage with url
        ("manpages_url = 'https://man.example/{page}.{section}'\n",
         ":manpage:`ls(1)`\n",
         "<p><em class=\"manpage\"><a class=\"manpage reference external\" href=\"https://man.example/ls.1\">ls(1)</a></em></p>\n"),
        // title with an inline target, a literal and a problematic node
        ("",
         "A _`tgt` ``lit`` *oops\n======================\n\ntext\n",
         "<section id=\"a-tgt-lit-oops\">\n<h1>A <span class=\"target\" id=\"tgt\">tgt</span> <code class=\"docutils literal notranslate\"><span class=\"pre\">lit</span></code> <a href=\"#id1\"><span class=\"problematic\" id=\"id2\">*</span></a>oops<a class=\"headerlink\" href=\"#a-tgt-lit-oops\" title=\"Link to this heading\">¶</a></h1>\n<p>text</p>\n</section>\n"),
        // reference with a class, in a title
        ("",
         ".. role:: pep-like(pep-reference)\n\nSee :pep:`8` and :rfc:`2822`\n===========================\n\ntext\n",
         "<section id=\"see-pep-8-and-rfc-2822\">\n<h1>See <span class=\"target\" id=\"index-0\"></span><a class=\"pep reference external\" href=\"https://peps.python.org/pep-0008/\"><strong>PEP 8</strong></a> and <span class=\"target\" id=\"index-1\"></span><a class=\"rfc reference external\" href=\"https://datatracker.ietf.org/doc/html/rfc2822.html\"><strong>RFC 2822</strong></a><a class=\"headerlink\" href=\"#see-pep-8-and-rfc-2822\" title=\"Link to this heading\">¶</a></h1>\n<p>text</p>\n</section>\n"),
    ];

    /// The same, with the metatags.
    #[rustfmt::skip]
    const META_ROWS: &[(&str, &str, &str, &str)] = &[
        // meta
        ("",
         ".. meta::\n   :description: The description <x> & \"y\"\n   :keywords: a, b\n   :description lang=fr: Fr desc\n\nText.\n",
         "<p>Text.</p>\n",
         "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n<meta content=\"The description &lt;x&gt; &amp; &quot;y&quot;\" name=\"description\" />\n<meta content=\"a, b\" name=\"keywords\" />\n<meta content=\"Fr desc\" lang=\"fr\" name=\"description\" xml:lang=\"fr\" />\n"),
        // meta http-equiv and scheme
        ("",
         ".. meta::\n   :http-equiv=Content-Type: text/html; charset=ISO-8859-1\n   :keywords scheme=x dir=ltr: k\n\nText.\n",
         "<p>Text.</p>\n",
         "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n<meta content=\"text/html; charset=ISO-8859-1\" http-equiv=\"Content-Type\" />\n<meta content=\"k\" dir=\"ltr\" name=\"keywords\" scheme=\"x\" />\n"),
        // meta after a target and a class
        ("",
         ".. _t:\n\n.. rst-class:: c\n\n.. meta::\n   :a: b\n\nText.\n",
         "<p class=\"c\" id=\"t\">Text.</p>\n",
         "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n<meta content=\"b\" name=\"a\" />\n"),
    ];

    #[test]
    fn core_inline_cases() {
        let mismatches = mismatches(&CORE_INLINE_CASES);
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    fn body_of(rst: &str) -> String {
        translate_source(rst, "").unwrap().output.body
    }

    fn check_meta_rows(rows: &[(&str, &str, &str, &str)]) {
        for (conf, rst, body, metatags) in rows {
            let output = translate_source(rst, conf).unwrap().output;
            assert_eq!(output.body, *body, "{rst}");
            assert_eq!(output.metatags, *metatags, "{rst}");
        }
    }

    #[test]
    fn core_inline_rows() {
        for (conf, rst, body) in ROWS {
            let translated = translate_source(rst, conf).unwrap();
            assert_eq!(translated.output.body, *body, "{rst}");
            // Sphinx logs one record, for the unknown language.
            let records = translated.records.iter();
            let records: Vec<_> = records.map(|record| record.render(true)).collect();
            let expected: &[&str] = if rst.contains("nosuchlang") {
                &["<SRCDIR>/index.rst:4: WARNING: Pygments lexer name 'nosuchlang' is not known [misc.highlighting_failure]"]
            } else {
                &[]
            };
            assert_eq!(records, expected, "{rst}");
        }
        check_meta_rows(META_ROWS);

        // "reference with reftitle"
        let body = body_of(".. py:function:: f()\n\n:py:func:`f`\n");
        let link = "<p><a class=\"reference internal\" href=\"#f\" title=\"f\"><code class=\"xref py py-func docutils literal notranslate\"><span class=\"pre\">f()</span></code></a></p>\n";
        assert!(body.contains(link), "{body}");

        // "block image reference"
        let body = body_of(".. image:: x.png\n   :target: https://example.org/?a=1&b=2\n");
        let link = "<a class=\"reference external image-reference\" href=\"https://example.org/?a=1&amp;b=2\">";
        assert!(body.starts_with(link), "{body}");
        assert!(body.ends_with("</a>\n"), "{body}");

        // "generated inside a contents entry"
        let body = body_of(".. sectnum::\n.. contents::\n\nTop\n===\n\ntext\n");
        let title = "<h1><a class=\"toc-backref\" href=\"#id1\" role=\"doc-backlink\"><span class=\"sectnum\">1 </span>Top</a><a class=\"headerlink\" href=\"#top\" title=\"Link to this heading\">¶</a></h1>\n";
        assert!(body.contains(title), "{body}");
    }

    /// The text of a header is on no page; what its children add to the
    /// page's state is.
    #[test]
    fn decoration_is_rendered_and_discarded() {
        const ROWS: &[(&str, &str, &str, &str)] = &[
            // meta inside a header
            (
                "",
                ".. header::\n\n   .. meta::\n      :hk: hv\n\n   para\n\nBody text.\n",
                "<p>Body text.</p>\n",
                "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n<meta content=\"hv\" name=\"hk\" />\n",
            ),
            // header only
            (
                "",
                ".. header:: only header\n",
                "",
                "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n",
            ),
        ];
        check_meta_rows(ROWS);
    }

    fn elem(kind: &'static str, attrs: &[(&'static str, &str)], children: Vec<Node>) -> Node {
        let mut node = Node::elem(kind, Span::ZERO);
        for (key, value) in attrs {
            let words = || value.split(' ').map(str::to_string).collect();
            match *key {
                "ids" => node.attrs.ids = words(),
                "classes" => node.attrs.classes = words(),
                "internal" => node.set("internal", AttrValue::Int(value.parse().unwrap())),
                key => node.set(key, AttrValue::Str(value.to_string())),
            }
        }
        node.children = children;
        node
    }

    fn text(text: &str) -> Node {
        Node::text_node(text, Span::ZERO)
    }

    // oracle: `S5b/plan5b2/probes/p02_partial.out`.
    #[test]
    fn a_partial_render_does_not_cloak() {
        let refuri = [("refuri", "mailto:a.b@c.org")];
        let paragraph = elem(
            "paragraph",
            &[],
            vec![
                text("Write "),
                elem("reference", &refuri, vec![text("a.b@c.org")]),
                text(" x@y & <z>"),
            ],
        );
        let doctree = Doctree {
            root: elem("document", &[], vec![paragraph]),
            sources: vec!["<SRCDIR>/index.rst".to_string()],
        };
        let (dir, config) = test_config("", &[]);
        let config = WriterConfig::new(&HtmlConfig::new(&config, dir.path()), &config);
        let cx = WriteCx {
            config: &config,
            docname: "index",
            doctree: &doctree,
            source_path: Path::new("<SRCDIR>/index.rst"),
            srcdir: Path::new("<SRCDIR>"),
            env: &BuildEnvironment::default(),
            imgpath: "_images",
            images: &NO_IMAGES,
            dlpath: "_downloads",
        };
        let mut sink = DiagnosticSink::default();
        assert_eq!(
            render_partial(&cx, &doctree.root.children[0], &mut sink).unwrap(),
            "<p>Write <a class=\"reference external\" href=\"mailto:a.b&#64;c.org\">a.b&#64;c.org</a> x&#64;y &amp; &lt;z&gt;</p>\n"
        );
        assert_eq!(
            translate(&cx, &mut sink).unwrap().body,
            "<p>Write <a class=\"reference external\" href=\"mailto:a&#46;b&#37;&#52;&#48;c&#46;org\">a<span>&#46;</span>b<span>&#64;</span>c<span>&#46;</span>org</a> x&#64;y &amp; &lt;z&gt;</p>\n"
        );
        assert_eq!(sink.into_ordered(), []);
    }

    // oracle: `S5b/plan5b2/probes/p02_crash.out`, and `p02_rows.out`,
    // section "C8 row 6".
    #[test]
    fn a_block_reference_that_wraps_no_image_is_sphinxs_assertion() {
        for rst in [
            ".. confval:: answer\n   :type: https://example.org/int\n",
            ".. confval:: answer\n   :default: `int <https://example.org/int>`_\n",
            "T\n=\n\n.. _lab:\n\nSec\n---\n\n.. confval:: answer\n   :type: :ref:`lab`\n",
        ] {
            let crash = translate_source(rst, "").unwrap_err();
            assert_eq!(crash.exception, "AssertionError", "{rst}");
            assert!(crash.message.is_empty(), "{rst}");
            assert_eq!(crash.category, None, "{rst}");
            assert!(!crash.deliberate, "{rst}");
            let report = crash.report();
            assert!(report.starts_with("\n\n    AssertionError\n\n"), "{report}");
        }
        for rst in [
            ".. confval:: answer\n   :type: ``int``\n",
            ".. confval:: answer\n   :type: :py:class:`Foo`\n",
        ] {
            assert!(translate_source(rst, "").is_ok(), "{rst}");
        }

        let reference = elem("reference", &[], vec![text("x")]);
        let paragraph = elem("paragraph", &[], vec![reference]);
        let crash = translate_tree(elem("document", &[], vec![paragraph])).unwrap_err();
        assert_eq!(crash.exception, "AssertionError");
        assert_eq!(
            crash.message,
            "References must have \"refuri\" or \"refid\" attribute."
        );
    }

    /// The branches no source of the cases above reaches.
    //
    // oracle: `S5b/t15b/probe_nodes.out`, the rows of the same names.
    #[test]
    fn hand_built_nodes_render_as_sphinx_renders_them() {
        let x = || vec![text("x")];
        let rows = [
            // ref: all attributes, internal with refuri
            (
                elem(
                    "reference",
                    &[
                        ("refuri", "a.html#b"),
                        ("internal", "1"),
                        ("reftitle", "t \"q\" & r"),
                        ("target", "_blank"),
                        ("rel", "nofollow me"),
                        ("classes", "c"),
                        ("ids", "i j"),
                    ],
                    x(),
                ),
                "<a class=\"c reference internal\" href=\"a.html#b\" id=\"i\" rel=\"nofollow me\" target=\"_blank\" title=\"t &quot;q&quot; &amp; r\"><span id=\"j\"></span>x</a>",
            ),
            // ref: internal false
            (
                elem("reference", &[("refuri", "a.html"), ("internal", "0")], x()),
                "<a class=\"reference external\" href=\"a.html\">x</a>",
            ),
            // ref: empty reftitle
            (
                elem("reference", &[("refuri", "a.html"), ("reftitle", "")], x()),
                "<a class=\"reference external\" href=\"a.html\" title=\"\">x</a>",
            ),
            // ref: refuri and refid
            (
                elem("reference", &[("refuri", "u"), ("refid", "i")], x()),
                "<a class=\"reference external\" href=\"u\">x</a>",
            ),
            // ref: refid needs encoding
            (
                elem("reference", &[("refid", "a\"&@b")], x()),
                "<a class=\"reference internal\" href=\"#a&quot;&amp;&#64;b\">x</a>",
            ),
            // ref: mailto cloaks every attribute
            (
                elem(
                    "reference",
                    &[
                        ("refuri", "mailto:a.b@c"),
                        ("reftitle", "w.x@y %40."),
                        ("ids", "i.d k.l"),
                        ("classes", "m.n"),
                    ],
                    vec![text("a.b@c")],
                ),
                "<a class=\"m&#46;n reference external\" href=\"mailto:a&#46;b&#37;&#52;&#48;c\" id=\"i&#46;d\" title=\"w&#46;x&#64;y &#37;&#52;&#48;&#46;\"><span id=\"k.l\"></span>a<span>&#46;</span>b<span>&#64;</span>c</a>",
            ),
            // ref: literal inside a mailto
            (
                elem(
                    "reference",
                    &[("refuri", "mailto:a")],
                    vec![elem("literal", &[], vec![text("a.b@c  d")])],
                ),
                "<a class=\"reference external\" href=\"mailto:a\"><code class=\"docutils literal notranslate\"><span class=\"pre\">a.b&#64;c</span>&#160; <span class=\"pre\">d</span></code></a>",
            ),
            // target: refuri, refid, refname
            (elem("target", &[("refuri", "u"), ("ids", "i")], x()), "x"),
            (elem("target", &[("refid", "u"), ("ids", "i")], x()), "x"),
            (elem("target", &[("refname", "u"), ("ids", "i")], x()), "x"),
            // target: two ids, a class
            (
                elem("target", &[("ids", "i j"), ("classes", "c")], x()),
                "<span class=\"c target\" id=\"i\"><span id=\"j\"></span>x</span>",
            ),
            // problematic: no refid
            (
                elem("problematic", &[("ids", "i"), ("classes", "c")], x()),
                "<span class=\"c problematic\" id=\"i\">x</span>",
            ),
            // problematic: refid is not encoded
            (
                elem("problematic", &[("refid", "a&\"b")], vec![text("x@")]),
                "<a href=\"#a&\"b\"><span class=\"problematic\">x&#64;</span></a>",
            ),
            // raw: ids without classes
            (
                elem("raw", &[("format", "html"), ("ids", "i")], vec![text("<b>")]),
                "<b>",
            ),
            // raw: ids and classes
            (
                elem(
                    "raw",
                    &[("format", "html"), ("ids", "i j"), ("classes", "c")],
                    vec![text("<b>&@")],
                ),
                "<span class=\"c\" id=\"i\"><span id=\"j\"></span><b>&@</span>",
            ),
            // raw: word lists
            (elem("raw", &[("format", "latex\thtml")], vec![text("1")]), "1"),
            (elem("raw", &[("format", "xhtml")], vec![text("2")]), ""),
            (elem("raw", &[("format", "HTML")], vec![text("3")]), ""),
            (elem("raw", &[], vec![text("5")]), ""),
            // generated: not sectnum
            (
                elem("generated", &[("classes", "x")], vec![text("a@b")]),
                "a&#64;b",
            ),
            // generated: sectnum, inner no-break space
            (
                elem(
                    "generated",
                    &[("classes", "y sectnum"), ("ids", "i")],
                    vec![text("1\u{a0}& 2\u{a0}\u{a0}\u{a0}")],
                ),
                "<span class=\"sectnum\">1\u{a0}&amp; 2 </span>",
            ),
            // generated: sectnum ends in a space
            (
                elem("generated", &[("classes", "sectnum")], vec![text("1\u{a0} ")]),
                "<span class=\"sectnum\">1\u{a0}  </span>",
            ),
            // literal: kbd before code
            (
                elem(
                    "literal",
                    &[("classes", "code kbd"), ("language", "text")],
                    vec![text("a  b@")],
                ),
                "<kbd class=\"code kbd docutils literal notranslate\">a  b&#64;</kbd>",
            ),
            // literal: a language, no code
            (
                elem(
                    "literal",
                    &[("classes", "x"), ("language", "text")],
                    vec![text("a  b")],
                ),
                "<code class=\"x docutils literal notranslate\"><span class=\"pre\">a</span>&#160; <span class=\"pre\">b</span></code>",
            ),
            // literal: code, empty language
            (
                elem(
                    "literal",
                    &[("classes", "code"), ("language", "")],
                    vec![text("a  b")],
                ),
                "<code class=\"code docutils literal notranslate\"><span class=\"pre\">a</span>&#160; <span class=\"pre\">b</span></code>",
            ),
            // literal: code, white space and line ends
            (
                elem(
                    "literal",
                    &[("classes", "code"), ("language", "none")],
                    vec![text(" \n\u{1f}\u{a0}a\r\nb\rc <\u{a0}\n")],
                ),
                "<code class=\"code docutils literal highlight highlight-none\">a\nb\nc &lt;</code>",
            ),
        ];
        for (node, expected) in rows {
            let name = format!("{} {:?}", node.kind, node.attrs.extra);
            // The text after the node shows that its state has ended.
            let paragraph = elem("paragraph", &[], vec![node, text("| c  d.e")]);
            let translated = translate_tree(elem("document", &[], vec![paragraph])).unwrap();
            assert_eq!(
                translated.output.body,
                format!("<p>{expected}| c  d.e</p>\n"),
                "{name}"
            );
        }

        // raw: block with a class
        let attrs = [("format", "html"), ("classes", "c language-fr")];
        let raw = elem("raw", &attrs, vec![text("<b>")]);
        let translated = translate_tree(elem("document", &[], vec![raw])).unwrap();
        assert_eq!(
            translated.output.body,
            "<div class=\"c\" lang=\"fr\"><b></div>"
        );
    }

    // oracle: `S5b/t15b/probe_nodes.out`, "meta attribute names".
    #[test]
    fn the_attributes_of_a_meta_node_are_docutils_keywords() {
        for (attributes, line) in [
            ("class=a", "<meta class=\"a\" content=\"c\" name=\"d\" />"),
            (
                "class=language-fr",
                "<meta content=\"c\" lang=\"fr\" name=\"d\" />",
            ),
            (
                "lang=fr class=language-de",
                "<meta content=\"c\" lang=\"de\" name=\"d\" xml:lang=\"fr\" />",
            ),
            (
                "xml:lang=de lang=fr",
                "<meta content=\"c\" lang=\"fr\" name=\"d\" xml:lang=\"fr\" />",
            ),
            (
                "e=mc@x.y",
                "<meta content=\"c\" e=\"mc&#64;x.y\" name=\"d\" />",
            ),
        ] {
            let rst = format!(".. meta::\n   :d {attributes}: c\n\nText.\n");
            let output = translate_source(&rst, "").unwrap().output;
            assert_eq!(output.metatags, format!("{VIEWPORT_META}{line}\n"));
        }
    }

    // oracle: `S5b/t15b/probe_meta.out`.
    #[test]
    fn a_suffix_of_a_meta_node_stands_for_the_newline() {
        for (attributes, line) in [
            ("suffix=X", "<meta content=\"c\" name=\"d\" />X"),
            ("suffix=<@", "<meta content=\"c\" name=\"d\" /><@"),
            ("suffix=\"\"", "<meta content=\"c\" name=\"d\" />"),
            (
                "suffix=X class=a",
                "<meta class=\"a\" content=\"c\" name=\"d\" />X",
            ),
        ] {
            let rst = format!(".. meta::\n   :d {attributes}: c\n\nText.\n");
            let output = translate_source(&rst, "").unwrap().output;
            assert_eq!(output.metatags, format!("{VIEWPORT_META}{line}"));
        }
    }

    // oracle: `S5b/t15b/probe_meta.out`.
    #[test]
    fn a_meta_attribute_named_like_a_parameter_is_sphinxs_crash() {
        const SELF: (&str, &str) = (
            "TypeError",
            "HTMLTranslator.emptytag() got multiple values for argument 'self'",
        );
        const NODE: (&str, &str) = (
            "TypeError",
            "HTMLTranslator.emptytag() got multiple values for argument 'node'",
        );
        const TAGNAME: (&str, &str) = (
            "TypeError",
            "HTMLTranslator.emptytag() got multiple values for argument 'tagname'",
        );
        const EMPTY: (&str, &str) = (
            "TypeError",
            "docutils.writers._html_base.HTMLTranslator.starttag() got multiple values for keyword argument 'empty'",
        );
        const CLASSES: (&str, &str) = (
            "TypeError",
            "can only concatenate str (not \"list\") to str",
        );
        const ID: (&str, &str) = ("AssertionError", "");
        const IDS: (&str, &str) = ("AttributeError", "'str' object has no attribute 'extend'");
        for (field, (exception, message)) in [
            ("d self=X", SELF),
            ("d node=X", NODE),
            ("d tagname=X", TAGNAME),
            ("d empty=X", EMPTY),
            ("d classes=X", CLASSES),
            ("d id=X", ID),
            ("d ids=X", IDS),
            // The first word, an empty value, upper case.
            ("id=X", ID),
            ("d classes=\"\"", CLASSES),
            ("d ID=X", ID),
            // Two names: which one Sphinx raises for.
            ("d node=X self=Y", NODE),
            ("d node=X tagname=Y", NODE),
            ("d self=X tagname=Y", SELF),
            ("d tagname=X empty=Y", TAGNAME),
            ("d empty=X tagname=Y", TAGNAME),
            ("d empty=X classes=Y", EMPTY),
            ("d classes=X empty=Y", EMPTY),
            ("d classes=X id=Y", CLASSES),
            ("d id=X classes=Y", CLASSES),
            ("d id=X ids=Y", ID),
            ("d ids=X id=Y", ID),
            ("d suffix=X ids=Y", IDS),
        ] {
            let rst = format!(".. meta::\n   :{field}: c\n\nText.\n");
            let crash = translate_source(&rst, "").expect_err(field);
            assert_eq!(crash.exception, exception, "{field}");
            assert_eq!(crash.message, message, "{field}");
            assert_eq!(crash.category, None, "{field}");
            assert!(!crash.deliberate, "{field}");
        }
    }
}
