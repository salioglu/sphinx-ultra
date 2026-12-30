//! What Pygments does to a source before it is lexed.

#![allow(dead_code)] // 5b-T37: the bridge is the first to call a lexer

use super::lexers::LexerOptions;
use crate::rst::block::{py_expandtabs, py_strip};

/// `Lexer._preprocess_lexer_input` (`SP/pygments/lexer.py`) for a `str`.
///
/// `options.tabsize` must fit a C `int`: for a larger one `str.expandtabs`
/// raises `OverflowError`, which the caller has to do.
pub(crate) fn preprocess(text: &str, options: &LexerOptions) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let stripped = if options.stripall {
        py_strip(&text)
    } else if options.stripnl {
        text.trim_matches('\n')
    } else {
        &text
    };
    let mut text = if options.tabsize > 0 {
        py_expandtabs(stripped, options.tabsize)
    } else {
        stripped.to_string()
    };
    if options.ensurenl && !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preprocess_rows() {
        const DEFAULTS: LexerOptions = LexerOptions::PYGMENTS;
        let keep_newlines = LexerOptions {
            stripnl: false,
            ..DEFAULTS
        };
        let strip_all = LexerOptions {
            stripall: true,
            ..DEFAULTS
        };
        let as_it_ends = LexerOptions {
            ensurenl: false,
            ..DEFAULTS
        };
        let tabs = |tabsize| LexerOptions {
            tabsize,
            ..DEFAULTS
        };
        let blank_lines = "\n\n a\n\n b \n\n\n";
        for (text, options, expected) in [
            ("\u{feff}x = 1", DEFAULTS, "x = 1\n"),
            ("\u{feff}\u{feff}x", DEFAULTS, "\u{feff}x\n"),
            ("a\r\nb\rc", DEFAULTS, "a\nb\nc\n"),
            (blank_lines, DEFAULTS, " a\n\n b \n"),
            (blank_lines, keep_newlines, blank_lines),
            ("  \n x  \n\n", strip_all, "x\n"),
            ("\x1c\u{85}x\u{200b}\u{3000}", strip_all, "x\u{200b}\n"),
            ("\n\n", DEFAULTS, "\n"),
            ("\n\n", keep_newlines, "\n\n"),
            ("if x:\n\treturn\ta", tabs(4), "if x:\n    return  a\n"),
            ("\tx", tabs(0), "\tx\n"),
            ("\tx", tabs(-1), "\tx\n"),
            ("\té\tx", tabs(4), "    é   x\n"),
            ("x", as_it_ends, "x"),
            ("", DEFAULTS, "\n"),
            ("", as_it_ends, ""),
        ] {
            assert_eq!(preprocess(text, &options), expected, "{text:?} {options:?}");
        }
    }
}
