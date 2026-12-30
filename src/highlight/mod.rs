//! Code highlighting: the calls Sphinx's HTML writer makes of
//! `PygmentsBridge` (`SP/sphinx/highlighting.py`).
//!
//! Neither function runs a lexer of the port yet. Both give what Pygments
//! gives for a lexer that emits its whole input as one `Text` token: exact for
//! a `text` or `none` source without line numbers, emphasized lines and
//! options, unhighlighted for every other language.

mod delegating;
#[cfg(test)]
mod differential;
mod engine;
pub(crate) mod format_html;
#[allow(dead_code)] // 5b-T36: the C lexer is the last to use its table
mod generated;
mod lexers;
mod preprocess;
mod table;
#[allow(dead_code)] // 5b-T37: the bridge is the first to read a type's class
pub(crate) mod tokens;

use crate::html::pytext::PyLiteral;
use crate::utils::py_isspace;

/// One call of `PygmentsBridge.highlight_block` for a block
/// (`SP/sphinx/writers/html5.py:604-630`).
#[derive(Debug, Clone)]
pub(crate) struct HighlightRequest<'a> {
    /// `node.rawsource`.
    pub(crate) source: &'a str,
    /// `node.get('language', 'default')`, as the node spells it.
    pub(crate) language: &'a str,
    /// `config.highlight_options.get(lang, {})`.
    #[allow(dead_code)] // 5b-T38
    pub(crate) options: Option<&'a PyLiteral>,
    /// `node.get('force', False)`.
    #[allow(dead_code)] // 5b-T38
    pub(crate) force: bool,
    #[allow(dead_code)] // 5b-T38
    pub(crate) linenos: LineNos,
    /// The node's `highlight_args`.
    #[allow(dead_code)] // 5b-T38
    pub(crate) args: HighlightArgs,
}

/// `linenos` as `HtmlFormatter` reads it: `Off` for a node without line
/// numbers; else `Inline` when `html_codeblock_linenos_style` is `'inline'`
/// and `Table` for any other value, the empty one included.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum LineNos {
    #[default]
    Off,
    Inline,
    Table,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HighlightArgs {
    /// `hl_lines`; `None` when the key is absent.
    pub(crate) hl_lines: Option<Vec<i64>>,
    /// `linenostart`: its decimal text as the node stores it (an optional
    /// `-`, any number of digits).
    pub(crate) linenostart: Option<String>,
}

/// A record of `PygmentsBridge`: `location=node`, `type='misc'`,
/// `subtype='highlighting_failure'`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HighlightWarning {
    pub(crate) message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Highlighted {
    pub(crate) html: String,
    pub(crate) warnings: Vec<HighlightWarning>,
}

/// What `highlight_block` returns:
/// `<div class="highlight"><pre><span></span>…</pre></div>\n`.
///
/// Reads `source` and `language` only: line numbers, emphasized lines,
/// options and `force` have no effect yet.
pub(crate) fn highlight_block(request: &HighlightRequest<'_>) -> Highlighted {
    let code = escape(&lexer_input(request.source, request.language));
    Highlighted {
        html: format!("<div class=\"highlight\"><pre><span></span>{code}</pre></div>\n"),
        warnings: Vec::new(),
    }
}

/// `highlight_block(node.astext(), lang, opts=opts, location=node,
/// nowrap=True).strip()` (`SP/sphinx/writers/html5.py:690-700`). `options`
/// has no effect yet.
#[allow(dead_code)] // 5b-T38
pub(crate) fn highlight_inline(
    source: &str,
    language: &str,
    _options: Option<&PyLiteral>,
) -> Highlighted {
    let code = escape(&lexer_input(source, language));
    Highlighted {
        html: code.trim_matches(py_isspace).to_string(),
        warnings: Vec::new(),
    }
}

/// The text a lexer gets: `Lexer._preprocess_lexer_input`
/// (`SP/pygments/lexer.py:206-251`) under the default options, for the lexer
/// Sphinx takes for `language`.
fn lexer_input(source: &str, language: &str) -> String {
    let text = source.strip_prefix('\u{feff}').unwrap_or(source);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = if keeps_newlines(language) {
        text.as_str()
    } else {
        text.trim_matches('\n')
    };
    let end = if text.ends_with('\n') { "" } else { "\n" };
    format!("{text}{end}")
}

/// Whether Sphinx makes the lexer of `language` with `stripnl=False`: the
/// names of its `lexer_classes` and those `get_lexer` maps to one of them
/// (`SP/sphinx/highlighting.py:44-50`, `:148-155`). The names are case
/// sensitive. A name Pygments does not know, which Sphinx lexes as `none`,
/// is not told from the others.
fn keeps_newlines(language: &str) -> bool {
    matches!(
        language,
        "none"
            | "python"
            | "pycon"
            | "rest"
            | "c"
            | "py"
            | "py3"
            | "python3"
            | "default"
            | "pycon3"
    )
}

/// The escape of `HtmlFormatter`: quotes stay.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The `highlight_args` attribute read back; `None` for a text that is none
/// of the shapes the read writes: `{}`, `{'hl_lines': [1, 2]}`,
/// `{'linenostart': 3}`, or both keys in this order.
pub(crate) fn parse_highlight_args(text: &str) -> Option<HighlightArgs> {
    let items = text.strip_prefix('{')?.strip_suffix('}')?;
    let mut args = HighlightArgs::default();
    if items.is_empty() {
        return Some(args);
    }
    let mut linenostart = Some(items);
    if let Some(rest) = items.strip_prefix("'hl_lines': [") {
        let (lines, rest) = rest.split_once(']')?;
        args.hl_lines = Some(parse_lines(lines)?);
        linenostart = match rest {
            "" => None,
            _ => Some(rest.strip_prefix(", ")?),
        };
    }
    if let Some(item) = linenostart {
        let number = item.strip_prefix("'linenostart': ")?;
        args.linenostart = Some(decimal(number)?.to_string());
    }
    Some(args)
}

/// The integers of a list's text, `None` for one outside `i64`.
fn parse_lines(text: &str) -> Option<Vec<i64>> {
    if text.is_empty() {
        return Some(Vec::new());
    }
    text.split(", ")
        .map(|number| decimal(number)?.parse().ok())
        .collect()
}

/// `text` when it is an optional `-` and ASCII digits.
fn decimal(text: &str) -> Option<&str> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let valid = !digits.is_empty() && digits.bytes().all(|digit| digit.is_ascii_digit());
    valid.then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::translator::golden::reference_body;

    fn request<'a>(source: &'a str, language: &'a str) -> HighlightRequest<'a> {
        HighlightRequest {
            source,
            language,
            options: None,
            force: false,
            linenos: LineNos::Off,
            args: HighlightArgs::default(),
        }
    }

    fn block(source: &str, language: &str) -> Highlighted {
        highlight_block(&request(source, language))
    }

    /// The block Sphinx writes around the escaped lines `inner`.
    fn wrapped(inner: &str) -> Highlighted {
        Highlighted {
            html: format!("<div class=\"highlight\"><pre><span></span>{inner}</pre></div>\n"),
            warnings: Vec::new(),
        }
    }

    // oracle: the reference pages; `S5b/plan5b2/probes/p02_highlight.out`,
    // section 1, lists them.
    #[test]
    fn the_stub_matches_the_reference_text_and_none_blocks() {
        let html = block("   deep text\nshallow text", "text").html;
        assert_eq!(html, wrapped("   deep text\nshallow text\n").html);
        let page = reference_body("core/sphinx_read_snippets/sphinx_read-0777", "index");
        let expected = format!("<div class=\"highlight-text notranslate\">{html}</div>\n");
        assert!(page.contains(&expected), "{page}");

        let forced = HighlightRequest {
            force: true,
            ..request("plain", "none")
        };
        let html = highlight_block(&forced).html;
        let expected = format!("<div class=\"highlight-none notranslate\">{html}</div>\n");
        for (case, page) in [
            ("core/sphinx_read_snippets/sphinx_read-0569", "index"),
            ("core/environment_projects/highlight_language_project", "a"),
        ] {
            let body = reference_body(case, page);
            assert!(body.contains(&expected), "{case}: {body}");
        }
    }

    // oracle: `S5b/plan5b2/probes/p02_highlight.out`, section 2; from the
    // row of three newlines on, `S5b/t30a/t30a_stub.out`, section 2.
    #[test]
    fn stub_rows() {
        for (source, text, none) in [
            ("x = 1", "x = 1\n", "x = 1\n"),
            ("x = 1\n", "x = 1\n", "x = 1\n"),
            ("\n\nlead\n", "lead\n", "\n\nlead\n"),
            ("trail\n\n\n", "trail\n", "trail\n\n\n"),
            ("a\r\nb\rc", "a\nb\nc\n", "a\nb\nc\n"),
            ("", "\n", "\n"),
            ("\n", "\n", "\n"),
            (
                "  indent\n\ttab  \n",
                "  indent\n\ttab  \n",
                "  indent\n\ttab  \n",
            ),
            ("a\n\nb", "a\n\nb\n", "a\n\nb\n"),
            ("\n\n\n", "\n", "\n\n\n"),
            ("\r", "\n", "\n"),
            ("a\r", "a\n", "a\n"),
            ("a\r\r\n", "a\n", "a\n\n"),
            ("\r\ra", "a\n", "\n\na\n"),
            // Only newlines go: no other white space at the ends does.
            ("\u{c}\nx\n\u{c}", "\u{c}\nx\n\u{c}\n", "\u{c}\nx\n\u{c}\n"),
            ("\u{b}x\u{b}", "\u{b}x\u{b}\n", "\u{b}x\u{b}\n"),
            ("\n \nx\n \n", " \nx\n \n", "\n \nx\n \n"),
            ("x ", "x \n", "x \n"),
            ("\tx\ty", "\tx\ty\n", "\tx\ty\n"),
            // One byte order mark at the start goes, before the newlines.
            ("\u{feff}x", "x\n", "x\n"),
            ("\u{feff}\nx", "x\n", "\nx\n"),
            ("\u{feff}\u{feff}x", "\u{feff}x\n", "\u{feff}x\n"),
            ("\n\u{feff}x", "\u{feff}x\n", "\n\u{feff}x\n"),
            ("x\u{feff}", "x\u{feff}\n", "x\u{feff}\n"),
            ("\u{feff}", "\n", "\n"),
            (
                "&amp; <a href=\"b\" c='d'> @e",
                "&amp;amp; &lt;a href=\"b\" c='d'&gt; @e\n",
                "&amp;amp; &lt;a href=\"b\" c='d'&gt; @e\n",
            ),
            // Neither ends a line.
            (
                "a\u{2028}b\u{85}c",
                "a\u{2028}b\u{85}c\n",
                "a\u{2028}b\u{85}c\n",
            ),
        ] {
            assert_eq!(block(source, "text"), wrapped(text), "text {source:?}");
            assert_eq!(block(source, "none"), wrapped(none), "none {source:?}");
        }
    }

    // oracle: `S5b/t30a/t30a_stub.out`, section 1 (`stripnl` of the lexer
    // each name gets). Sphinx lexes `nosuchlang` as `none`, with a record:
    // T37.
    #[test]
    fn the_languages_that_keep_their_newlines() {
        for language in [
            "none", "python", "pycon", "rest", "c", "py", "py3", "python3", "default", "pycon3",
        ] {
            let kept = block("\n\nlead\n", language);
            assert_eq!(kept, wrapped("\n\nlead\n"), "{language}");
        }
        for language in [
            "text",
            "ruby",
            "rst",
            "cpp",
            "python2",
            "Python",
            "C",
            "guess",
            "nosuchlang",
        ] {
            let stripped = block("\n\nlead\n", language);
            assert_eq!(stripped, wrapped("lead\n"), "{language}");
        }
    }

    // oracle: `S5b/plan5b2/probes/p02_highlight.out`, section 2.
    #[test]
    fn the_stub_escapes_as_pygments_does() {
        for (token, expected) in [
            ("&", "&amp;"),
            ("<", "&lt;"),
            (">", "&gt;"),
            ("\"", "\""),
            ("'", "'"),
            ("@", "@"),
            ("é —", "é —"),
        ] {
            let html = block(token, "none").html;
            assert_eq!(
                html,
                format!("<div class=\"highlight\"><pre><span></span>{expected}\n</pre></div>\n"),
                "{token}"
            );
        }
    }

    // oracle: `S5b/plan5b2/probes/p02_highlight.out`, section 3; from the
    // row of U+2028 on, `S5b/t30a/t30a_stub.out`, section 3.
    #[test]
    fn inline_stub_rows() {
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
                let expected = Highlighted {
                    html: expected.to_string(),
                    warnings: Vec::new(),
                };
                let inline = highlight_inline(source, language, None);
                assert_eq!(inline, expected, "{language} {source:?}");
            }
        }
    }

    // The values of the committed trees
    // (`S5b/plan5b2/probes/p02_highlight.out`, section 4) and the edges.
    #[test]
    fn highlight_args_rows() {
        let args = |hl_lines: Option<&[i64]>, linenostart: Option<&str>| {
            Some(HighlightArgs {
                hl_lines: hl_lines.map(<[i64]>::to_vec),
                linenostart: linenostart.map(str::to_string),
            })
        };
        for (text, expected) in [
            ("{}", args(None, None)),
            ("{'hl_lines': [1, 2]}", args(Some(&[1, 2]), None)),
            ("{'hl_lines': [2, 4, 5]}", args(Some(&[2, 4, 5]), None)),
            ("{'hl_lines': [1]}", args(Some(&[1]), None)),
            ("{'hl_lines': [0]}", args(Some(&[0]), None)),
            ("{'hl_lines': []}", args(Some(&[]), None)),
            ("{'hl_lines': [-1, -0]}", args(Some(&[-1, 0]), None)),
            (
                "{'hl_lines': [9223372036854775807]}",
                args(Some(&[i64::MAX]), None),
            ),
            ("{'linenostart': 1}", args(None, Some("1"))),
            ("{'linenostart': 98}", args(None, Some("98"))),
            ("{'linenostart': 0}", args(None, Some("0"))),
            ("{'linenostart': -3}", args(None, Some("-3"))),
            ("{'linenostart': -0}", args(None, Some("-0"))),
            (
                "{'linenostart': 99999999999999999999}",
                args(None, Some("99999999999999999999")),
            ),
            (
                "{'hl_lines': [1, 3, 4], 'linenostart': 8}",
                args(Some(&[1, 3, 4]), Some("8")),
            ),
            (
                "{'hl_lines': [], 'linenostart': 1}",
                args(Some(&[]), Some("1")),
            ),
        ] {
            assert_eq!(parse_highlight_args(text), expected, "{text}");
        }
        for text in [
            "",
            "True",
            "{'x': 1}",
            "{'hl_lines': [1,",
            "{'linenostart': 1, 'hl_lines': [1]}",
            "{'hl_lines': [99999999999999999999]}",
            "{'hl_lines': [9223372036854775808]}",
            "{ }",
            " {}",
            "{} ",
            "{}\n",
            "{'hl_lines': [1,2]}",
            "{'hl_lines': [1, 2, ]}",
            "{'hl_lines': [1, ]}",
            "{'hl_lines': [, 1]}",
            "{'hl_lines': [ 1]}",
            "{'hl_lines': [+1]}",
            "{'hl_lines': [-]}",
            "{'hl_lines': [x]}",
            "{'hl_lines': [1]",
            "{'hl_lines': [1],}",
            "{'hl_lines': [1]}, 'linenostart': 1}",
            "{'hl_lines': [1],'linenostart': 1}",
            "{'hl_lines': [1], 'linenostart': }",
            "{'hl_lines': [1], 'hl_lines': [1]}",
            "{\"hl_lines\": [1]}",
            "{'hl_lines':[1]}",
            "{'hl_lines': None}",
            "{'linenostart': }",
            "{'linenostart': +1}",
            "{'linenostart': -}",
            "{'linenostart': --1}",
            "{'linenostart': 1,}",
            "{'linenostart': 1 }",
            "{'linenostart':  1}",
            "{'linenostart': 1.0}",
            "{'linenostart': '1'}",
            "{'linenostart': None}",
            "{'linenostart': \u{661}}",
            "{'linenostart': 1}}",
            "{\"linenostart\": 1}",
        ] {
            assert_eq!(parse_highlight_args(text), None, "{text:?}");
        }
    }
}
