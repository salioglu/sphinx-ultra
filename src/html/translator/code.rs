//! Highlighted code: what stands inside the tag of a block and of an inline
//! literal, with what Sphinx logs about its lexer.
//!
//! `SX` is `SP/sphinx/writers/html5.py`.

use super::{attrs, Translator};
use crate::diagnostics::Category;
use crate::doctree::Node;
use crate::highlight::{
    highlight_block, highlight_inline, parse_highlight_args, HighlightRequest, HighlightWarning,
    Highlighted, LineNos, OptionCrash,
};
use crate::rst::SphinxCrash;
use crate::utils::py_isspace;

/// The code of a highlighted block (`SX:607-623`). `language` is the node's,
/// as it spells it.
pub(crate) fn block(
    tr: &mut Translator<'_>,
    node: &Node,
    language: &str,
) -> Result<String, SphinxCrash> {
    let config = tr.cx.config;
    let linenos = if !attrs::flag(node, "linenos") {
        LineNos::Off
    } else if config.html_codeblock_linenos_style == "inline" {
        LineNos::Inline
    } else {
        // Any other value, the empty one too: Pygments knows two styles.
        LineNos::Table
    };
    let args = attrs::text(node, "highlight_args").and_then(parse_highlight_args);
    let highlighted = highlight_block(&HighlightRequest {
        source: node.rawsource().unwrap_or(""),
        language,
        options: config.highlight_options_of(language),
        force: attrs::flag(node, "force"),
        linenos,
        args: args.unwrap_or_default(),
    });
    logged(tr, highlighted)
}

/// The code of an inline literal (`SX:689-700`). The white space at its ends
/// goes after the highlighting: what stands in a span stays.
pub(crate) fn inline(
    tr: &mut Translator<'_>,
    node: &Node,
    language: &str,
) -> Result<String, SphinxCrash> {
    let options = tr.cx.config.highlight_options_of(language);
    let highlighted = highlight_inline(&node.astext_docutils(), language, options);
    let code = logged(tr, highlighted)?;
    Ok(code.trim_matches(py_isspace).to_string())
}

/// The HTML of a call, after its records and its notices. An exception ends
/// the page, after the records Sphinx logs before it.
fn logged(
    tr: &mut Translator<'_>,
    highlighted: Result<Highlighted, OptionCrash>,
) -> Result<String, SphinxCrash> {
    match highlighted {
        Ok(highlighted) => {
            log(tr, highlighted.warnings);
            for notice in highlighted.notices {
                tr.notice(notice);
            }
            Ok(highlighted.html)
        }
        Err(crash) => {
            log(tr, crash.warnings);
            Err(tr.crash(crash.exception, crash.message))
        }
    }
}

/// `logger.warning(message, type='misc', subtype='highlighting_failure',
/// location=node)` (`SP/sphinx/highlighting.py`) for each warning.
fn log(tr: &mut Translator<'_>, warnings: Vec<HighlightWarning>) {
    for warning in warnings {
        let category = Category::from_parts(Some("misc"), Some("highlighting_failure"));
        tr.warn_at_node(warning.message, category);
    }
}

#[cfg(test)]
mod tests {
    use super::super::golden::{
        crashed, mismatches, translate_project, translate_source, translate_tree, translated,
        Translated,
    };
    use crate::doctree::{AttrValue, Node, Span};

    /// The snippet cases of the HTML oracle whose page holds highlighted code.
    #[rustfmt::skip]
    const CODE_CASES: [&str; 84] = [
        "core/docutils_snippets/docutils-0087",
        "core/docutils_snippets/docutils-0088",
        "core/docutils_snippets/docutils-0089",
        "core/docutils_snippets/docutils-0090",
        "core/docutils_snippets/docutils-0091",
        "core/docutils_snippets/docutils-0092",
        "core/docutils_snippets/docutils-0093",
        "core/docutils_snippets/docutils-0095",
        "core/docutils_snippets/docutils-0096",
        "core/docutils_snippets/docutils-0097",
        "core/docutils_snippets/docutils-0099",
        "core/docutils_snippets/docutils-0100",
        "core/docutils_snippets/docutils-0101",
        "core/docutils_snippets/docutils-0102",
        "core/docutils_snippets/docutils-0142",
        "core/docutils_snippets/docutils-0147",
        "core/docutils_snippets/docutils-0159",
        "core/docutils_snippets/docutils-0168",
        "core/docutils_snippets/docutils-0172",
        "core/docutils_snippets/docutils-0174",
        "core/docutils_snippets/docutils-0374",
        "core/docutils_snippets/docutils-0380",
        "core/docutils_snippets/docutils-0504",
        "core/docutils_snippets/docutils-0505",
        "core/docutils_snippets/docutils-0506",
        "core/docutils_snippets/docutils-0507",
        "core/docutils_snippets/docutils-0508",
        "core/docutils_snippets/docutils-0632",
        "core/docutils_snippets/docutils-0633",
        "core/docutils_snippets/docutils-0666",
        "core/docutils_snippets/docutils-0668",
        "core/docutils_snippets/docutils-0729",
        "core/sphinx_read_snippets/sphinx_read-0053",
        "core/sphinx_read_snippets/sphinx_read-0054",
        "core/sphinx_read_snippets/sphinx_read-0055",
        "core/sphinx_read_snippets/sphinx_read-0056",
        "core/sphinx_read_snippets/sphinx_read-0057",
        "core/sphinx_read_snippets/sphinx_read-0059",
        "core/sphinx_read_snippets/sphinx_read-0060",
        "core/sphinx_read_snippets/sphinx_read-0061",
        "core/sphinx_read_snippets/sphinx_read-0144",
        "core/sphinx_read_snippets/sphinx_read-0146",
        "core/sphinx_read_snippets/sphinx_read-0147",
        "core/sphinx_read_snippets/sphinx_read-0186",
        "core/sphinx_read_snippets/sphinx_read-0242",
        "core/sphinx_read_snippets/sphinx_read-0243",
        "core/sphinx_read_snippets/sphinx_read-0244",
        "core/sphinx_read_snippets/sphinx_read-0246",
        "core/sphinx_read_snippets/sphinx_read-0247",
        "core/sphinx_read_snippets/sphinx_read-0296",
        "core/sphinx_read_snippets/sphinx_read-0297",
        "core/sphinx_read_snippets/sphinx_read-0364",
        "core/sphinx_read_snippets/sphinx_read-0365",
        "core/sphinx_read_snippets/sphinx_read-0509",
        "core/sphinx_read_snippets/sphinx_read-0546",
        "core/sphinx_read_snippets/sphinx_read-0547",
        "core/sphinx_read_snippets/sphinx_read-0568",
        "core/sphinx_read_snippets/sphinx_read-0569",
        "core/sphinx_read_snippets/sphinx_read-0576",
        "core/sphinx_read_snippets/sphinx_read-0580",
        "core/sphinx_read_snippets/sphinx_read-0586",
        "core/sphinx_read_snippets/sphinx_read-0587",
        "core/sphinx_read_snippets/sphinx_read-0590",
        "core/sphinx_read_snippets/sphinx_read-0695",
        "core/sphinx_read_snippets/sphinx_read-0698",
        "core/sphinx_read_snippets/sphinx_read-0699",
        "core/sphinx_read_snippets/sphinx_read-0700",
        "core/sphinx_read_snippets/sphinx_read-0702",
        "core/sphinx_read_snippets/sphinx_read-0703",
        "core/sphinx_read_snippets/sphinx_read-0706",
        "core/sphinx_read_snippets/sphinx_read-0711",
        "core/sphinx_read_snippets/sphinx_read-0712",
        "core/sphinx_read_snippets/sphinx_read-0716",
        "core/sphinx_read_snippets/sphinx_read-0718",
        "core/sphinx_read_snippets/sphinx_read-0770",
        "core/sphinx_read_snippets/sphinx_read-0772",
        "core/sphinx_read_snippets/sphinx_read-0773",
        "core/sphinx_read_snippets/sphinx_read-0774",
        "core/sphinx_read_snippets/sphinx_read-0775",
        "core/sphinx_read_snippets/sphinx_read-0776",
        "core/sphinx_read_snippets/sphinx_read-0777",
        "core/sphinx_read_snippets/sphinx_read-0778",
        "core/sphinx_read_snippets/sphinx_read-0779",
        "core/sphinx_read_snippets/sphinx_read-0780",
    ];

    /// The definitions of a code role, before the sources that use it.
    const ROLE: &str = ".. role:: pyc(code)\n   :language: python\n\n";

    fn records(translated: &Translated) -> Vec<String> {
        let records = translated.records.iter();
        records.map(|record| record.render(true)).collect()
    }

    /// The record of the first token no rule of the lexer matches, `$` in
    /// these sources.
    fn lexing(location: &str, source: &str, language: &str) -> String {
        format!("<SRCDIR>/{location}: WARNING: Lexing literal_block {source} as \"{language}\" resulted in an error at token: '$'. Retrying in relaxed mode. [misc.highlighting_failure]")
    }

    fn not_known(location: &str, name: &str) -> String {
        format!("<SRCDIR>/{location}: WARNING: Pygments lexer name {name} is not known [misc.highlighting_failure]")
    }

    /// A block as Sphinx writes it, around the lines `code`.
    fn highlighted(language: &str, code: &str) -> String {
        format!("<div class=\"highlight-{language} notranslate\"><div class=\"highlight\"><pre><span></span>{code}</pre></div>\n</div>\n")
    }

    #[test]
    fn code_cases() {
        let mismatches = mismatches(&CODE_CASES);
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));

        for (case, record) in [
            (
                "core/sphinx_read_snippets/sphinx_read-0590",
                not_known("index.rst:4", "'python   '"),
            ),
            (
                "core/sphinx_read_snippets/sphinx_read-0775",
                "<SRCDIR>/index.rst:1: WARNING: Lexing literal_block 'int price = 3 @ 4;' as \"c\" resulted in an error at token: '@'. Retrying in relaxed mode. [misc.highlighting_failure]".to_string(),
            ),
        ] {
            assert_eq!(records(&translated(case, "index")), [record], "{case}");
        }
    }

    // oracle (Sphinx 9.1.0): a project of each source.
    #[test]
    fn line_number_styles_follow_the_configuration() {
        let numbered = ".. code-block:: python\n   :linenos:\n   :lineno-start: 9\n   :emphasize-lines: 1,3\n   :caption: Cap *x*\n   :name: blk\n   :class: extra\n\n   a = 1\n   b = 2\n   c = 3\n";
        let start = "<div class=\"literal-block-wrapper docutils container\" id=\"blk\">\n<div class=\"code-block-caption\"><span class=\"caption-text\">Cap <em>x</em></span><a class=\"headerlink\" href=\"#blk\" title=\"Link to this code\">¶</a></div>\n<div class=\"extra highlight-python notranslate\"><div class=\"highlight\">";
        let inline = format!("{start}<pre><span></span><span class=\"hll\"><span class=\"linenos\"> 9</span><span class=\"n\">a</span> <span class=\"o\">=</span> <span class=\"mi\">1</span>\n</span><span class=\"linenos\">10</span><span class=\"n\">b</span> <span class=\"o\">=</span> <span class=\"mi\">2</span>\n<span class=\"hll\"><span class=\"linenos\">11</span><span class=\"n\">c</span> <span class=\"o\">=</span> <span class=\"mi\">3</span>\n</span></pre></div>\n</div>\n</div>\n");
        let table = format!("{start}<table class=\"highlighttable\"><tr><td class=\"linenos\"><div class=\"linenodiv\"><pre><span class=\"normal\"> 9</span>\n<span class=\"normal\">10</span>\n<span class=\"normal\">11</span></pre></div></td><td class=\"code\"><div><pre><span></span><span class=\"hll\"><span class=\"n\">a</span> <span class=\"o\">=</span> <span class=\"mi\">1</span>\n</span><span class=\"n\">b</span> <span class=\"o\">=</span> <span class=\"mi\">2</span>\n<span class=\"hll\"><span class=\"n\">c</span> <span class=\"o\">=</span> <span class=\"mi\">3</span>\n</span></pre></div></td></tr></table></div>\n</div>\n</div>\n");
        let from_5 = highlighted(
            "python",
            "<span class=\"linenos\">5</span><span class=\"n\">a</span>\n",
        );
        let past_i64 = highlighted(
            "python",
            "<span class=\"linenos\"> 99999999999999999999</span><span class=\"n\">a</span>\n<span class=\"linenos\">100000000000000000000</span><span class=\"n\">b</span>\n",
        );
        for (conf, rst, body) in [
            ("", numbered, &inline),
            ("html_codeblock_linenos_style = 'table'\n", numbered, &table),
            // Neither is a style: Sphinx warns about the value, and Pygments
            // reads any value but `inline` as `table`.
            ("html_codeblock_linenos_style = ''\n", numbered, &table),
            ("html_codeblock_linenos_style = 'x'\n", numbered, &table),
            (
                "",
                ".. code-block:: python\n   :lineno-start: 5\n\n   a\n",
                &from_5,
            ),
            (
                "",
                ".. code-block:: python\n   :lineno-start: 99999999999999999999\n\n   a\n   b\n",
                &past_i64,
            ),
        ] {
            let translated = translate_source(rst, conf).unwrap();
            assert_eq!(translated.output.body, *body, "{conf}{rst}");
            assert_eq!(translated.records, [], "{conf}{rst}");
        }
    }

    // oracle (Sphinx 9.1.0): a project of each source.
    #[test]
    fn block_rows() {
        let error =
            "<span class=\"n\">x</span> <span class=\"o\">=</span> <span class=\"err\">$</span>\n";
        let forced = highlighted("python", error);
        let rows: [(&str, &str, String, Vec<String>); 11] = [
            (
                "",
                ".. code-block:: python\n   :force:\n\n   x = $\n",
                forced.clone(),
                vec![],
            ),
            (
                "",
                ".. highlight:: python\n   :force:\n\nForced::\n\n   x = $\n",
                format!("<p>Forced:</p>\n{forced}"),
                vec![],
            ),
            // The language `default` gives up without a word.
            (
                "",
                "Text.\n\n>>> y = $\n",
                "<p>Text.</p>\n<div class=\"doctest highlight-default notranslate\"><div class=\"highlight\"><pre><span></span>&gt;&gt;&gt; y = $\n</pre></div>\n</div>\n".to_string(),
                vec![],
            ),
            (
                "",
                "Text.\n\n.. code-block:: pycon\n\n   >>> z = $\n",
                format!(
                    "<p>Text.</p>\n{}",
                    highlighted("pycon", "<span class=\"gp\">&gt;&gt;&gt; </span><span class=\"n\">z</span> <span class=\"o\">=</span> <span class=\"err\">$</span>\n")
                ),
                vec![lexing("index.rst:3", "'>>> z = $'", "pycon")],
            ),
            // Sphinx looks for a console session under its own names only,
            // which are case sensitive.
            (
                "",
                ".. code-block:: Python\n\n   >>> x\n",
                highlighted("Python", "<span class=\"o\">&gt;&gt;&gt;</span> <span class=\"n\">x</span>\n"),
                vec![],
            ),
            (
                "",
                "Text.\n\n.. code-block:: NONE\n\n   n\n",
                format!("<p>Text.</p>\n{}", highlighted("NONE", "n\n")),
                vec![not_known("index.rst:3", "'NONE'")],
            ),
            (
                "",
                ".. literalinclude:: c.txt\n   :language: python\n",
                highlighted("python", "\n\n<span class=\"n\">x</span> <span class=\"o\">=</span> <span class=\"mi\">1</span>\n\n\n"),
                vec![],
            ),
            (
                "",
                ".. literalinclude:: c.txt\n   :language: text\n",
                highlighted("text", "x = 1\n"),
                vec![],
            ),
            (
                "",
                ".. parsed-literal::\n\n   x = *1*\n\n.. parsed-literal::\n\n   plain = 1\n",
                format!(
                    "<pre class=\"literal-block\">x = <em>1</em></pre>\n{}",
                    highlighted("default", "<span class=\"n\">plain</span> <span class=\"o\">=</span> <span class=\"mi\">1</span>\n")
                ),
                vec![],
            ),
            (
                "",
                ".. highlight:: default\n   :linenothreshold: 1\n\n>>> x = 1\n>>> y = 2\n",
                "<div class=\"doctest highlight-default notranslate\"><div class=\"highlight\"><pre><span></span><span class=\"gp\">&gt;&gt;&gt; </span><span class=\"n\">x</span> <span class=\"o\">=</span> <span class=\"mi\">1</span>\n<span class=\"gp\">&gt;&gt;&gt; </span><span class=\"n\">y</span> <span class=\"o\">=</span> <span class=\"mi\">2</span>\n</pre></div>\n</div>\n".to_string(),
                vec![],
            ),
            // The options are those of the name as it is spelled.
            (
                "highlight_options = {'python': {'stripall': True}}\n",
                ".. code-block:: python\n\n     x = 1\n\n   y\n\n.. code-block:: Python\n\n     x = 1\n\n   y\n",
                format!(
                    "{}{}",
                    highlighted("python", "<span class=\"n\">x</span> <span class=\"o\">=</span> <span class=\"mi\">1</span>\n\n<span class=\"n\">y</span>\n"),
                    highlighted("Python", "  <span class=\"n\">x</span> <span class=\"o\">=</span> <span class=\"mi\">1</span>\n\n<span class=\"n\">y</span>\n")
                ),
                vec![],
            ),
        ];
        let blank_lines = "\u{feff}\r\n\r\nx = 1\r\n\r\n\r\n".as_bytes();
        for (conf, rst, body, logged) in rows {
            let translated = translate_project(rst, conf, &[("c.txt", blank_lines)]).unwrap();
            assert_eq!(translated.output.body, body, "{rst}");
            assert_eq!(records(&translated), logged, "{rst}");
            assert!(translated.notices.is_empty(), "{rst}");
        }
    }

    // oracle (Sphinx 9.1.0): a project of each source; the language `ruby`
    // alone, whose lexer the port does not have, stands here without
    // Sphinx's spans.
    #[test]
    fn inline_rows() {
        let roles = [
            ("pyc", "python"),
            ("bad", "nosuch"),
            ("rb", "ruby"),
            ("dflt", "default"),
        ];
        let roles = roles.map(|(role, language)| {
            format!(".. role:: {role}(code)\n   :language: {language}\n\n")
        });
        let extra = ".. role:: cls(code)\n   :language: python\n   :class: extra\n\n";
        let rst = format!(
            "{}{extra}T\n=\n\nA :code:`x = 1` b :pyc:`x = 1` c :cls:`y` d :pyc:`x = $` e :bad:`z` f :rb:`puts 1` g :dflt:`q = $`.\n",
            roles.concat()
        );
        let translated = translate_source(&rst, "").unwrap();
        assert_eq!(
            translated.output.body,
            "<section id=\"t\">\n<h1>T<a class=\"headerlink\" href=\"#t\" title=\"Link to this heading\">¶</a></h1>\n<p>A <code class=\"code docutils literal notranslate\"><span class=\"pre\">x</span> <span class=\"pre\">=</span> <span class=\"pre\">1</span></code> b <code class=\"code highlight pyc python docutils literal highlight-python\"><span class=\"n\">x</span> <span class=\"o\">=</span> <span class=\"mi\">1</span></code> c <code class=\"code highlight extra python docutils literal highlight-python\"><span class=\"n\">y</span></code> d <code class=\"code highlight pyc python docutils literal highlight-python\"><span class=\"n\">x</span> <span class=\"o\">=</span> <span class=\"err\">$</span></code> e <code class=\"code highlight bad nosuch docutils literal highlight-nosuch\">z</code> f <code class=\"code highlight rb ruby docutils literal highlight-ruby\">puts 1</code> g <code class=\"code highlight dflt default docutils literal highlight-default\">q = $</code>.</p>\n</section>\n"
        );
        assert_eq!(
            records(&translated),
            [
                lexing("index.rst:20", "'x = $'", "python"),
                not_known("index.rst:20", "'nosuch'"),
            ]
        );
        assert_eq!(
            translated.notices,
            ["highlighting: sphinx-ultra has no 'ruby' lexer; code in that language is not highlighted"]
        );
    }

    /// A literal of the code role, by hand: the text of one in a source loses
    /// the white space at its ends.
    fn inline_code(source: &str, language: &str) -> String {
        let mut literal = Node::elem("literal", Span::ZERO);
        literal.attrs.classes = vec!["code".to_string()];
        literal.set("language", AttrValue::Str(language.to_string()));
        literal.children = vec![Node::text_node(source, Span::ZERO)];
        let mut document = Node::elem("document", Span::ZERO);
        document.children = vec![literal];
        let translated = translate_tree(document).unwrap();
        assert_eq!(translated.records, [], "{language} {source:?}");
        assert!(translated.notices.is_empty(), "{language} {source:?}");
        let start =
            format!("<code class=\"code docutils literal highlight highlight-{language}\">");
        let body = translated.output.body;
        let code = body.strip_prefix(&start);
        let code = code.and_then(|code| code.strip_suffix("</code>"));
        code.unwrap_or_else(|| panic!("{body}")).to_string()
    }

    // oracle (Sphinx 9.1.0, Pygments 2.21.0): `highlight_block(source,
    // language, nowrap=True).strip()`.
    #[test]
    fn inline_code_is_trimmed_after_it_is_highlighted() {
        for (source, expected) in [
            ("a <b> & \"c\" @d", "a &lt;b&gt; &amp; \"c\" @d"),
            ("x", "x"),
            ("a\nb", "a\nb"),
            ("a  b ", "a  b"),
            ("\u{a0}x\u{a0}", "x"),
            ("", ""),
            ("\u{2028}x\u{2029}", "x"),
            ("\u{1c}x\u{1d}", "x"),
            ("\u{1e}x\u{1f}", "x"),
            ("\u{85}x\u{3000}", "x"),
            ("\tx\ty\t", "x\ty"),
            ("\n\nx\n\n", "x"),
            ("a\r\nb\r", "a\nb"),
            ("\u{a0}", ""),
            ("\u{200b}x\u{200b}", "\u{200b}x\u{200b}"),
            ("\u{1b}x", "\u{1b}x"),
            // The mark goes only from the very start, before the trim.
            ("\u{feff} x", "x"),
            (" \u{feff}x", "\u{feff}x"),
        ] {
            for language in ["text", "none"] {
                assert_eq!(
                    inline_code(source, language),
                    expected,
                    "{language} {source:?}"
                );
            }
        }
        // White space inside a span stays.
        for (language, source, expected) in [
            (
                "c",
                "a  ",
                "<span class=\"n\">a</span><span class=\"w\">  </span>",
            ),
            (
                "c",
                "  a",
                "<span class=\"w\">  </span><span class=\"n\">a</span>",
            ),
            ("c", "\u{a0}", "<span class=\"w\">\u{a0}</span>"),
            ("python", " x ", "<span class=\"n\">x</span>"),
            ("python", "", ""),
        ] {
            assert_eq!(
                inline_code(source, language),
                expected,
                "{language} {source:?}"
            );
        }
    }

    /// Checks the records of each source: where each code of [`ROLE`] or of a
    /// `python` block is located, as Sphinx prints it below the source
    /// directory.
    fn assert_located(rows: &[(&str, &[(&str, &str)])], files: &[(&str, &[u8])]) {
        for (rst, codes) in rows {
            let logged: Vec<_> = codes
                .iter()
                .map(|(location, source)| lexing(location, source, "python"))
                .collect();
            let translated = translate_project(rst, "", files).unwrap();
            assert_eq!(records(&translated), logged, "{rst}");
        }
    }

    // oracle (Sphinx 9.1.0): a project of each source. docutils loses the line
    // of the first paragraph Sphinx puts its label into, not its source.
    #[test]
    fn lexer_records_under_a_version_change() {
        let source = |rest: &str| format!("I\n=\n\n{ROLE}{rest}");
        let rows: [(String, &[(&str, &str)]); 7] = [
            (
                source(".. versionadded:: 1.0\n   Arg :pyc:`$ A`.\n\nnext\n"),
                &[("index.rst:9", "'$ A'")],
            ),
            (
                source(".. versionadded:: 1.0\n   Arg :pyc:`$ A`.\n\n   Content :pyc:`$ C`.\n\nnext\n"),
                &[("index.rst:", "'$ A'"), ("index.rst:10", "'$ C'")],
            ),
            (
                source(".. versionadded:: 1.0\n\n   Content :pyc:`$ C`.\n\n   Second :pyc:`$ D`.\n\nnext\n"),
                &[("index.rst:", "'$ C'"), ("index.rst:11", "'$ D'")],
            ),
            (
                source(".. versionadded:: 1.0\n\n   - item :pyc:`$ C`\n\nnext\n"),
                &[("index.rst:9", "'$ C'")],
            ),
            (
                source("Plain :pyc:`$ P`\ncontinued :pyc:`$ Q`.\n\n- item :pyc:`$ R`\n"),
                &[
                    ("index.rst:7", "'$ P'"),
                    ("index.rst:7", "'$ Q'"),
                    ("index.rst:10", "'$ R'"),
                ],
            ),
            (
                source(".. versionadded:: 1.0\n   Arg.\n\n   .. code-block:: python\n\n      v = $\n\nnext\n"),
                &[("index.rst:10", "'v = $'")],
            ),
            (
                source(".. deprecated:: 1.0\n   Arg :pyc:`$ A`.\n\n.. versionchanged:: 2.0\n\n   Content :pyc:`$ C`.\n\nnext\n"),
                &[("index.rst:9", "'$ A'"), ("index.rst:", "'$ C'")],
            ),
        ];
        let rows: Vec<_> = rows
            .iter()
            .map(|(rst, codes)| (rst.as_str(), *codes))
            .collect();
        assert_located(&rows, &[]);
    }

    // oracle (Sphinx 9.1.0): a project of each source. docutils counts the
    // lines of a cell from the first one of the cell.
    #[test]
    fn lexer_records_in_a_csv_cell() {
        let block_and_role = format!("{ROLE}T\n=\n\n.. csv-table:: Cap\n   :header: \"h1\", \"h2\"\n\n   \"e\", \".. code-block:: python\n\n      a = $\"\n   \"f\", \":pyc:`b = $`\"\n");
        let below_a_paragraph = format!("{ROLE}T\n=\n\n.. csv-table:: Cap\n\n   \"a\", \"b\"\n   \"c\", \"para\n\n   .. code-block:: python\n\n      a = $\n\n   :pyc:`i = $`\n   second :pyc:`j = $`\"\n");
        assert_located(
            &[
                (
                    &block_and_role,
                    &[("index.rst:1", "'a = $'"), ("index.rst:1", "'b = $'")],
                ),
                (
                    &below_a_paragraph,
                    &[
                        ("index.rst:3", "'a = $'"),
                        ("index.rst:7", "'i = $'"),
                        ("index.rst:7", "'j = $'"),
                    ],
                ),
            ],
            &[],
        );
    }

    // oracle (Sphinx 9.1.0): a project of each source.
    #[test]
    fn lexer_records_in_containers() {
        let blocks = "T\n=\n\n- item\n\n  .. code-block:: python\n\n     a = $\n\n.. note::\n\n   .. code-block:: python\n\n      b = $\n\n+--------------------------+\n| .. code-block:: python   |\n|                          |\n|    c = $                 |\n+--------------------------+\n\nRef [1]_.\n\n.. [1] note\n\n   .. code-block:: python\n\n      d = $\n\n.. include:: part.inc\n\n.. literalinclude:: e.py\n   :language: python\n\n.. code-block:: python\n   :caption: Cap\n\n   g = $\n";
        let roles = format!("{ROLE}T\n=\n\n:field :pyc:`n = $`: body :pyc:`b = $`\n\nterm :pyc:`t = $`\n   definition :pyc:`d = $`\n\n.. rubric:: Rub :pyc:`r = $`\n\n| line :pyc:`l = $`\n\n.. figure:: x.png\n\n   Caption :pyc:`f = $`\n");
        assert_located(
            &[
                (
                    blocks,
                    &[
                        ("index.rst:6", "'a = $'"),
                        ("index.rst:12", "'b = $'"),
                        ("index.rst:17", "'c = $'"),
                        ("index.rst:26", "'d = $'"),
                        ("part.inc:3", "'f = $'"),
                        ("index.rst:32", "'\\n\\ne = $\\n'"),
                        ("index.rst:35", "'g = $'"),
                    ],
                ),
                (
                    &roles,
                    &[
                        ("index.rst:7", "'n = $'"),
                        ("index.rst:7", "'b = $'"),
                        ("index.rst:9", "'t = $'"),
                        ("index.rst:10", "'d = $'"),
                        ("index.rst:13", "'r = $'"),
                        ("index.rst:14", "'l = $'"),
                        ("index.rst:18", "'f = $'"),
                    ],
                ),
            ],
            &[
                ("e.py", b"\n\ne = $\n"),
                ("part.inc", b"Inc.\n\n.. code-block:: python\n\n   f = $\n"),
                ("x.png", b"x"),
            ],
        );
    }

    // oracle (Sphinx 9.1.0): a project of each source ends with exit code 2,
    // the exception and, before it, these records.
    #[test]
    fn a_refused_option_ends_the_page() {
        for (options, rst, logged, exception, message, location) in [
            (
                "{'python': {'stripnl': 'maybe'}}",
                ".. code-block:: python\n\n   x = 1\n",
                vec![],
                "pygments.util.OptionError",
                "Invalid value 'maybe' for option stripnl; use 1/0, yes/no, true/false, on/off",
                "<SRCDIR>/index.rst:1",
            ),
            (
                "{'text': {'filters': ['nosuch']}}",
                "Text.\n\n.. code-block:: text\n\n   t\n",
                vec![not_known("index.rst:3", "'text'")],
                "pygments.util.ClassNotFound",
                "filter 'nosuch' not found",
                "<SRCDIR>/index.rst:3",
            ),
            (
                "{'python': {'filters': ['raiseonerror']}}",
                "Text.\n\n.. code-block:: python\n\n   x = $\n",
                vec![lexing("index.rst:3", "'x = $'", "python")],
                "pygments.filters.ErrorToken",
                "$",
                "<SRCDIR>/index.rst:3",
            ),
            (
                "{'python': {'stripnl': 'maybe'}}",
                ".. role:: pyc(code)\n   :language: python\n\nInline :pyc:`x`.\n",
                vec![],
                "pygments.util.OptionError",
                "Invalid value 'maybe' for option stripnl; use 1/0, yes/no, true/false, on/off",
                "<SRCDIR>/index.rst:4",
            ),
        ] {
            let conf = format!("highlight_options = {options}\n");
            let (crash, records) = crashed(rst, &conf);
            assert_eq!(crash.exception, exception, "{options}");
            assert_eq!(crash.message, message, "{options}");
            assert_eq!(
                crash.rendered_location.as_deref(),
                Some(location),
                "{options}"
            );
            let records: Vec<_> = records.iter().map(|record| record.render(true)).collect();
            assert_eq!(records, logged, "{options}");
        }
    }
}
