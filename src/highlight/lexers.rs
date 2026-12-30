//! The lexers of the port: `get_tokens` of each, with its options.

#![allow(dead_code)] // 5b-T37: the bridge is the first to call a lexer

#[cfg(test)]
use super::differential::RuleHits;
use super::engine::lex;
#[cfg(test)]
use super::engine::lex_recording;
use super::generated::PYTHON;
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
    tokens_with(lexer, text, options, &mut |table, text, emit| {
        lex(table, text, &[0], &as_it_is, emit);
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
    tokens_with(lexer, text, options, &mut |table, text, emit| {
        lex_recording(table, text, &[0], &as_it_is, emit, hits);
    })
}

/// Lexes a text with a table from its state `root`: [`lex`] or
/// `lex_recording`.
type Lex<'a> =
    dyn for<'t> FnMut(&'static LexerTable, &'t str, &mut dyn FnMut(usize, Tok, &'t str)) + 'a;

fn tokens_with(
    lexer: Ported,
    text: &str,
    options: &LexerOptions,
    lex_table: &mut Lex<'_>,
) -> Vec<(Tok, String)> {
    let text = preprocess(text, options);
    let table = match lexer {
        Ported::Text => return vec![(Tok::TEXT, text)],
        Ported::Python => &PYTHON,
        // 5b-T35
        Ported::PythonConsole => unreachable!("the Python console lexer is not ported"),
        // 5b-T35
        Ported::PythonTraceback => unreachable!("the Python traceback lexer is not ported"),
        // 5b-T36
        Ported::C => unreachable!("the C lexer is not ported"),
    };
    let mut tokens = Vec::new();
    lex_table(table, &text, &mut |_, tok, value| {
        tokens.push((tok, value.to_string()));
    });
    tokens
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
                "x\u{301} = café + 1\n",
                &[
                    (NAME, "x\u{301}"),
                    (TEXT, " "),
                    (OP, "="),
                    (TEXT, " "),
                    (NAME, "café"),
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
}
