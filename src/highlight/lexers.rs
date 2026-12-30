//! The lexers of the port: `get_tokens` of each, with its options.

#![allow(dead_code)] // 5b-T37: the bridge is the first to call a lexer

use super::c;
use super::delegating::console;
#[cfg(test)]
use super::differential::RuleHits;
use super::engine::lex;
#[cfg(test)]
use super::engine::lex_recording;
use super::generated::{C, PYTB, PYTHON};
use super::preprocess::preprocess;
use super::table::LexerTable;
use super::tokens::Tok;

/// A Pygments lexer that sphinx-ultra has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ported {
    Text,
    Python,
    PythonConsole,
    PythonTraceback,
    C,
}

/// Which names of types `CLexer` highlights: its four flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CTypes {
    /// `stdlibhighlighting`.
    pub(crate) stdlib: bool,
    /// `c99highlighting`.
    pub(crate) c99: bool,
    /// `platformhighlighting`.
    pub(crate) platform: bool,
    /// `c11highlighting`.
    pub(crate) c11: bool,
}

/// The options that change a lexer's tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LexerOptions {
    pub(crate) stripnl: bool,
    pub(crate) stripall: bool,
    pub(crate) ensurenl: bool,
    /// Tabs are expanded when it is above 0.
    pub(crate) tabsize: i64,
    pub(crate) c: CTypes,
}

impl LexerOptions {
    /// Pygments' defaults.
    pub(crate) const PYGMENTS: LexerOptions = LexerOptions {
        stripnl: true,
        stripall: false,
        ensurenl: true,
        tabsize: 0,
        c: CTypes {
            stdlib: true,
            c99: true,
            platform: true,
            c11: true,
        },
    };
}

/// `lexer.get_tokens(text)`: the tokens of the preprocessed text in order,
/// empty values included.
pub(crate) fn tokens(lexer: Ported, text: &str, options: &LexerOptions) -> Vec<(Tok, String)> {
    tokens_with(lexer, text, options, &mut |table, text, retype, emit| {
        lex(table, text, &[0], retype, emit);
    })
}

/// [`tokens`], which adds the unique rules that matched to `hits`. `TextLexer`
/// has no rules.
#[cfg(test)]
pub(crate) fn tokens_recording(
    lexer: Ported,
    text: &str,
    options: &LexerOptions,
    hits: &mut RuleHits,
) -> Vec<(Tok, String)> {
    tokens_with(lexer, text, options, &mut |table, text, retype, emit| {
        lex_recording(table, text, &[0], retype, emit, hits);
    })
}

/// What [`lex`] calls `retype` and `emit`.
type Retype<'a> = dyn Fn(Tok, &str) -> Tok + 'a;
type Emit<'a, 't> = dyn FnMut(usize, Tok, &'t str) + 'a;

/// Lexes a text with a table from its state `root`: [`lex`] or
/// `lex_recording`.
type Lex<'a> = dyn for<'t> FnMut(&'static LexerTable, &'t str, &Retype<'_>, &mut Emit<'_, 't>) + 'a;

fn tokens_with(
    lexer: Ported,
    text: &str,
    options: &LexerOptions,
    lex_table: &mut Lex<'_>,
) -> Vec<(Tok, String)> {
    let text = preprocess(text, options);
    let mut tokens_of = |table: &'static LexerTable, text: &str, retype: &Retype<'_>| {
        let mut tokens = Vec::new();
        lex_table(table, text, retype, &mut |_, tok, value| {
            tokens.push((tok, value.to_string()));
        });
        tokens
    };
    match lexer {
        Ported::Text => vec![(Tok::TEXT, text)],
        Ported::Python => tokens_of(&PYTHON, &text, &as_it_is),
        Ported::PythonConsole => {
            console(&text, &mut |table, text| tokens_of(table, text, &as_it_is))
        }
        Ported::PythonTraceback => tokens_of(&PYTB, &text, &as_it_is),
        Ported::C => tokens_of(&C, &text, &|tok, value| c::retype(&options.c, tok, value)),
    }
}

/// The type a token keeps.
fn as_it_is(tok: Tok, _value: &str) -> Tok {
    tok
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Code points on which Python's character classes and the engine's could
    /// differ. The tokens are those of `PythonLexer` of Pygments 2.21.0.
    #[test]
    fn the_class_boundary_code_points() {
        const NAME: Tok = Tok::NAME;
        const TEXT: Tok = Tok::TEXT;
        const OP: Tok = Tok::OPERATOR;
        const INT: Tok = Tok::LITERAL_NUMBER_INTEGER;
        const FLOAT: Tok = Tok::LITERAL_NUMBER_FLOAT;
        const END: (Tok, &str) = (Tok::TEXT_WHITESPACE, "\n");
        let rows: [(&str, &[(Tok, &str)]); 4] = [
            // U+00B2 is no part of a name.
            (
                "été = x² + 1\n",
                &[
                    (NAME, "été"),
                    (TEXT, " "),
                    (OP, "="),
                    (TEXT, " "),
                    (NAME, "x"),
                    (Tok::ERROR, "²"),
                    (TEXT, " "),
                    (OP, "+"),
                    (TEXT, " "),
                    (INT, "1"),
                    END,
                ],
            ),
            // The mark U+0301 stays in its name.
            (
                "x\u{301} = cafe\u{301} + 1\n",
                &[
                    (NAME, "x\u{301}"),
                    (TEXT, " "),
                    (OP, "="),
                    (TEXT, " "),
                    (NAME, "cafe\u{301}"),
                    (TEXT, " "),
                    (OP, "+"),
                    (TEXT, " "),
                    (INT, "1"),
                    END,
                ],
            ),
            // U+001F is white space.
            (
                "a\u{1f}b = c\u{1f}+\u{1f}1\n",
                &[
                    (NAME, "a"),
                    (TEXT, "\u{1f}"),
                    (NAME, "b"),
                    (TEXT, " "),
                    (OP, "="),
                    (TEXT, " "),
                    (NAME, "c"),
                    (TEXT, "\u{1f}"),
                    (OP, "+"),
                    (TEXT, "\u{1f}"),
                    (INT, "1"),
                    END,
                ],
            ),
            // U+0663 is a digit.
            (
                "x = \u{663} + 1\u{663} + \u{663}.5 + a\u{663}\n",
                &[
                    (NAME, "x"),
                    (TEXT, " "),
                    (OP, "="),
                    (TEXT, " "),
                    (INT, "\u{663}"),
                    (TEXT, " "),
                    (OP, "+"),
                    (TEXT, " "),
                    (INT, "1\u{663}"),
                    (TEXT, " "),
                    (OP, "+"),
                    (TEXT, " "),
                    (FLOAT, "\u{663}.5"),
                    (TEXT, " "),
                    (OP, "+"),
                    (TEXT, " "),
                    (NAME, "a\u{663}"),
                    END,
                ],
            ),
        ];
        for (text, expected) in rows {
            let actual = tokens(Ported::Python, text, &LexerOptions::PYGMENTS);
            let actual: Vec<(Tok, &str)> = actual
                .iter()
                .map(|(tok, value)| (*tok, value.as_str()))
                .collect();
            assert_eq!(actual, expected, "{text:?}");
        }
    }

    /// A `File` line with something behind its number that no rule reads.
    /// `PythonTracebackLexer` of Pygments 2.21.0 never ends on it, nor does a
    /// Sphinx build: a look-ahead enters the state for frames, which has no
    /// rule for the line and is left again, without a character read. The port
    /// differs on purpose, because a build must not hang on a user's text: it
    /// takes the next rule, the one for lines outside a traceback.
    #[test]
    fn the_traceback_lexer_ends_where_pygments_does_not() {
        for text in [
            "  File \"a\", line 1?\n",
            "  File \"a\", line 1 \n",
            "  File \"a\", line 1, in\n",
        ] {
            let expected = [
                (Tok::GENERIC_TRACEBACK, String::new()),
                (Tok::OTHER, text.to_string()),
            ];
            for lexer in [Ported::PythonTraceback, Ported::PythonConsole] {
                let actual = tokens(lexer, text, &LexerOptions::PYGMENTS);
                assert_eq!(actual, expected, "{lexer:?} {text:?}");
            }
        }
        // Between two prompts. The empty token is lost where a prompt is put
        // into the tokens of the traceback lexer.
        let text = ">>> f(1)\n  File \"a\", line 1?\n>>> 2\n";
        let expected = [
            (Tok::GENERIC_PROMPT, ">>> "),
            (Tok::NAME, "f"),
            (Tok::PUNCTUATION, "("),
            (Tok::LITERAL_NUMBER_INTEGER, "1"),
            (Tok::PUNCTUATION, ")"),
            (Tok::TEXT_WHITESPACE, "\n"),
            (Tok::OTHER, "  File \"a\", line 1?\n"),
            (Tok::TEXT, ""),
            (Tok::GENERIC_PROMPT, ">>> "),
            (Tok::LITERAL_NUMBER_INTEGER, "2"),
            (Tok::TEXT_WHITESPACE, "\n"),
        ];
        let expected = expected.map(|(tok, value)| (tok, value.to_string()));
        let actual = tokens(Ported::PythonConsole, text, &LexerOptions::PYGMENTS);
        assert_eq!(actual, expected, "{text:?}");
    }
}
