//! What the C lexer does beyond its table: the port of
//! `CFamilyLexer.get_tokens_unprocessed` (`SP/pygments/lexers/c_cpp.py`).

use super::generated::{C_C11_ATOMIC_TYPES, C_C99_TYPES, C_LINUX_TYPES, C_STDLIB_TYPES};
use super::lexers::CTypes;
use super::tokens::Tok;

/// The type to emit for a token: a plain `Name` that is the name of a known
/// type becomes `Keyword.Type`, when the flag of its list is on.
pub(crate) fn retype(types: &CTypes, tok: Tok, value: &str) -> Tok {
    let known = [
        (types.stdlib, C_STDLIB_TYPES),
        (types.c99, C_C99_TYPES),
        (types.c11, C_C11_ATOMIC_TYPES),
        (types.platform, C_LINUX_TYPES),
    ];
    let is_type = |(on, names): &(bool, &[&str])| *on && names.binary_search(&value).is_ok();
    if tok == Tok::NAME && known.iter().any(is_type) {
        Tok::KEYWORD_TYPE
    } else {
        tok
    }
}

#[cfg(test)]
mod tests {
    use super::super::lexers::{tokens, LexerOptions, Ported};
    use super::*;

    const ALL: CTypes = LexerOptions::PYGMENTS.c;

    /// `on` gets the numbers 0 to 3 of the flags, in the order written here.
    fn types(on: impl Fn(u8) -> bool) -> CTypes {
        CTypes {
            stdlib: on(0),
            c99: on(1),
            platform: on(2),
            c11: on(3),
        }
    }

    /// Names of types, each with the number of its flag.
    const NAMES: [(&str, u8); 5] = [
        ("size_t", 0),
        ("ssize_t", 0),
        ("uint8_t", 1),
        ("pid_t", 2),
        ("atomic_int", 3),
    ];

    /// The tokens of a text, without white space.
    fn lexed(text: &str, c: CTypes) -> Vec<(Tok, String)> {
        let options = LexerOptions {
            c,
            ..LexerOptions::PYGMENTS
        };
        let mut tokens = tokens(Ported::C, text, &options);
        tokens.retain(|(_, value)| !value.trim().is_empty());
        tokens
    }

    fn owned(tokens: &[(Tok, &str)]) -> Vec<(Tok, String)> {
        let owned = tokens.iter().map(|(tok, value)| (*tok, value.to_string()));
        owned.collect()
    }

    /// The types are those of `CLexer` of Pygments 2.21.0.
    #[test]
    fn retype_rows() {
        for (name, own) in NAMES {
            for (types, expected) in [
                (ALL, Tok::KEYWORD_TYPE),
                (types(|flag| flag == own), Tok::KEYWORD_TYPE),
                (types(|flag| flag != own), Tok::NAME),
                (types(|_| false), Tok::NAME),
            ] {
                let context = format!("{name} {types:?}");
                assert_eq!(retype(&types, Tok::NAME, name), expected, "{context}");
                assert_eq!(lexed(name, types), owned(&[(expected, name)]), "{context}");
            }
        }
        assert_eq!(retype(&ALL, Tok::NAME, "a"), Tok::NAME);
        // Only a plain `Name` changes.
        for tok in [Tok::NAME_FUNCTION, Tok::NAME_LABEL, Tok::ERROR] {
            assert_eq!(retype(&ALL, tok, "size_t"), tok);
        }
        // The table itself has `int` as a type: no flag takes that away.
        assert_eq!(
            lexed("int", types(|_| false)),
            owned(&[(Tok::KEYWORD_TYPE, "int")])
        );
        // A function named like a type. What is around the name is lexed by
        // `using(this)`, whose names change too.
        let function = [
            (Tok::KEYWORD_TYPE, "pid_t"),
            (Tok::NAME_FUNCTION, "size_t"),
            (Tok::PUNCTUATION, "("),
            (Tok::KEYWORD_TYPE, "off_t"),
            (Tok::NAME, "a"),
            (Tok::PUNCTUATION, ")"),
            (Tok::PUNCTUATION, ";"),
        ];
        assert_eq!(lexed("pid_t size_t(off_t a);", ALL), owned(&function));
    }

    /// Pygments changes the type of a token once in every lexer around it, the
    /// engine once in all.
    #[test]
    fn retype_is_idempotent() {
        let names = NAMES.map(|(name, _)| name);
        for flags in 0..16 {
            let types = types(|flag| (flags >> flag) & 1 == 1);
            for name in names.into_iter().chain(["int", "a"]) {
                for tok in [Tok::NAME, Tok::KEYWORD_TYPE, Tok::NAME_FUNCTION] {
                    let once = retype(&types, tok, name);
                    let context = format!("{tok:?} {name} {types:?}");
                    assert_eq!(retype(&types, once, name), once, "{context}");
                }
            }
        }
    }

    /// Six lexers inside each other: in the comments of a function header a
    /// `#if 0`, in the text before it a `#`, an `include` and its file, each
    /// behind a comment. The depth has a limit, however long the text is: each
    /// of these groups ends at the first comment with the right text behind it,
    /// so none of them holds another such comment.
    #[test]
    fn using_this_nests() {
        let text = "int /* */ // */ # /* */ # include /* */ # */ <x> */ include <y> */ #if 0\n\
                    f(size_t a) {}\n";
        let expected = [
            (Tok::KEYWORD_TYPE, "int"),
            (Tok::COMMENT_MULTILINE, "/* */"),
            (Tok::OPERATOR, "/"),
            (Tok::OPERATOR, "/"),
            (Tok::OPERATOR, "*"),
            (Tok::OPERATOR, "/"),
            (Tok::COMMENT_PREPROC, "#"),
            (Tok::COMMENT_MULTILINE, "/* */"),
            (Tok::COMMENT_PREPROC, "#"),
            (Tok::COMMENT_PREPROC, "include"),
            (Tok::COMMENT_MULTILINE, "/* */"),
            (Tok::COMMENT_PREPROC, "#"),
            (Tok::COMMENT_PREPROC, " *"),
            (Tok::COMMENT_PREPROC, "/"),
            (Tok::COMMENT_PREPROCFILE, "<x>"),
            (Tok::COMMENT_SINGLE, "*/ "),
            (Tok::COMMENT_PREPROC, "include"),
            (Tok::COMMENT_PREPROCFILE, "<y>"),
            (Tok::COMMENT_SINGLE, "*/ "),
            (Tok::COMMENT_PREPROC, "#if 0"),
            (Tok::NAME_FUNCTION, "f"),
            (Tok::PUNCTUATION, "("),
            (Tok::KEYWORD_TYPE, "size_t"),
            (Tok::NAME, "a"),
            (Tok::PUNCTUATION, ")"),
            (Tok::PUNCTUATION, "{"),
            (Tok::PUNCTUATION, "}"),
        ];
        assert_eq!(lexed(text, ALL), owned(&expected));
    }
}
