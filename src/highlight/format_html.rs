//! The port of Pygments' `HtmlFormatter`
//! (`SP/pygments/formatters/html.py`) for the options Sphinx passes. Every
//! other option has its default: the class `highlight`, no class prefix, a
//! number on every line, no anchors.
#![allow(dead_code)] // 5b-T37

use std::collections::HashSet;

use super::{escape, LineNos};

/// The arguments of the formatter.
#[derive(Debug, Clone, Default)]
pub(crate) struct FormatOptions<'a> {
    /// `linenos=True` is `Table`.
    pub(crate) linenos: LineNos,
    /// The lines to emphasize, counted from 1 whatever `linenostart` is; a
    /// number without a line does nothing. `None` when the argument is
    /// absent.
    pub(crate) hl_lines: Option<&'a [i64]>,
    /// The number of the first line as the node stores it: an optional `-`,
    /// which is dropped, and any number of digits. `None` is 1.
    pub(crate) linenostart: Option<&'a str>,
    /// Only the lines: no wrapper and no numbers.
    pub(crate) nowrap: bool,
}

/// `HtmlFormatter(**options).format(tokens)`: `tokens` are (CSS class, value)
/// pairs in order.
pub(crate) fn format_tokens<'t>(
    tokens: impl IntoIterator<Item = (&'t str, &'t str)>,
    options: &FormatOptions<'_>,
) -> String {
    let mut lines = format_lines(tokens);
    let start = options.linenostart.unwrap_or("1");
    // The number goes inside the span of an emphasized line.
    if options.linenos == LineNos::Inline && !options.nowrap {
        let numbers = line_numbers(start, lines.len());
        for (line, number) in lines.iter_mut().zip(numbers) {
            *line = format!("<span class=\"linenos\">{number}</span>{line}");
        }
    }
    let emphasized: HashSet<i64> = options
        .hl_lines
        .unwrap_or_default()
        .iter()
        .copied()
        .collect();
    for (number, line) in (1..).zip(&mut lines) {
        if emphasized.contains(&number) {
            *line = format!("<span class=\"hll\">{line}</span>");
        }
    }
    let code = lines.concat();
    if options.nowrap {
        return code;
    }
    // The empty span keeps HTML parsers from dropping a leading empty line.
    let mut block = format!("<pre><span></span>{code}</pre>");
    if options.linenos == LineNos::Table {
        let numbers: Vec<String> = line_numbers(start, lines.len())
            .iter()
            .map(|number| format!("<span class=\"normal\">{number}</span>"))
            .collect();
        block = format!(
            "<table class=\"highlighttable\"><tr>\
             <td class=\"linenos\"><div class=\"linenodiv\"><pre>{}</pre></div></td>\
             <td class=\"code\"><div>{block}</div></td></tr></table>",
            numbers.join("\n")
        );
    }
    format!("<div class=\"highlight\">{block}</div>\n")
}

/// `_format_lines`: the lines of the tokens' text, each with its line feed,
/// which only `\n` ends. A span holds the text of consecutive tokens of one
/// class and ends with its line; text without a class has none.
fn format_lines<'t>(tokens: impl IntoIterator<Item = (&'t str, &'t str)>) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    // The class of the last text of `line`.
    let mut open = "";
    for (class, value) in tokens {
        for (index, part) in value.split('\n').enumerate() {
            if index > 0 {
                lines.push(end_line(&mut line, open));
            }
            if part.is_empty() {
                continue;
            }
            if line.is_empty() || class != open {
                if !line.is_empty() && !open.is_empty() {
                    line.push_str("</span>");
                }
                if !class.is_empty() {
                    line.push_str(&format!("<span class=\"{class}\">"));
                }
                open = class;
            }
            line.push_str(&escape(part));
        }
    }
    if !line.is_empty() {
        lines.push(end_line(&mut line, open));
    }
    lines
}

/// Takes `line`, whose last text has the class `open`, and ends it.
fn end_line(line: &mut String, open: &str) -> String {
    if !line.is_empty() && !open.is_empty() {
        line.push_str("</span>");
    }
    line.push('\n');
    std::mem::take(line)
}

/// The numbers of `count` lines from the absolute value of `start` on, each
/// right-aligned to the width of the last. They stay decimal text, because a
/// start may be larger than any integer type.
fn line_numbers(start: &str, count: usize) -> Vec<String> {
    let first = start.strip_prefix('-').unwrap_or(start).to_string();
    let numbers: Vec<String> = std::iter::successors(Some(first), |number| Some(successor(number)))
        .take(count)
        .collect();
    let width = numbers.last().map_or(0, String::len);
    let aligned = numbers.iter().map(|number| format!("{number:>width$}"));
    aligned.collect()
}

/// `number` plus one, in decimal digits.
fn successor(number: &str) -> String {
    let mut digits = number.trim_end_matches('9').to_string();
    let zeros = "0".repeat(number.len() - digits.len());
    let raised = digits
        .pop()
        .map_or('1', |digit| char::from(digit as u8 + 1));
    digits.push(raised);
    digits + &zeros
}

#[cfg(test)]
mod tests {
    use super::super::differential::FIXTURE;
    use super::*;

    /// `def f(a):\n    return a + 1\n\nx = f(2)\n` as `PythonLexer` gives it.
    const DEF: &[(&str, &str)] = &[
        ("k", "def"),
        ("w", " "),
        ("nf", "f"),
        ("p", "("),
        ("n", "a"),
        ("p", ")"),
        ("p", ":"),
        ("w", "\n"),
        ("", "    "),
        ("k", "return"),
        ("", " "),
        ("n", "a"),
        ("", " "),
        ("o", "+"),
        ("", " "),
        ("mi", "1"),
        ("w", "\n"),
        ("w", "\n"),
        ("n", "x"),
        ("", " "),
        ("o", "="),
        ("", " "),
        ("n", "f"),
        ("p", "("),
        ("mi", "2"),
        ("p", ")"),
        ("w", "\n"),
    ];
    /// `x = 1\n`
    const X_IS_1: &[(&str, &str)] = &[
        ("n", "x"),
        ("", " "),
        ("o", "="),
        ("", " "),
        ("mi", "1"),
        ("w", "\n"),
    ];
    /// `a\nb\n`
    const A_B: &[(&str, &str)] = &[("n", "a"), ("w", "\n"), ("n", "b"), ("w", "\n")];
    /// The empty source: a lexer adds the line end.
    const EMPTY: &[(&str, &str)] = &[("w", "\n")];

    /// The lines of `DEF` without their line ends; the third is empty.
    const L1: &str = "<span class=\"k\">def</span><span class=\"w\"> </span><span class=\"nf\">f</span><span class=\"p\">(</span><span class=\"n\">a</span><span class=\"p\">):</span>";
    const L2: &str = "    <span class=\"k\">return</span> <span class=\"n\">a</span> <span class=\"o\">+</span> <span class=\"mi\">1</span>";
    const L4: &str = "<span class=\"n\">x</span> <span class=\"o\">=</span> <span class=\"n\">f</span><span class=\"p\">(</span><span class=\"mi\">2</span><span class=\"p\">)</span>";

    const PRE: &str = "<div class=\"highlight\"><pre><span></span>";
    const PRE_END: &str = "</pre></div>\n";
    const TABLE: &str = "<div class=\"highlight\"><table class=\"highlighttable\"><tr><td class=\"linenos\"><div class=\"linenodiv\"><pre>";
    const TABLE_CODE: &str = "</pre></div></td><td class=\"code\"><div><pre><span></span>";
    const TABLE_END: &str = "</pre></div></td></tr></table></div>\n";

    fn plain() -> FormatOptions<'static> {
        FormatOptions::default()
    }

    fn numbered(linenos: LineNos, linenostart: Option<&str>) -> FormatOptions<'_> {
        FormatOptions {
            linenos,
            linenostart,
            ..FormatOptions::default()
        }
    }

    fn marked(hl_lines: &[i64]) -> FormatOptions<'_> {
        FormatOptions {
            hl_lines: Some(hl_lines),
            ..FormatOptions::default()
        }
    }

    /// `DEF` with the four numbers before its lines.
    fn inline(numbers: [&str; 4]) -> String {
        let [n1, n2, n3, n4] =
            numbers.map(|number| format!("<span class=\"linenos\">{number}</span>"));
        format!("{PRE}{n1}{L1}\n{n2}{L2}\n{n3}\n{n4}{L4}\n{PRE_END}")
    }

    // Every text is the output of Pygments 2.21.0's `HtmlFormatter`.
    #[test]
    fn line_number_rows() {
        use LineNos::{Inline, Table};

        let unnumbered = format!("{PRE}{L1}\n{L2}\n\n{L4}\n{PRE_END}");
        for (name, tokens, options, expected) in [
            ("no argument", DEF, plain(), unnumbered.clone()),
            (
                "inline",
                DEF,
                numbered(Inline, None),
                inline(["1", "2", "3", "4"]),
            ),
            (
                "inline from 98",
                DEF,
                numbered(Inline, Some("98")),
                inline([" 98", " 99", "100", "101"]),
            ),
            (
                "inline from 0",
                DEF,
                numbered(Inline, Some("0")),
                inline(["0", "1", "2", "3"]),
            ),
            (
                "inline from -3",
                DEF,
                numbered(Inline, Some("-3")),
                inline(["3", "4", "5", "6"]),
            ),
            (
                "table",
                DEF,
                numbered(Table, None),
                format!(
                    "{TABLE}<span class=\"normal\">1</span>\n<span class=\"normal\">2</span>\n\
                     <span class=\"normal\">3</span>\n<span class=\"normal\">4</span>\
                     {TABLE_CODE}{L1}\n{L2}\n\n{L4}\n{TABLE_END}"
                ),
            ),
            (
                "table from 20 nines",
                A_B,
                numbered(Table, Some("99999999999999999999")),
                format!(
                    "{TABLE}<span class=\"normal\"> 99999999999999999999</span>\n\
                     <span class=\"normal\">100000000000000000000</span>\
                     {TABLE_CODE}<span class=\"n\">a</span>\n<span class=\"n\">b</span>\n{TABLE_END}"
                ),
            ),
            (
                "lines 2 and 4",
                DEF,
                marked(&[2, 4]),
                format!(
                    "{PRE}{L1}\n<span class=\"hll\">{L2}\n</span>\n\
                     <span class=\"hll\">{L4}\n</span>{PRE_END}"
                ),
            ),
            (
                "line 1 and three that are not there",
                DEF,
                marked(&[0, -1, 9, 1]),
                format!("{PRE}<span class=\"hll\">{L1}\n</span>{L2}\n\n{L4}\n{PRE_END}"),
            ),
            ("no line", DEF, marked(&[]), unnumbered),
            (
                "inline from 9, lines 1 and 3",
                DEF,
                FormatOptions {
                    hl_lines: Some(&[1, 3]),
                    ..numbered(Inline, Some("9"))
                },
                format!(
                    "{PRE}<span class=\"hll\"><span class=\"linenos\"> 9</span>{L1}\n</span>\
                     <span class=\"linenos\">10</span>{L2}\n\
                     <span class=\"hll\"><span class=\"linenos\">11</span>\n</span>\
                     <span class=\"linenos\">12</span>{L4}\n{PRE_END}"
                ),
            ),
            (
                "nowrap",
                X_IS_1,
                FormatOptions {
                    nowrap: true,
                    ..plain()
                },
                "<span class=\"n\">x</span> <span class=\"o\">=</span> <span class=\"mi\">1</span>\n"
                    .to_string(),
            ),
            ("empty", EMPTY, plain(), format!("{PRE}\n{PRE_END}")),
            (
                "empty, inline",
                EMPTY,
                numbered(Inline, None),
                format!("{PRE}<span class=\"linenos\">1</span>\n{PRE_END}"),
            ),
            (
                "empty, table",
                EMPTY,
                numbered(Table, None),
                format!("{TABLE}<span class=\"normal\">1</span>{TABLE_CODE}\n{TABLE_END}"),
            ),
        ] {
            let html = format_tokens(tokens.iter().copied(), &options);
            assert_eq!(html, expected, "{name}");
        }
    }

    // Python's `str.splitlines` would end a line at each of the three
    // characters; Pygments does not.
    #[test]
    fn only_a_line_feed_ends_a_line() {
        let tokens = [("n", "a\u{2028}b\u{85}c\u{c}d\ne")];
        assert_eq!(
            format_tokens(tokens, &numbered(LineNos::Inline, None)),
            format!(
                "{PRE}<span class=\"linenos\">1</span>\
                 <span class=\"n\">a\u{2028}b\u{85}c\u{c}d</span>\n\
                 <span class=\"linenos\">2</span><span class=\"n\">e</span>\n{PRE_END}"
            )
        );
    }

    #[test]
    fn a_start_of_45_digits_keeps_every_digit() {
        let mut cases = FIXTURE.format_cases.iter();
        let case = cases
            .find(|case| case.id == "format:start-45-digits")
            .expect("the fixture has the case");
        let start = "123456789012345678901234567890123456789012345";
        assert_eq!(case.linenostart.as_deref(), Some(start));
        let html = format_tokens(
            [("n", "a"), ("", "\n"), ("n", "b"), ("", "\n")],
            &numbered(case.linenos, Some(start)),
        );
        assert_eq!(html, case.html);
        for number in [start, "123456789012345678901234567890123456789012346"] {
            assert!(html.contains(&format!(">{number}</span>")), "{html}");
        }
    }
}
