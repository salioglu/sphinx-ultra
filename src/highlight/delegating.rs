//! The Python console lexer: the port of `PythonConsoleLexer`
//! (`SP/pygments/lexers/python.py`) and of the `DelegatingLexer` and
//! `do_insertions` it is made of (`SP/pygments/lexer.py`).

use super::generated::{PYCON_BASE, PYTB, PYTHON};
use super::table::LexerTable;
use super::tokens::Tok;

/// A type and a value.
type Token = (Tok, String);

/// `PythonConsoleLexer(python3=True).get_tokens_unprocessed(text)`: the
/// prompts and the output from the console's own table, the code after the
/// prompts from the Python lexer, the tracebacks from the traceback lexer.
/// Each of the two lexers gets all its parts of the session as one text, so a
/// string may go on after the next prompt.
///
/// `lex` gives the tokens of a text by a table, from its state `root`.
pub(crate) fn console(
    text: &str,
    lex: &mut dyn FnMut(&'static LexerTable, &str) -> Vec<Token>,
) -> Vec<Token> {
    let session = lex(&PYCON_BASE, text);
    let (code, others) = take_out(session, Tok::OTHER_CODE);
    let session = do_insertions(others, lex(&PYTHON, &code));
    let (tracebacks, others) = take_out(session, Tok::OTHER_TRACEBACK);
    do_insertions(others, lex(&PYTB, &tracebacks))
}

/// `DelegatingLexer.get_tokens_unprocessed` up to its root lexer: the text of
/// the tokens of the type `needle`, and every other token with its place, a
/// byte offset, in that text.
fn take_out(tokens: Vec<Token>, needle: Tok) -> (String, Vec<(usize, Token)>) {
    let mut text = String::new();
    let mut others = Vec::new();
    for (tok, value) in tokens {
        if tok == needle {
            text.push_str(&value);
        } else {
            others.push((text.len(), (tok, value)));
        }
    }
    (text, others)
}

/// `do_insertions`: puts each insertion at its byte offset into the text that
/// the values of `tokens` make up, and splits the token around that place.
///
/// The offsets do not decrease, and each is a character boundary of the text.
/// As in Pygments, a token with an empty value stays only when there is no
/// insertion.
fn do_insertions(insertions: Vec<(usize, Token)>, tokens: Vec<Token>) -> Vec<Token> {
    if insertions.is_empty() {
        return tokens;
    }
    let mut merged = Vec::with_capacity(insertions.len() + tokens.len());
    let mut insertions = insertions.into_iter().peekable();
    let mut start = 0;
    for (tok, mut value) in tokens {
        let end = start + value.len();
        let mut done = start;
        while let Some((index, insertion)) = insertions.next_if(|(index, _)| *index <= end) {
            if index > done {
                merged.push((tok, value[done - start..index - start].to_string()));
                done = index;
            }
            merged.push(insertion);
        }
        if done < end {
            value.drain(..done - start);
            merged.push((tok, value));
        }
        start = end;
    }
    merged.extend(insertions.map(|(_, insertion)| insertion));
    merged
}

#[cfg(test)]
mod tests {
    use super::super::differential::FIXTURE;
    use super::super::lexers::{tokens, LexerOptions, Ported};
    use super::*;

    /// The options Sphinx gives the lexer of a `pycon` block.
    const SPHINX: LexerOptions = LexerOptions {
        stripnl: false,
        ..LexerOptions::PYGMENTS
    };

    /// The insertions by index, the root lexer's tokens, and what
    /// `do_insertions` of Pygments 2.21.0 makes of them.
    #[test]
    fn do_insertions_rows() {
        type Insertions<'a> = &'a [(usize, Tok, &'a str)];
        type Values<'a> = &'a [(Tok, &'a str)];
        const NAME: Tok = Tok::NAME;
        const OP: Tok = Tok::OPERATOR;
        const TEXT: Tok = Tok::TEXT;
        const PROMPT: Tok = Tok::GENERIC_PROMPT;
        const OUTPUT: Tok = Tok::GENERIC_OUTPUT;
        let owned = |tok: Tok, value: &str| (tok, value.to_string());
        let rows: [(Insertions<'_>, Values<'_>, Values<'_>); 10] = [
            // Without an insertion a token with an empty value stays.
            (
                &[],
                &[(NAME, "ab"), (TEXT, ""), (OP, "+")],
                &[(NAME, "ab"), (TEXT, ""), (OP, "+")],
            ),
            (
                &[(0, PROMPT, ">>> ")],
                &[(NAME, "ab"), (OP, "+")],
                &[(PROMPT, ">>> "), (NAME, "ab"), (OP, "+")],
            ),
            // Inside a token, which is split.
            (
                &[(3, PROMPT, "... ")],
                &[(NAME, "a"), (TEXT, "b\ncd"), (OP, "+")],
                &[
                    (NAME, "a"),
                    (TEXT, "b\n"),
                    (PROMPT, "... "),
                    (TEXT, "cd"),
                    (OP, "+"),
                ],
            ),
            (
                &[(1, PROMPT, "1"), (3, PROMPT, "2")],
                &[(TEXT, "abcd")],
                &[
                    (TEXT, "a"),
                    (PROMPT, "1"),
                    (TEXT, "bc"),
                    (PROMPT, "2"),
                    (TEXT, "d"),
                ],
            ),
            // Between two tokens: neither is split.
            (
                &[(2, PROMPT, "... ")],
                &[(NAME, "ab"), (OP, "+")],
                &[(NAME, "ab"), (PROMPT, "... "), (OP, "+")],
            ),
            (
                &[(1, PROMPT, "1"), (1, OUTPUT, "2")],
                &[(TEXT, "ab")],
                &[(TEXT, "a"), (PROMPT, "1"), (OUTPUT, "2"), (TEXT, "b")],
            ),
            // After the last token.
            (
                &[(1, PROMPT, "1"), (2, OUTPUT, "2"), (2, PROMPT, "3")],
                &[(NAME, "ab")],
                &[
                    (NAME, "a"),
                    (PROMPT, "1"),
                    (NAME, "b"),
                    (OUTPUT, "2"),
                    (PROMPT, "3"),
                ],
            ),
            (
                &[(0, OUTPUT, "1"), (0, PROMPT, "2")],
                &[],
                &[(OUTPUT, "1"), (PROMPT, "2")],
            ),
            // With an insertion a token with an empty value goes.
            (
                &[(2, PROMPT, "1")],
                &[(NAME, "ab"), (TEXT, ""), (OP, "+")],
                &[(NAME, "ab"), (PROMPT, "1"), (OP, "+")],
            ),
            // Characters of two, three and four bytes.
            (
                &[(2, PROMPT, "1"), (9, PROMPT, "2")],
                &[(NAME, "é中🐍"), (OP, "+")],
                &[
                    (NAME, "é"),
                    (PROMPT, "1"),
                    (NAME, "中🐍"),
                    (PROMPT, "2"),
                    (OP, "+"),
                ],
            ),
        ];
        for (insertions, root, expected) in rows {
            let inserted = insertions
                .iter()
                .map(|(index, tok, value)| (*index, owned(*tok, value)));
            let root = root.iter().map(|(tok, value)| owned(*tok, value));
            let actual = do_insertions(inserted.collect(), root.collect());
            let actual: Vec<(Tok, &str)> = actual
                .iter()
                .map(|(tok, value)| (*tok, value.as_str()))
                .collect();
            assert_eq!(actual, expected, "{insertions:?}");
        }
    }

    /// The session of the oracle case `sphinx_read-0776`: continuation lines,
    /// output, three tracebacks and an interrupt. The differential leaves
    /// tokens with an empty value out; this compares them too.
    #[test]
    fn a_session_with_a_traceback() {
        let id = "sphinx_read-0776#1";
        let mut cases = FIXTURE.token_cases.iter();
        let case = cases.find(|case| case.id == id).expect(id);
        assert_eq!(case.lexer, "pycon");
        let actual: Vec<(String, String)> = tokens(Ported::PythonConsole, &case.text, &SPHINX)
            .into_iter()
            .map(|(tok, value)| (tok.name().to_string(), value))
            .collect();
        assert_eq!(actual, case.tokens);
    }

    #[test]
    fn the_needles_never_leave_the_console_lexer() {
        let cases = FIXTURE.token_cases.iter();
        for case in cases.filter(|case| case.lexer == "pycon") {
            let tokens = tokens(Ported::PythonConsole, &case.text, &SPHINX);
            let needle = tokens
                .iter()
                .find(|(tok, _)| [Tok::OTHER_CODE, Tok::OTHER_TRACEBACK].contains(tok));
            assert_eq!(needle, None, "{}", case.id);
        }
    }
}
