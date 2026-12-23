//! Escaping and cloaking of text and attribute values.
//!
//! `B` is `SP/docutils/writers/_html_base.py`, `SX`
//! `SP/sphinx/writers/html5.py`.

use crate::utils::py_isspace;

/// `encode` (`B:411-417`): the five characters of `special_characters` as
/// character references.
pub(crate) fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    push_encoded(&mut out, text);
    out
}

/// [`encode`], appended to `out`.
pub(crate) fn push_encoded(out: &mut String, text: &str) {
    push_escaped(out, text, |c| {
        Some(match c {
            '&' => "&amp;",
            '<' => "&lt;",
            '"' => "&quot;",
            '>' => "&gt;",
            '@' => "&#64;",
            _ => return None,
        })
    });
}

/// `html.escape(text, quote=False)`.
pub(crate) fn escape_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    push_escaped(&mut out, text, |c| {
        Some(match c {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            _ => return None,
        })
    });
    out
}

/// Appends `text` with each character `replacement` knows replaced.
fn push_escaped(out: &mut String, text: &str, replacement: impl Fn(char) -> Option<&'static str>) {
    let mut kept = 0;
    for (at, c) in text.char_indices() {
        if let Some(replacement) = replacement(c) {
            out.push_str(&text[kept..at]);
            out.push_str(replacement);
            kept = at + c.len_utf8();
        }
    }
    out.push_str(&text[kept..]);
}

/// `attval` (`B:387-395`): the text of an attribute value. `in_mailto` holds
/// only where `cloak_email_addresses` does.
pub(crate) fn attval(text: &str, in_mailto: bool) -> String {
    let encoded = encode(&text.replace(['\n', '\r', '\t', '\u{b}', '\u{c}'], " "));
    if in_mailto {
        encoded
            .replace("%40", "&#37;&#52;&#48;")
            .replace('.', "&#46;")
    } else {
        encoded
    }
}

/// `cloak_mailto` (`B:404-409`).
pub(crate) fn cloak_mailto(uri: &str) -> String {
    uri.replace('@', "%40")
}

/// `cloak_email` (`B:397-402`), over encoded text.
pub(crate) fn cloak_email(encoded: &str) -> String {
    encoded
        .replace("&#64;", "<span>&#64;</span>")
        .replace('.', "<span>&#46;</span>")
}

/// The branch of `visit_Text` for protected literal text (`SX:847-856`),
/// over encoded text: the tokens of `[^ \n]+| +|\n` (`B:276`), a word kept
/// from wrapping, a run of spaces wrapping at its last one only.
pub(crate) fn push_protected(out: &mut String, encoded: &str) {
    let mut rest = encoded;
    while let Some(first) = rest.chars().next() {
        let end = match first {
            '\n' => 1,
            ' ' => rest.find(|c| c != ' ').unwrap_or(rest.len()),
            _ => rest.find([' ', '\n']).unwrap_or(rest.len()),
        };
        let (token, after) = rest.split_at(end);
        rest = after;
        if !token.chars().all(py_isspace) {
            out.push_str("<span class=\"pre\">");
            out.push_str(token);
            out.push_str("</span>");
        } else if token == "\n" {
            out.push('\n');
        } else {
            for _ in 1..token.chars().count() {
                out.push_str("&#160;");
            }
            out.push(' ');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // oracle: `S5b/plan5b2/probes/p02_starttag.out`, section 2; the row of
    // `escape_code` is `html.escape(text, quote=False)`.
    #[test]
    fn encode_and_attval_rows() {
        for (text, expected) in [
            (
                "& < > \" ' @ \u{a0} \t",
                "&amp; &lt; &gt; &quot; ' &#64; \u{a0} \t",
            ),
            (
                "&amp; &#64; <a href=\"x\">",
                "&amp;amp; &amp;#64; &lt;a href=&quot;x&quot;&gt;",
            ),
            ("\u{1f}\u{7f}é—¶\u{2028}", "\u{1f}\u{7f}é—¶\u{2028}"),
        ] {
            assert_eq!(encode(text), expected);
            let mut out = "x".to_string();
            push_encoded(&mut out, text);
            assert_eq!(out, format!("x{expected}"));
        }

        for (text, in_mailto, expected) in [
            ("a\r\nb\u{b}c\u{c}d\te", false, "a  b c d e"),
            (
                "a\u{a0}b\u{2028}c\u{1c}d  e",
                false,
                "a\u{a0}b\u{2028}c\u{1c}d  e",
            ),
            ("<a&b>\"@'", false, "&lt;a&amp;b&gt;&quot;&#64;'"),
            (
                "mailto:a.b%40c.org?subject=x.y%40z",
                true,
                "mailto:a&#46;b&#37;&#52;&#48;c&#46;org?subject=x&#46;y&#37;&#52;&#48;z",
            ),
        ] {
            assert_eq!(attval(text, in_mailto), expected);
        }

        assert_eq!(
            cloak_mailto("mailto:a.b@c.org?cc=d@e.org"),
            "mailto:a.b%40c.org?cc=d%40e.org"
        );
        assert_eq!(
            cloak_email(&encode("foo.bar-baz@example.com")),
            "foo<span>&#46;</span>bar-baz<span>&#64;</span>example<span>&#46;</span>com"
        );
        assert_eq!(
            cloak_email(&encode("a&b <x.y@z>")),
            "a&amp;b &lt;x<span>&#46;</span>y<span>&#64;</span>z&gt;"
        );
        assert_eq!(
            escape_code("a <b> & \"c\" 'd' @e"),
            "a &lt;b&gt; &amp; \"c\" 'd' @e"
        );
    }

    // oracle: `S5b/plan5b2/probes/p02_starttag.out`, section 3.
    #[test]
    fn protected_text_rows() {
        let pre = |run: &str| format!("<span class=\"pre\">{run}</span>");
        let [a, b, c] = ["a", "b", "c"].map(pre);
        for (text, expected) in [
            ("a  b   c", format!("{a}&#160; {b}&#160;&#160; {c}")),
            ("multi\nline", format!("{}\n{}", pre("multi"), pre("line"))),
            ("user@example.com", pre("user&#64;example.com")),
            ("a & b", format!("{a} {} {b}", pre("&amp;"))),
            (" lead", format!(" {}", pre("lead"))),
            ("trail ", format!("{} ", pre("trail"))),
            ("  two", format!("&#160; {}", pre("two"))),
            ("a\u{a0}b", pre("a\u{a0}b")),
            ("a \u{a0} b", format!("{a}   {b}")),
            ("a \t b", format!("{a}   {b}")),
            (
                "a\u{3000}\u{3000} b",
                format!("{} {b}", pre("a\u{3000}\u{3000}")),
            ),
            ("a\u{1f} \u{1c} b", format!("{}   {b}", pre("a\u{1f}"))),
            ("x\n\ny", format!("{}\n\n{}", pre("x"), pre("y"))),
            ("", String::new()),
            (" ", " ".to_string()),
            ("\n", "\n".to_string()),
        ] {
            let mut out = String::new();
            push_protected(&mut out, &encode(text));
            assert_eq!(out, expected, "{text:?}");
        }
    }
}
