//! The lexers of the port: `get_tokens` of each, with its options.

#![allow(dead_code)] // 5b-T37: the bridge is the first to call a lexer

#[cfg(test)]
use super::differential::RuleHits;
use super::preprocess::preprocess;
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
    let text = preprocess(text, options);
    match lexer {
        Ported::Text => vec![(Tok::TEXT, text)],
        // 5b-T34
        Ported::Python => unreachable!("the Python lexer is not ported"),
        // 5b-T35
        Ported::PythonConsole => unreachable!("the Python console lexer is not ported"),
        // 5b-T35
        Ported::PythonTraceback => unreachable!("the Python traceback lexer is not ported"),
        // 5b-T36
        Ported::C => unreachable!("the C lexer is not ported"),
    }
}

/// [`tokens`], which adds the unique rules that matched to `hits`. `TextLexer`
/// has no rules.
#[cfg(test)]
pub(crate) fn tokens_recording(
    lexer: Ported,
    text: &str,
    options: &LexerOptions,
    _hits: &mut RuleHits,
) -> Vec<(Tok, String)> {
    tokens(lexer, text, options)
}
