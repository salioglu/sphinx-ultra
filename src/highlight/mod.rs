//! Code highlighting: the calls Sphinx's HTML writer makes of
//! `PygmentsBridge` (`SP/sphinx/highlighting.py`).
//!
//! The port has the lexers of Python, its console sessions and tracebacks, C
//! and plain text. Code in another language that Pygments knows is written
//! without highlighting, and a notice says so.

mod c;
mod delegating;
#[cfg(test)]
mod differential;
mod engine;
pub(crate) mod format_html;
mod generated;
mod lang;
mod lexers;
mod preprocess;
mod table;
pub(crate) mod tokens;

use crate::html::pytext::PyLiteral;
pub(crate) use lang::OptionCrash;

/// One call of `PygmentsBridge.highlight_block` for a block
/// (`SP/sphinx/writers/html5.py:604-630`).
#[derive(Debug, Clone)]
pub(crate) struct HighlightRequest<'a> {
    /// `node.rawsource`.
    pub(crate) source: &'a str,
    /// `node.get('language', 'default')`, as the node spells it.
    pub(crate) language: &'a str,
    /// `config.highlight_options.get(lang, {})`.
    pub(crate) options: Option<&'a PyLiteral>,
    /// `node.get('force', False)`.
    pub(crate) force: bool,
    pub(crate) linenos: LineNos,
    /// The node's `highlight_args`.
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
    /// The text of each NOTICE, without a prefix, in the order they arose.
    pub(crate) notices: Vec<String>,
}

/// `PygmentsBridge.highlight_block` for a block:
/// `<div class="highlight"><pre><span></span>…</pre></div>\n`, or the table of
/// [`LineNos::Table`]. The error is the exception that ends Sphinx's build.
pub(crate) fn highlight_block(request: &HighlightRequest<'_>) -> Result<Highlighted, OptionCrash> {
    lang::highlight(request, false)
}

/// `highlight_block(source, language, opts=options, nowrap=True)`, the call
/// for an inline literal (`SP/sphinx/writers/html5.py:689-692`): the lines
/// alone, with the white space at their ends, which the writer strips.
pub(crate) fn highlight_inline(
    source: &str,
    language: &str,
    options: Option<&PyLiteral>,
) -> Result<Highlighted, OptionCrash> {
    let request = HighlightRequest {
        source,
        language,
        options,
        force: false,
        linenos: LineNos::Off,
        args: HighlightArgs::default(),
    };
    lang::highlight(&request, true)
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
        highlight_block(&request(source, language)).unwrap()
    }

    /// The block Sphinx writes around the escaped lines `inner`.
    fn wrapped(inner: &str) -> Highlighted {
        Highlighted {
            html: format!("<div class=\"highlight\"><pre><span></span>{inner}</pre></div>\n"),
            warnings: Vec::new(),
            notices: Vec::new(),
        }
    }

    // oracle: the reference pages.
    #[test]
    fn text_and_none_blocks_match_the_reference_pages() {
        let html = block("   deep text\nshallow text", "text").html;
        assert_eq!(html, wrapped("   deep text\nshallow text\n").html);
        let page = reference_body("core/sphinx_read_snippets/sphinx_read-0777", "index");
        let expected = format!("<div class=\"highlight-text notranslate\">{html}</div>\n");
        assert!(page.contains(&expected), "{page}");

        let forced = HighlightRequest {
            force: true,
            ..request("plain", "none")
        };
        let html = highlight_block(&forced).unwrap().html;
        let expected = format!("<div class=\"highlight-none notranslate\">{html}</div>\n");
        for (case, page) in [
            ("core/sphinx_read_snippets/sphinx_read-0569", "index"),
            ("core/environment_projects/highlight_language_project", "a"),
        ] {
            let body = reference_body(case, page);
            assert!(body.contains(&expected), "{case}: {body}");
        }
    }

    // oracle (Sphinx 9.1.0, Pygments 2.21.0): `highlight_block(source,
    // language)`.
    #[test]
    fn text_and_none_rows() {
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

    // oracle (Pygments 2.21.0): `highlight_block(token, 'none')`.
    #[test]
    fn code_is_escaped_as_pygments_does() {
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

    /// An inline call is the block call without the tags around the lines,
    /// and with its error tokens and its options.
    //
    // oracle (Sphinx 9.1.0): `highlight_block(source, language, opts=options,
    // nowrap=True)`.
    #[test]
    fn an_inline_call_has_the_lines_alone() {
        let inline = highlight_inline("x = $\n", "python", None).unwrap();
        let spans =
            "<span class=\"n\">x</span> <span class=\"o\">=</span> <span class=\"err\">$</span>\n";
        assert_eq!(inline.html, spans);
        assert_eq!(
            inline.warnings,
            [HighlightWarning {
                message: "Lexing literal_block 'x = $\\n' as \"python\" resulted in an error at token: '$'. Retrying in relaxed mode.".to_string()
            }]
        );
        assert_eq!(
            block("x = $\n", "python"),
            Highlighted {
                html: wrapped(spans).html,
                ..inline
            }
        );

        let options = PyLiteral::Dict(vec![(
            "stripnl".to_string(),
            PyLiteral::Str("maybe".to_string()),
        )]);
        let refused = highlight_inline("x", "python", Some(&options)).unwrap_err();
        assert_eq!(refused.exception, "pygments.util.OptionError");
    }

    // The values of the committed trees and the edges.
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
