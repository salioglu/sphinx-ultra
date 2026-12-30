//! The numbers of sections, figures and toctree links, and the links to
//! downloads.
//!
//! `SX` is `SP/sphinx/writers/html5.py`. What is written from a number, from
//! `html_secnumber_suffix` or from `numfig_format` is not encoded.

use super::tag::Atts;
use super::{attrs, Close, Translator};
use crate::diagnostics::Category;
use crate::doctree::Node;
use crate::html::pytext::PyLiteral;
use crate::pyformat::{self, FormatError};
use crate::rst::SphinxCrash;
use crate::utils::quote_url_path;

/// `add_secnumber` (`SX:406-433`) for the title being visited: the number a
/// title of the environment carries, or that of the section around it.
pub(crate) fn add_secnumber(tr: &mut Translator<'_>, title: &Node) {
    let number = match attrs::list(title, "secnumber") {
        Some(items) if !items.is_empty() => items.join("."),
        _ => match section_number(tr) {
            Some(number) => dotted(number),
            None => return,
        },
    };
    let suffix = &tr.cx.config.html_secnumber_suffix;
    tr.body.push_str(&format!(
        "<span class=\"section-number\">{number}{suffix}</span>"
    ));
}

/// The number of the parent of the node being visited, a section. One that
/// is not in the document's table takes the number of the document, which
/// is filed under no anchor. An empty number is Sphinx's `None`.
fn section_number<'t>(tr: &Translator<'t>) -> Option<&'t [u32]> {
    let section = tr.parent().filter(|parent| parent.kind == "section")?;
    let id = section.attrs.ids.first()?;
    let cx = tr.cx;
    let numbers = cx.env.toc_secnumbers.get(cx.docname)?;
    let number = numbers.get(&format!("#{id}")).or_else(|| numbers.get(""))?;
    (!number.is_empty()).then_some(number.as_slice())
}

/// `'.'.join(map(str, numbers))`.
fn dotted(numbers: &[u32]) -> String {
    let numbers: Vec<String> = numbers.iter().map(u32::to_string).collect();
    numbers.join(".")
}

/// The number before the text of a toctree's link (`SX:357-360`):
/// `('%s' + html_secnumber_suffix) % number`, so the suffix is part of a
/// format here and plain text in [`add_secnumber`].
pub(crate) fn add_link_secnumber(
    tr: &mut Translator<'_>,
    reference: &Node,
) -> Result<(), SphinxCrash> {
    let number = match attrs::list(reference, "secnumber") {
        Some(items) if !items.is_empty() => items.join("."),
        _ => return Ok(()),
    };
    let format = format!("%s{}", tr.cx.config.html_secnumber_suffix);
    let text = percent(tr, &format, &number)?;
    tr.body.push_str(&text);
    Ok(())
}

/// `add_fignumber(node.parent)` (`SX:435-459`) for the title or the caption
/// being visited. Without `numfig` no figure has a number.
///
/// Sphinx's record of a captioned figure without an id is left out: the read
/// gives every one an id (`AutoNumbering`, `src/transforms/sphinx.rs`).
pub(crate) fn add_fignumber(tr: &mut Translator<'_>) -> Result<(), SphinxCrash> {
    let Some(parent) = tr.parent() else {
        return Ok(());
    };
    let figtype = match parent.kind {
        "figure" => "figure",
        "table" => "table",
        "container" => "code-block",
        _ => return Ok(()),
    };
    let cx = tr.cx;
    let numbers = cx.env.toc_fignumbers.get(cx.docname);
    let numbers = numbers.and_then(|by_type| by_type.get(figtype));
    let number = numbers
        .zip(parent.attrs.ids.first())
        .and_then(|(numbers, id)| numbers.get(id));
    let Some(number) = number else {
        return Ok(());
    };
    tr.body.push_str("<span class=\"caption-number\">");
    let mut formats = cx.config.numfig_format.iter();
    let text = match formats.find(|(key, _)| key == figtype) {
        None | Some((_, PyLiteral::None)) => {
            // Sphinx leaves the span open.
            let message = format!("numfig_format is not defined for {figtype}");
            tr.warn(message, Category::None);
            return Ok(());
        }
        Some((_, PyLiteral::Str(format))) => percent(tr, format, &dotted(number))?,
        Some((_, value)) => {
            let type_name = value.type_name();
            let message = format!("unsupported operand type(s) for %: '{type_name}' and 'str'");
            return Err(tr.crash("TypeError", message));
        }
    };
    tr.body.push_str(&format!("{text} </span>"));
    Ok(())
}

/// `format % number`, Python's error raised at the node being visited.
fn percent(tr: &Translator<'_>, format: &str, number: &str) -> Result<String, SphinxCrash> {
    pyformat::percent(format, number).map_err(|error| match error {
        FormatError::TypeError(crash) | FormatError::Crash(crash) => {
            crash.rendered_at(tr.crash_location())
        }
        _ => unreachable!("`percent` formats a `str` by position"),
    })
}

/// `SX:734-758`. A file the read did not find has neither attribute: its
/// name is printed without a link.
pub(crate) fn visit_download_reference<'t>(
    tr: &mut Translator<'t>,
    node: &'t Node,
) -> Result<Close, SphinxCrash> {
    let (class, href) = if let Some(refuri) = attrs::text(node, "refuri") {
        ("reference download external", refuri.to_string())
    } else if let Some(filename) = attrs::text(node, "filename") {
        let href = format!("{}/{}", tr.cx.dlpath, quote_url_path(filename));
        ("reference download internal", href)
    } else {
        return Ok(Close::None);
    };
    let atts = Atts::new()
        .class(class)
        .attr("download", "")
        .attr("href", href);
    tr.starttag(node, "a", "", atts);
    Ok(Close::Tag("</a>"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::diagnostics::{Category, Diagnostic, Location, Severity};
    use crate::doctree::{kinds, AttrValue, Node, Span};
    use crate::env::BuildEnvironment;
    use crate::html::translator::golden::{
        mismatches, partial, translate_project, translate_with, Translated,
    };
    use crate::rst::SphinxCrash;

    fn suffix(literal: &str) -> String {
        format!("html_secnumber_suffix = {literal}\n")
    }

    fn numbers(items: &[&str]) -> AttrValue {
        AttrValue::List(items.iter().map(|item| item.to_string()).collect())
    }

    /// A node of `kind` that holds `text`, with this `secnumber`.
    fn numbered(kind: &'static str, text: &str, secnumber: Option<AttrValue>) -> Node {
        let mut node = Node::elem(kind, Span::ZERO);
        node.children.push(Node::text_node(text, Span::ZERO));
        if let Some(secnumber) = secnumber {
            node.set("secnumber", secnumber);
        }
        node
    }

    /// A paragraph that holds a link as a resolved toctree has it.
    fn link(secnumber: Option<AttrValue>) -> Node {
        let mut reference = numbered(kinds::REFERENCE, "Zed", secnumber);
        reference.set("refuri", AttrValue::Str("z.html".to_string()));
        reference.set("internal", AttrValue::Int(1));
        let mut paragraph = Node::elem(kinds::PARAGRAPH, Span::ZERO);
        paragraph.children.push(reference);
        paragraph
    }

    fn assert_python_error(crash: &SphinxCrash, exception: &str, message: &str, what: &str) {
        assert_eq!(crash.exception, exception, "{what}");
        assert_eq!(crash.message, message, "{what}");
        assert_eq!(crash.category, None, "{what}");
        assert!(!crash.deliberate, "{what}");
    }

    // oracle: `S5b/plan5b2/probes/p08_rows.out`, part 2.
    #[test]
    fn link_numbers_follow_python_percent() {
        let zed = |number: &str| {
            let html =
                format!("<p><a class=\"reference internal\" href=\"z.html\">{number}Zed</a></p>\n");
            Ok((html, Vec::<Diagnostic>::new()))
        };
        let node = link(Some(numbers(&["1", "2"])));
        assert_eq!(partial("", &node), zed("1.2. "));
        for (literal, number) in [
            ("' - '", "1.2 - "),
            ("'%% '", "1.2% "),
            ("''", "1.2"),
            ("'<b>&'", "1.2<b>&"),
        ] {
            assert_eq!(partial(&suffix(literal), &node), zed(number), "{literal}");
        }
        for (literals, exception, message) in [
            (
                &["'%s '", "'%d '", "'%c'"][..],
                "TypeError",
                "not enough arguments for format string",
            ),
            (
                &["'%'", "'% '", "'%5'", "'x%%y%'"],
                "ValueError",
                "incomplete format",
            ),
        ] {
            for literal in literals {
                let crash = partial(&suffix(literal), &node).unwrap_err();
                assert_python_error(&crash, exception, message, literal);
            }
        }

        assert_eq!(partial("", &link(Some(numbers(&["7"])))), zed("7. "));
        let none = AttrValue::Str("True".to_string());
        assert_eq!(partial("", &link(Some(none))), zed(""));
        assert_eq!(partial("", &link(None)), zed(""));
    }

    const SECTIONS: &str = "Zed\n===\n\nSub\n---\n\nDeep\n~~~~\n\nOther\n-----\n";

    /// The body of `rst` where `index` has these section numbers.
    fn with_numbers(rst: &str, conf: &str, numbers: &[(&str, &[u32])]) -> String {
        let numbers: BTreeMap<String, Vec<u32>> = numbers
            .iter()
            .map(|(anchor, number)| (anchor.to_string(), number.to_vec()))
            .collect();
        let edit = |env: &mut BuildEnvironment| {
            env.toc_secnumbers.clear();
            if !numbers.is_empty() {
                env.toc_secnumbers
                    .insert("index".to_string(), numbers.clone());
            }
        };
        let translated = translate_with(rst, conf, &[], &edit).unwrap();
        assert_eq!(translated.records, []);
        translated.output.body
    }

    // oracle: `S5b/plan5b2/probes/p08_rows.out`, part 2.
    #[test]
    fn headings_take_the_numbers_of_the_environment() {
        // `#other` is no key: it takes the document's number.
        let body = |zed: &str, sub: &str, other: &str| {
            let link = |id: &str| {
                format!(
                    "<a class=\"headerlink\" href=\"#{id}\" title=\"Link to this heading\">¶</a>"
                )
            };
            format!(
                "<section id=\"zed\">\n<h1>{zed}Zed{}</h1>\n\
                 <section id=\"sub\">\n<h2>{sub}Sub{}</h2>\n\
                 <section id=\"deep\">\n<h3>Deep{}</h3>\n</section>\n</section>\n\
                 <section id=\"other\">\n<h2>{other}Other{}</h2>\n</section>\n</section>\n",
                link("zed"),
                link("sub"),
                link("deep"),
                link("other"),
            )
        };
        let span = |number: &str| format!("<span class=\"section-number\">{number}. </span>");
        let numbered_sections: [(&str, &[u32]); 3] =
            [("", &[1]), ("#sub", &[1, 1]), ("#deep", &[])];
        assert_eq!(
            with_numbers(SECTIONS, "", &numbered_sections),
            body(&span("1"), &span("1.1"), &span("1"))
        );
        assert_eq!(with_numbers(SECTIONS, "", &[]), body("", "", ""));

        let literal = with_numbers(SECTIONS, &suffix("'%s '"), &[("", &[3])]);
        let start = "<section id=\"zed\">\n<h1><span class=\"section-number\">3%s </span>Zed";
        assert!(literal.starts_with(start), "{literal}");
        let literal = with_numbers(SECTIONS, &suffix("'%% '"), &[("", &[1])]);
        let heading = "<span class=\"section-number\">1%% </span>Zed";
        assert!(literal.contains(heading), "{literal}");

        // The number is inside the link back to a table of contents, and a
        // section with two ids is filed under its first.
        let contents = ".. contents::\n\nOther\n=====\n\ntext\n\nMore\n====\n\ntext\n";
        let body = with_numbers(contents, "", &[("", &[1])]);
        let heading = "role=\"doc-backlink\"><span class=\"section-number\">1. </span>Other</a>";
        assert!(body.contains(heading), "{body}");
        let two_ids = ".. _alias:\n\nTwo\n===\n";
        let body = with_numbers(two_ids, "", &[("#two", &[4]), ("#alias", &[5])]);
        assert!(body.contains("4. </span>Two"), "{body}");

        let title = |secnumber| numbered(kinds::TITLE, "Numbered & <x>", Some(secnumber));
        let rendered = |conf: &str, node: &Node| {
            let (title, records) = partial(conf, node).unwrap();
            assert_eq!(records, []);
            title
        };
        let node = title(numbers(&["1", "2"]));
        assert_eq!(
            rendered("", &node),
            "<span class=\"section-number\">1.2. </span>Numbered &amp; &lt;x&gt;"
        );
        assert_eq!(
            rendered(&suffix("'%'"), &node),
            "<span class=\"section-number\">1.2%</span>Numbered &amp; &lt;x&gt;"
        );
        let none = title(AttrValue::Str("True".to_string()));
        assert_eq!(rendered("", &none), "Numbered &amp; &lt;x&gt;");
    }

    const PIC: &[(&str, &[u8])] = &[("pic.png", b"x")];
    const NUM: &str = ".. _fig:\n\n.. figure:: pic.png\n\n   Cap *one*\n\n.. _tab:\n\n\
        .. table:: Tab title\n\n   == ==\n   a  b\n   == ==\n\n\
        .. code-block:: text\n   :name: code\n   :caption: Listing cap\n\n   x = 1\n\n\
        See :numref:`fig`, :numref:`tab`, :numref:`code`, :numref:`Custom {number} <fig>`.\n";
    const FIG: &str = ".. figure:: pic.png\n\n   Cap\n";
    const TAB: &str = ".. table:: Tab\n\n   == ==\n   a  b\n   == ==\n";
    const CODE: &str = ".. code-block:: text\n   :caption: Cap\n\n   x\n";

    fn numfig(rst: &str, conf: &str) -> Result<Translated, SphinxCrash> {
        translate_project(rst, &format!("numfig = True\n{conf}"), PIC)
    }

    // oracle: `S5b/plan5b2/probes/p08_rows.out`, part 1, and
    // `S5b/plan5b2/probes/p08_numfig.out`.
    #[test]
    fn captions_take_their_numbers() {
        let translated = numfig(NUM, "").unwrap();
        let body = &translated.output.body;
        for caption in [
            "<p><span class=\"caption-number\">Fig. 1 </span><span class=\"caption-text\">Cap <em>one</em></span><a class=\"headerlink\" href=\"#id1\" title=\"Link to this image\">¶</a></p>\n",
            "<caption><span class=\"caption-number\">Table 1 </span><span class=\"caption-text\">Tab title</span><a class=\"headerlink\" href=\"#id2\" title=\"Link to this table\">¶</a></caption>\n",
            "<div class=\"code-block-caption\"><span class=\"caption-number\">Listing 1 </span><span class=\"caption-text\">Listing cap</span><a class=\"headerlink\" href=\"#code\" title=\"Link to this code\">¶</a></div>\n",
        ] {
            assert!(body.contains(caption), "{caption}\n{body}");
        }
        let references = "<p>See <a class=\"reference internal\" href=\"#fig\"><span class=\"std std-numref\">Fig. 1</span></a>, <a class=\"reference internal\" href=\"#tab\"><span class=\"std std-numref\">Table 1</span></a>, <a class=\"reference internal\" href=\"#code\"><span class=\"std std-numref\">Listing 1</span></a>, <a class=\"reference internal\" href=\"#fig\"><span class=\"std std-numref\">Custom 1</span></a>.</p>\n";
        assert!(body.ends_with(references), "{body}");
        assert_eq!(translated.records, []);

        let off = translate_project(NUM, "", PIC).unwrap().output.body;
        assert!(!off.contains("caption-number"), "{off}");
        let caption = "<caption><span class=\"caption-text\">Tab title</span>";
        assert!(off.contains(caption), "{off}");

        let raw = numfig(FIG, "numfig_format = {'figure': '<b>&%s\"@'}\n").unwrap();
        let caption = "<span class=\"caption-number\"><b>&1\"@ </span>";
        assert!(raw.output.body.contains(caption), "{}", raw.output.body);

        let uncaptioned = ".. figure:: pic.png\n\n.. table::\n\n   == ==\n   a  b\n   == ==\n";
        let body = numfig(uncaptioned, "").unwrap().output.body;
        assert!(!body.contains("caption-number"), "{body}");
    }

    // oracle: `S5b/plan5b2/probes/p08_rows.out`, "an entry that is None".
    #[test]
    fn a_format_that_is_none_leaves_the_number_open() {
        let conf = "numfig_format = {'figure': None, 'table': None}\n";
        let translated = numfig(&format!("{FIG}\n{TAB}"), conf).unwrap();
        let body = &translated.output.body;
        for caption in [
            "<p><span class=\"caption-number\"><span class=\"caption-text\">Cap</span><a class=\"headerlink\" href=\"#id1\" title=\"Link to this image\">¶</a></p>\n",
            "<caption><span class=\"caption-number\"><span class=\"caption-text\">Tab</span><a class=\"headerlink\" href=\"#id2\" title=\"Link to this table\">¶</a></caption>\n",
        ] {
            assert!(body.contains(caption), "{caption}\n{body}");
        }
        let record = |figtype: &str| Diagnostic {
            location: Location::None,
            severity: Severity::Warning,
            message: format!("numfig_format is not defined for {figtype}"),
            category: Category::None,
        };
        assert_eq!(translated.records, [record("figure"), record("table")]);
    }

    // oracle: `S5b/plan5b2/probes/p08_numfig.out`, B and D.
    #[test]
    fn a_format_python_cannot_apply_is_its_error() {
        let unconverted = "not all arguments converted during string formatting";
        for (rst, figtype, format, exception, message) in [
            (FIG, "figure", "'Figure'", "TypeError", unconverted),
            (FIG, "figure", "'Fig %%'", "TypeError", unconverted),
            (FIG, "figure", "'Fig {number}'", "TypeError", unconverted),
            (FIG, "figure", "''", "TypeError", unconverted),
            (
                FIG,
                "figure",
                "'Fig %d'",
                "TypeError",
                "%d format: a real number is required, not str",
            ),
            (
                FIG,
                "figure",
                "'Fig %s %s'",
                "TypeError",
                "not enough arguments for format string",
            ),
            (
                FIG,
                "figure",
                "'Fig %(n)s'",
                "TypeError",
                "format requires a mapping",
            ),
            (FIG, "figure", "'Fig %'", "ValueError", "incomplete format"),
            (
                FIG,
                "figure",
                "'Fig %z'",
                "ValueError",
                "unsupported format character 'z' (0x7a) at index 5",
            ),
            (
                FIG,
                "figure",
                "5",
                "TypeError",
                "unsupported operand type(s) for %: 'int' and 'str'",
            ),
            (TAB, "table", "'Table {number}'", "TypeError", unconverted),
            (CODE, "code-block", "'L'", "TypeError", unconverted),
        ] {
            let conf = format!("numfig_format = {{'{figtype}': {format}}}\n");
            let crash = numfig(rst, &conf).expect_err(format);
            assert_python_error(&crash, exception, message, &conf);
        }
    }

    // oracle: `S5b/plan5b2/probes/p08_rows.out`, "downloads".
    #[test]
    fn downloads_have_three_forms() {
        let rst = ":download:`f.txt` :download:`sub/g.txt` :download:`sp ace.txt` :download:`x <ü.txt>` :download:`a%b#c&d.txt`\n:download:`missing.txt` :download:`https://e.org/x.zip?a=1&b=2` :download:`dir`\n\n.. rst-class:: c1\n\n:download:`f.txt`\n";
        let files: [(&str, &[u8]); 6] = [
            ("f.txt", b"f\n"),
            ("sub/g.txt", b"g\n"),
            ("sp ace.txt", b"s\n"),
            ("ü.txt", b"u\n"),
            ("a%b#c&d.txt", b"x\n"),
            ("dir/x", b"x"),
        ];
        let translated = translate_project(rst, "", &files).unwrap();
        assert_eq!(
            translated.output.body,
            r##"<p><a class="reference download internal" download="" href="_downloads/8a7cbf1fec08be06692c97095048ab68/f.txt"><code class="xref download docutils literal notranslate"><span class="pre">f.txt</span></code></a> <a class="reference download internal" download="" href="_downloads/feae585b0a17a20e9e41978e85bfc62f/g.txt"><code class="xref download docutils literal notranslate"><span class="pre">sub/g.txt</span></code></a> <a class="reference download internal" download="" href="_downloads/22c9e09cf3795d024579387b59906c3b/sp%20ace.txt"><code class="xref download docutils literal notranslate"><span class="pre">sp</span> <span class="pre">ace.txt</span></code></a> <a class="reference download internal" download="" href="_downloads/3c98058ff02e4259de44e5776d9b71bd/%C3%BC.txt"><code class="xref download docutils literal notranslate"><span class="pre">x</span></code></a> <a class="reference download internal" download="" href="_downloads/e69fdb6a985dc7beea31ded5c756146e/a%25b%23c%26d.txt"><code class="xref download docutils literal notranslate"><span class="pre">a%b#c&amp;d.txt</span></code></a>
<code class="xref download docutils literal notranslate"><span class="pre">missing.txt</span></code> <a class="reference download external" download="" href="https://e.org/x.zip?a=1&amp;b=2"><code class="xref download docutils literal notranslate"><span class="pre">https://e.org/x.zip?a=1&amp;b=2</span></code></a> <a class="reference download internal" download="" href="_downloads/736007832d2167baaae763fd3a3f3cf1/dir"><code class="xref download docutils literal notranslate"><span class="pre">dir</span></code></a></p>
<p class="c1"><a class="reference download internal" download="" href="_downloads/8a7cbf1fec08be06692c97095048ab68/f.txt"><code class="xref download docutils literal notranslate"><span class="pre">f.txt</span></code></a></p>
"##
        );
        assert_eq!(translated.records, []);
    }

    #[test]
    fn numbering_cases() {
        // The case has no file beside `index.rst`: four names of files that
        // are not there and one URL.
        let mismatches = mismatches(&["core/sphinx_read_snippets/sphinx_read-0592"]);
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }
}
