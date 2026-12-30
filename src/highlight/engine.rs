//! The engine that runs a lexer table: the port of
//! `RegexLexer.get_tokens_unprocessed`, `bygroups` and `using`
//! (`SP/pygments/lexer.py`).
//!
//! Positions are byte offsets, where Pygments counts code points.

#![allow(dead_code)] // 5b-T37: the bridge is the first to call a lexer

use std::collections::{HashMap, HashSet};

use regex_automata::meta::Regex;
use regex_automata::util::captures::Captures;
use regex_automata::{Anchored, Input};

#[cfg(test)]
use super::differential::RuleHits;
use super::table::{Action, Group, GuardAt, LexerTable, Next, Pre, Rule, Step};
use super::tokens::Tok;

/// `RegexLexer.get_tokens_unprocessed(text, stack)`: calls `emit` with the
/// byte offset, the type and the value of every token, empty values included.
///
/// `stack` holds indices of `table.states`, the top one last; it is not empty.
/// `retype` gives the type to emit for a token, also for the tokens of
/// `using(…)` at any depth.
///
/// A text on which Pygments never ends is lexed to its end: see
/// [`EmptyMatches`].
pub(crate) fn lex<'t>(
    table: &'static LexerTable,
    text: &'t str,
    stack: &[u16],
    retype: &dyn Fn(Tok, &str) -> Tok,
    emit: &mut dyn FnMut(usize, Tok, &'t str),
) {
    let matched = &mut |_: &Rule| {};
    Run {
        retype,
        emit,
        matched,
    }
    .lex(table, text, 0, stack);
}

/// [`lex`], which adds the unique rules that matched to `hits[table.name]`.
/// The rules of another table, below `using(…)` of another lexer, are left
/// out.
#[cfg(test)]
pub(crate) fn lex_recording<'t>(
    table: &'static LexerTable,
    text: &'t str,
    stack: &[u16],
    retype: &dyn Fn(Tok, &str) -> Tok,
    emit: &mut dyn FnMut(usize, Tok, &'t str),
    hits: &mut RuleHits,
) {
    let hits = hits.entry(table.name).or_default();
    let matched = &mut |rule: &Rule| {
        hits.insert(rule.unique);
    };
    Run {
        retype,
        emit,
        matched,
    }
    .lex(table, text, 0, stack);
}

struct Run<'a, 't> {
    retype: &'a dyn Fn(Tok, &str) -> Tok,
    emit: &'a mut dyn FnMut(usize, Tok, &'t str),
    /// Gets every rule that matches, but none of another table.
    matched: &'a mut dyn FnMut(&Rule),
}

impl<'t> Run<'_, 't> {
    /// Lexes `text`, which begins at `offset` of the text of [`lex`]. Nothing
    /// outside it is seen.
    fn lex(&mut self, table: &'static LexerTable, text: &'t str, offset: usize, stack: &[u16]) {
        let regexes = table.compiled.get_or_init(|| compile(table));
        let mut stack = stack.to_vec();
        let mut empty_matches = EmptyMatches::default();
        let mut pos = 0;
        loop {
            let rules = table.states[usize::from(top(&stack))].rules;
            let found = rules.iter().enumerate().find_map(|(index, rule)| {
                let (captures, end) = match_rule(rule, regexes, text, pos)?;
                let applies = end > pos || empty_matches.add(pos, index, rule.next, &stack);
                applies.then_some((rule, captures, end))
            });

            if let Some((rule, captures, end)) = found {
                (self.matched)(rule);
                match rule.action {
                    Action::Nothing => {}
                    Action::Token(tok) => self.token(offset + pos, tok, &text[pos..end]),
                    Action::ByGroups(groups) => {
                        self.by_groups(table, text, offset, groups, &captures);
                    }
                }
                pos = end;
                change_state(&mut stack, rule.next);
                continue;
            }
            // No rule matches: a line end resets the states, any other
            // character is an error.
            let Some(character) = text[pos..].chars().next() else {
                break;
            };
            let end = pos + character.len_utf8();
            let mut tok = Tok::ERROR;
            if character == '\n' {
                stack = vec![0];
                tok = Tok::TEXT_WHITESPACE;
            }
            self.token(offset + pos, tok, &text[pos..end]);
            pos = end;
        }
    }

    /// `bygroups(…)`: a group that took no part in the match gives nothing. An
    /// empty one gives no token, but a lexer runs over it.
    ///
    /// `using(…)` recurses. That ends, because every rule with a `using(…)`
    /// group also reads characters outside that group: the tables' generator
    /// refuses any other.
    fn by_groups(
        &mut self,
        table: &'static LexerTable,
        text: &'t str,
        offset: usize,
        groups: &[Group],
        captures: &Captures,
    ) {
        for (number, group) in (1..).zip(groups) {
            let Some(span) = captures.get_group(number) else {
                continue;
            };
            let value = &text[span.range()];
            let at = offset + span.start;
            match *group {
                Group::Skip => {}
                Group::Token(tok) => {
                    if !value.is_empty() {
                        self.token(at, tok, value);
                    }
                }
                Group::UsingThis(None) => self.lex(table, value, at, &[0]),
                Group::UsingThis(Some(state)) => self.lex(table, value, at, &[0, state]),
                Group::Using(other) => {
                    let matched = &mut |_: &Rule| {};
                    Run {
                        retype: self.retype,
                        emit: &mut *self.emit,
                        matched,
                    }
                    .lex(other, value, at, &[0]);
                }
            }
        }
    }

    fn token(&mut self, at: usize, tok: Tok, value: &'t str) {
        (self.emit)(at, (self.retype)(tok, value), value);
    }
}

fn compile(table: &LexerTable) -> Vec<Regex> {
    let compiled = table
        .patterns
        .iter()
        .map(|pattern| Regex::new(pattern).expect("a table's patterns are valid"));
    compiled.collect()
}

/// A search for a match that begins at `pos`. It sees the text before `pos`,
/// which `^` needs.
fn anchored(text: &str, pos: usize) -> Input<'_> {
    Input::new(text)
        .span(pos..text.len())
        .anchored(Anchored::Yes)
}

/// The groups and the end of the rule's match at `pos`.
fn match_rule(rule: &Rule, regexes: &[Regex], text: &str, pos: usize) -> Option<(Captures, usize)> {
    let before = || text[..pos].chars().next_back();
    let pre = match rule.pre {
        Pre::Any => true,
        Pre::OneOf(set) => before().is_some_and(|character| set.contains(character)),
        Pre::NoneOf(set) => !before().is_some_and(|character| set.contains(character)),
    };
    if !pre {
        return None;
    }
    let regex = &regexes[usize::from(rule.pattern)];
    // Most rules do not match, and this search allocates nothing.
    if !regex.is_match(anchored(text, pos)) {
        return None;
    }
    let mut captures = regex.create_captures();
    regex.search_captures(&anchored(text, pos), &mut captures);
    let mut end = captures.get_match()?.end();
    let group = |number: u8| captures.get_group(usize::from(number));
    if let Some(rewind) = rule.rewind.and_then(group) {
        end = rewind.start;
    }
    let guards_hold = rule.guards.iter().all(|guard| {
        let start = match guard.at {
            GuardAt::MatchEnd => end,
            GuardAt::GroupStart(number) => {
                let span = group(number).expect("a guard's group is in every match");
                span.start
            }
        };
        regexes[usize::from(guard.pattern)].is_match(anchored(text, start)) == guard.expect
    });
    guards_hold.then_some((captures, end))
}

fn top(stack: &[u16]) -> u16 {
    *stack.last().expect("the stack keeps one state")
}

/// The change of the stack after a match. The last state is never removed.
fn change_state(stack: &mut Vec<u16>, next: Next) {
    match next {
        Next::Stay => {}
        Next::Pop(count) => pop(stack, usize::from(count)),
        Next::Push(steps) => {
            for step in steps {
                match *step {
                    Step::State(state) => stack.push(state),
                    Step::Pop => pop(stack, 1),
                    Step::PushTop => stack.push(top(stack)),
                }
            }
        }
    }
}

fn pop(stack: &mut Vec<u16>, count: usize) {
    stack.truncate(stack.len().saturating_sub(count).max(1));
}

/// The matches at one position that read no character, so that a loop of them
/// ends.
///
/// What a lexer does next depends on its position and its stack alone. When a
/// rule matches without reading a character, on a stack on which it already
/// did so at that position, the same matches follow again without end. Pygments
/// has no guard against that: its traceback lexer never ends on the line
/// `  File "a", line 1?`. Here, on purpose, such a rule does not match again,
/// and the next rule of the state is tried: a build has to end. A text on which
/// Pygments ends has no such match, so its tokens are the same.
///
/// The guard is for a loop that comes back to a stack. It does not end one in
/// which the stack grows for ever; the tables' generator refuses such rules.
///
/// A stack has a number here, equal for equal stacks and for no others, so
/// that no match copies the stack. The stack of the first match and the parts
/// of it that begin at its bottom are numbered by their height, every other
/// stack by the next number above.
#[derive(Default)]
struct EmptyMatches {
    /// The position of the matches in `seen`.
    pos: usize,
    /// How many states, from the bottom of the stack, have been there since
    /// the first of these matches.
    untouched: usize,
    /// The stack's number, by the number of the stack below its top state and
    /// that state. A stack that is untouched is not in it.
    numbers: HashMap<(usize, u16), usize>,
    /// The highest number given so far.
    last: usize,
    /// The number of a stack, and the index of a rule in the top state that
    /// matched on it.
    seen: HashSet<(usize, usize)>,
}

impl EmptyMatches {
    /// Adds the match of a rule that ends at `pos`, where it began. `false`
    /// when it is there already: the rule must not be applied.
    fn add(&mut self, pos: usize, index: usize, next: Next, stack: &[u16]) -> bool {
        if self.pos != pos || self.seen.is_empty() {
            *self = EmptyMatches {
                pos,
                untouched: stack.len(),
                last: stack.len(),
                ..EmptyMatches::default()
            };
        }
        let mut number = self.untouched;
        for state in &stack[self.untouched..] {
            number = *self.numbers.entry((number, *state)).or_insert_with(|| {
                self.last += 1;
                self.last
            });
        }
        if !self.seen.insert((number, index)) {
            return false;
        }
        // The states that this match may remove, with the numbers they have.
        let removed = match next {
            Next::Stay => 0,
            Next::Pop(count) => usize::from(count),
            Next::Push(steps) => {
                let pops = steps.iter().filter(|step| matches!(step, Step::Pop));
                pops.count()
            }
        };
        let untouched = self.untouched.min(stack.len().saturating_sub(removed));
        for (height, state) in (untouched..).zip(&stack[untouched..self.untouched]) {
            self.numbers.insert((height, *state), height + 1);
        }
        self.untouched = untouched;
        true
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::OnceLock;

    use super::super::table::{Guard, State};
    use super::*;

    type Tokens<'t> = Vec<(usize, Tok, &'t str)>;

    /// A table of the given patterns and states. Each rule has a pattern of
    /// its own, whose index is its number.
    macro_rules! table {
        ($name:literal, $patterns:expr, $($state:literal: [$($rule:expr),+ $(,)?]),+ $(,)?) => {
            LexerTable {
                name: $name,
                states: &[$(State { name: $state, rules: &[$($rule),+] }),+],
                patterns: &$patterns,
                unique_rules: 0, // the engine does not read it
                compiled: OnceLock::new(),
            }
        };
    }

    /// `default(…)` without a new state, for the fields of the other rules.
    const fn nothing(pattern: u16) -> Rule {
        Rule {
            pattern,
            unique: pattern,
            pre: Pre::Any,
            rewind: None,
            guards: &[],
            action: Action::Nothing,
            next: Next::Stay,
        }
    }

    const fn token(pattern: u16, tok: Tok) -> Rule {
        Rule {
            action: Action::Token(tok),
            ..nothing(pattern)
        }
    }

    fn unchanged(tok: Tok, _: &str) -> Tok {
        tok
    }

    fn tokens<'t>(table: &'static LexerTable, text: &'t str) -> Tokens<'t> {
        let mut tokens = Vec::new();
        lex(table, text, &[0], &unchanged, &mut |at, tok, value| {
            tokens.push((at, tok, value));
        });
        tokens
    }

    #[test]
    fn the_first_matching_rule_wins_and_an_empty_match_emits() {
        static TABLE: LexerTable = table!("t", ["a", "ab", "", "b"],
            "root": [
                token(0, Tok::NAME),
                token(1, Tok::KEYWORD),
                Rule { next: Next::Push(&[Step::State(1)]), ..token(2, Tok::TEXT) },
            ],
            "b": [Rule { next: Next::Pop(1), ..token(3, Tok::LITERAL_NUMBER) }],
        );
        // The empty rule matches at the end of the text too.
        assert_eq!(
            tokens(&TABLE, "ab"),
            [
                (0, Tok::NAME, "a"),
                (1, Tok::TEXT, ""),
                (1, Tok::LITERAL_NUMBER, "b"),
                (2, Tok::TEXT, ""),
            ]
        );
    }

    #[test]
    fn pre_tests_the_character_before_pos() {
        static TABLE: LexerTable = table!("t", ["b", "[ab]", r"\.", " ", r"\n", r"\\"],
            "root": [
                Rule { pre: Pre::NoneOf("."), ..token(0, Tok::NAME_BUILTIN) },
                token(1, Tok::NAME),
                token(2, Tok::OPERATOR),
                token(3, Tok::TEXT),
                Rule { pre: Pre::OneOf("\\"), ..token(4, Tok::COMMENT_PREPROC) },
                token(5, Tok::PUNCTUATION),
            ],
        );
        assert_eq!(
            tokens(&TABLE, "a.b b"),
            [
                (0, Tok::NAME, "a"),
                (1, Tok::OPERATOR, "."),
                (2, Tok::NAME, "b"),
                (3, Tok::TEXT, " "),
                (4, Tok::NAME_BUILTIN, "b"),
            ]
        );
        assert_eq!(tokens(&TABLE, "b"), [(0, Tok::NAME_BUILTIN, "b")]);
        assert_eq!(
            tokens(&TABLE, "\n\\\n"),
            [
                (0, Tok::TEXT_WHITESPACE, "\n"),
                (1, Tok::PUNCTUATION, "\\"),
                (2, Tok::COMMENT_PREPROC, "\n"),
            ]
        );
    }

    #[test]
    fn rewind_ends_the_match_at_the_group() {
        // `(?:yield from|yield)\b`
        static TABLE: LexerTable = table!("t",
            [r"(?:yield from|yield)(?:([^a-z])|\z)", "[a-z]+", " "],
            "root": [
                Rule { rewind: Some(1), ..token(0, Tok::KEYWORD) },
                token(1, Tok::NAME),
                token(2, Tok::TEXT),
            ],
        );
        assert_eq!(
            tokens(&TABLE, "yield fromx"),
            [
                (0, Tok::KEYWORD, "yield"),
                (5, Tok::TEXT, " "),
                (6, Tok::NAME, "fromx"),
            ]
        );
        assert_eq!(
            tokens(&TABLE, "yield from"),
            [(0, Tok::KEYWORD, "yield from")]
        );
    }

    #[test]
    fn guards_hold_or_the_next_rule_is_tried() {
        // `\[\[(?=[^\[\]]*\]\])`, `^( *)(?!default)([a-z]+)(:)` and
        // `(match|case)\b(?! *=)`, whose guard begins where `rewind` ends the
        // match.
        static TABLE: LexerTable = table!("t",
            [
                r"\[\[",
                r"[\[\]]",
                "(?m:^)( *)([a-z]+)(:)",
                r"(match|case)(?:([^a-z])|\z)",
                "[a-z]+",
                "[ :=]",
                r"[^\[\]]*\]\]",
                "default",
                " *=",
            ],
            "root": [
                Rule {
                    guards: &[Guard { at: GuardAt::MatchEnd, expect: true, pattern: 6 }],
                    ..token(0, Tok::PUNCTUATION)
                },
                token(1, Tok::OPERATOR),
                Rule {
                    guards: &[Guard { at: GuardAt::GroupStart(2), expect: false, pattern: 7 }],
                    action: Action::ByGroups(&[
                        Group::Token(Tok::TEXT),
                        Group::Token(Tok::NAME_LABEL),
                        Group::Token(Tok::PUNCTUATION),
                    ]),
                    ..nothing(2)
                },
                Rule {
                    rewind: Some(2),
                    guards: &[Guard { at: GuardAt::MatchEnd, expect: false, pattern: 8 }],
                    ..token(3, Tok::KEYWORD)
                },
                token(4, Tok::NAME),
                token(5, Tok::TEXT),
            ],
        );
        let first = |text| tokens(&TABLE, text)[0];
        assert_eq!(first("[[a]]"), (0, Tok::PUNCTUATION, "[["));
        assert_eq!(first("[[a]"), (0, Tok::OPERATOR, "["));
        assert_eq!(first("match x"), (0, Tok::KEYWORD, "match"));
        assert_eq!(first("match ="), (0, Tok::NAME, "match"));
        assert_eq!(first("match="), (0, Tok::NAME, "match"));
        assert_eq!(
            tokens(&TABLE, " x:"),
            [
                (0, Tok::TEXT, " "),
                (1, Tok::NAME_LABEL, "x"),
                (2, Tok::PUNCTUATION, ":"),
            ]
        );
        assert_eq!(
            tokens(&TABLE, " default:"),
            [
                (0, Tok::TEXT, " "),
                (1, Tok::NAME, "default"),
                (8, Tok::TEXT, ":"),
            ]
        );
    }

    #[test]
    fn bygroups_skips_empty_groups_and_using_lexes_a_text_of_its_own() {
        static TABLE: LexerTable = table!("t",
            [
                "(a)?(b)([0-9]*)(-)",
                "(<)([^>]*)(>)",
                r"(\{)([^}]*)(\})",
                "(?m:^)a",
                "y(?m:$)",
                "[axy]",
                "x",
                "",
            ],
            "root": [
                Rule {
                    action: Action::ByGroups(&[
                        Group::Token(Tok::NAME),
                        Group::Token(Tok::KEYWORD),
                        Group::Token(Tok::LITERAL_NUMBER),
                        Group::Skip,
                    ]),
                    ..nothing(0)
                },
                Rule {
                    action: Action::ByGroups(&[
                        Group::Token(Tok::PUNCTUATION),
                        Group::UsingThis(None),
                        Group::Token(Tok::PUNCTUATION),
                    ]),
                    ..nothing(1)
                },
                Rule {
                    action: Action::ByGroups(&[
                        Group::Token(Tok::PUNCTUATION),
                        Group::UsingThis(Some(1)),
                        Group::Token(Tok::PUNCTUATION),
                    ]),
                    ..nothing(2)
                },
                token(3, Tok::NAME_BUILTIN),
                token(4, Tok::NAME_CLASS),
                token(5, Tok::NAME),
            ],
            "inner": [
                token(6, Tok::KEYWORD),
                Rule { next: Next::Pop(1), ..token(7, Tok::TEXT) },
            ],
        );
        // The first group took no part, the third is empty.
        assert_eq!(tokens(&TABLE, "b-"), [(0, Tok::KEYWORD, "b")]);
        assert_eq!(
            tokens(&TABLE, "ab12-"),
            [
                (0, Tok::NAME, "a"),
                (1, Tok::KEYWORD, "b"),
                (2, Tok::LITERAL_NUMBER, "12"),
            ]
        );
        // `^` and `$` see the ends of the inner text, and no more than those.
        assert_eq!(
            tokens(&TABLE, "<xay>"),
            [
                (0, Tok::PUNCTUATION, "<"),
                (1, Tok::NAME, "x"),
                (2, Tok::NAME, "a"),
                (3, Tok::NAME_CLASS, "y"),
                (4, Tok::PUNCTUATION, ">"),
            ]
        );
        assert_eq!(
            tokens(&TABLE, "<axa>"),
            [
                (0, Tok::PUNCTUATION, "<"),
                (1, Tok::NAME_BUILTIN, "a"),
                (2, Tok::NAME, "x"),
                (3, Tok::NAME, "a"),
                (4, Tok::PUNCTUATION, ">"),
            ]
        );
        // The named state is on top of `root`; an empty group is lexed too.
        assert_eq!(
            tokens(&TABLE, "{xa}"),
            [
                (0, Tok::PUNCTUATION, "{"),
                (1, Tok::KEYWORD, "x"),
                (2, Tok::TEXT, ""),
                (2, Tok::NAME, "a"),
                (3, Tok::PUNCTUATION, "}"),
            ]
        );
        assert_eq!(
            tokens(&TABLE, "{}"),
            [
                (0, Tok::PUNCTUATION, "{"),
                (1, Tok::TEXT, ""),
                (1, Tok::PUNCTUATION, "}"),
            ]
        );
        assert_eq!(
            tokens(&TABLE, "<{xa}>"),
            [
                (0, Tok::PUNCTUATION, "<"),
                (1, Tok::PUNCTUATION, "{"),
                (2, Tok::KEYWORD, "x"),
                (3, Tok::TEXT, ""),
                (3, Tok::NAME, "a"),
                (4, Tok::PUNCTUATION, "}"),
                (5, Tok::PUNCTUATION, ">"),
            ]
        );
        assert_eq!(
            tokens(&TABLE, "{<a>}"),
            [
                (0, Tok::PUNCTUATION, "{"),
                (1, Tok::TEXT, ""),
                (1, Tok::PUNCTUATION, "<"),
                (2, Tok::NAME_BUILTIN, "a"),
                (3, Tok::PUNCTUATION, ">"),
                (4, Tok::PUNCTUATION, "}"),
            ]
        );
    }

    #[test]
    fn using_lexes_with_the_rules_of_another_table() {
        static INNER: LexerTable = table!("inner", ["(?m:^)a", "[ab]", "b"],
            "root": [
                Rule { next: Next::Push(&[Step::State(1)]), ..token(0, Tok::KEYWORD) },
                token(1, Tok::NAME),
            ],
            "s": [token(2, Tok::LITERAL_NUMBER)],
        );
        static OUTER: LexerTable = table!("outer", ["a", "b", "(<)([^>]*)(>)"],
            "root": [
                Rule { next: Next::Push(&[Step::State(1)]), ..token(0, Tok::NAME) },
                token(1, Tok::OPERATOR),
            ],
            "s": [Rule {
                action: Action::ByGroups(&[
                    Group::Token(Tok::PUNCTUATION),
                    Group::Using(&INNER),
                    Group::Token(Tok::PUNCTUATION),
                ]),
                ..nothing(2)
            }],
        );
        // The inner lexer starts in its own `root`, not in the state 1.
        let expected = [
            (0, Tok::NAME, "a"),
            (1, Tok::PUNCTUATION, "<"),
            (2, Tok::KEYWORD, "a"),
            (3, Tok::LITERAL_NUMBER, "b"),
            (4, Tok::ERROR, "a"),
            (5, Tok::LITERAL_NUMBER, "b"),
            (6, Tok::PUNCTUATION, ">"),
        ];
        assert_eq!(tokens(&OUTER, "a<abab>"), expected);
    }

    #[test]
    fn transitions_follow_pygments() {
        for (before, next, after) in [
            (&[0][..], Next::Push(&[Step::State(1)]), &[0, 1][..]),
            (&[0], Next::Push(&[Step::Pop, Step::State(1)]), &[0, 1]),
            (&[0, 1], Next::Push(&[Step::Pop, Step::State(2)]), &[0, 2]),
            (&[0, 1], Next::Push(&[Step::PushTop]), &[0, 1, 1]),
            (&[0], Next::Pop(1), &[0]),
            (&[0, 1, 2], Next::Pop(1), &[0, 1]),
            (&[0, 1, 2], Next::Pop(5), &[0]),
            (&[0, 1], Next::Stay, &[0, 1]),
        ] {
            let mut stack = before.to_vec();
            change_state(&mut stack, next);
            assert_eq!(stack, after, "{before:?} {next:?}");
        }
    }

    #[test]
    fn a_newline_without_a_rule_resets_the_stack() {
        static TABLE: LexerTable = table!("t", ["a", "b", "b"],
            "root": [
                Rule { next: Next::Push(&[Step::State(1)]), ..token(0, Tok::NAME) },
                token(1, Tok::NAME),
            ],
            "s": [token(2, Tok::KEYWORD)],
        );
        assert_eq!(
            tokens(&TABLE, "ab\nb"),
            [
                (0, Tok::NAME, "a"),
                (1, Tok::KEYWORD, "b"),
                (2, Tok::TEXT_WHITESPACE, "\n"),
                (3, Tok::NAME, "b"),
            ]
        );
    }

    #[test]
    fn the_error_fallback_advances_one_code_point() {
        static TABLE: LexerTable = table!("t", ["~"], "root": [token(0, Tok::NAME)]);
        assert_eq!(
            tokens(&TABLE, "\u{1f600}é$"),
            [
                (0, Tok::ERROR, "\u{1f600}"),
                (4, Tok::ERROR, "é"),
                (6, Tok::ERROR, "$"),
            ]
        );
    }

    #[test]
    fn a_stack_of_100000_states_does_not_overflow() {
        static TABLE: LexerTable = table!("t", [r"\("],
            "root": [Rule { next: Next::Push(&[Step::PushTop]), ..token(0, Tok::PUNCTUATION) }],
        );
        let text = "(".repeat(100_000);
        let tokens = tokens(&TABLE, &text);
        assert_eq!(tokens.len(), 100_000);
        assert_eq!(tokens[99_999], (99_999, Tok::PUNCTUATION, "("));
    }

    /// All the states go at one position, each by a match that reads nothing.
    #[test]
    fn a_stack_of_100000_states_goes_at_one_position() {
        static TABLE: LexerTable = table!("t", [r"\(", "x", ""],
            "root": [
                Rule { next: Next::Push(&[Step::State(1)]), ..token(0, Tok::PUNCTUATION) },
                token(1, Tok::NAME),
            ],
            "nested": [
                Rule { next: Next::Push(&[Step::PushTop]), ..token(0, Tok::PUNCTUATION) },
                Rule { next: Next::Pop(1), ..token(2, Tok::COMMENT) },
            ],
        );
        const N: usize = 100_000;
        let text = "(".repeat(N) + "x";
        let tokens = tokens(&TABLE, &text);
        assert_eq!(tokens.len(), 2 * N + 1);
        assert_eq!(tokens[2 * N - 1], (N, Tok::COMMENT, ""));
        assert_eq!(tokens[2 * N], (N, Tok::NAME, "x"));
    }

    #[test]
    fn retype_reaches_nested_tokens() {
        static INNER: LexerTable = table!("inner", ["a"], "root": [token(0, Tok::NAME)]);
        static TABLE: LexerTable = table!("t", ["(<)([^>]*)(>)", r"(\{)([^}]*)(\})", "[ab]"],
            "root": [
                Rule {
                    action: Action::ByGroups(&[
                        Group::Token(Tok::PUNCTUATION),
                        Group::UsingThis(None),
                        Group::Token(Tok::PUNCTUATION),
                    ]),
                    ..nothing(0)
                },
                Rule {
                    action: Action::ByGroups(&[Group::Skip, Group::Using(&INNER)]),
                    ..nothing(1)
                },
                token(2, Tok::NAME),
            ],
        );
        let retype = |tok: Tok, value: &str| match (tok, value) {
            (Tok::NAME, "a") => Tok::KEYWORD_TYPE,
            (Tok::ERROR, "$") => Tok::OTHER,
            _ => tok,
        };
        let mut tokens = Vec::new();
        lex(&TABLE, "a<ab>{a$}$", &[0], &retype, &mut |_, tok, value| {
            tokens.push((tok, value));
        });
        assert_eq!(
            tokens,
            [
                (Tok::KEYWORD_TYPE, "a"),
                (Tok::PUNCTUATION, "<"),
                (Tok::KEYWORD_TYPE, "a"),
                (Tok::NAME, "b"),
                (Tok::PUNCTUATION, ">"),
                (Tok::KEYWORD_TYPE, "a"),
                (Tok::OTHER, "$"),
                (Tok::OTHER, "$"),
            ]
        );
    }

    /// Reads `File 1` as a number and gives up on `File x`: the look-ahead of
    /// `root` matches again and again, and Pygments never ends.
    static LOOK_AHEAD: LexerTable = table!("look-ahead",
        ["", r"[^\n]*\n", r"File [0-9]+\n", "", "File"],
        "root": [
            Rule {
                guards: &[Guard { at: GuardAt::MatchEnd, expect: true, pattern: 4 }],
                next: Next::Push(&[Step::State(1)]),
                ..token(0, Tok::GENERIC_TRACEBACK)
            },
            token(1, Tok::OTHER),
        ],
        "file": [
            token(2, Tok::LITERAL_NUMBER),
            Rule { next: Next::Pop(1), ..nothing(3) },
        ],
    );

    #[test]
    fn a_loop_that_reads_nothing_goes_on_with_the_next_rule() {
        static TABLE: LexerTable = table!("t",
            ["(<)([^>]*)(>)", r"(\{)([^}]*)(\})", "[a-z]", "", "x", "", "x", "x"],
            "root": [
                Rule {
                    action: Action::ByGroups(&[
                        Group::Token(Tok::PUNCTUATION),
                        Group::Using(&LOOK_AHEAD),
                        Group::Token(Tok::PUNCTUATION),
                    ]),
                    ..nothing(0)
                },
                Rule {
                    action: Action::ByGroups(&[
                        Group::Token(Tok::PUNCTUATION),
                        Group::UsingThis(Some(1)),
                        Group::Token(Tok::PUNCTUATION),
                    ]),
                    ..nothing(1)
                },
                token(2, Tok::NAME),
            ],
            // Before an `x`, each of the two states replaces the other.
            "a": [
                Rule {
                    guards: &[Guard { at: GuardAt::MatchEnd, expect: true, pattern: 7 }],
                    next: Next::Push(&[Step::Pop, Step::State(2)]),
                    ..token(3, Tok::TEXT)
                },
                token(4, Tok::KEYWORD),
            ],
            "b": [
                Rule {
                    guards: &[Guard { at: GuardAt::MatchEnd, expect: true, pattern: 7 }],
                    next: Next::Push(&[Step::Pop, Step::State(1)]),
                    ..token(5, Tok::GENERIC)
                },
                token(6, Tok::ERROR),
            ],
        );
        assert_eq!(
            tokens(&LOOK_AHEAD, "File 1\n"),
            [
                (0, Tok::GENERIC_TRACEBACK, ""),
                (0, Tok::LITERAL_NUMBER, "File 1\n"),
            ]
        );
        assert_eq!(
            tokens(&LOOK_AHEAD, "File x\nFile y\n"),
            [
                (0, Tok::GENERIC_TRACEBACK, ""),
                (0, Tok::OTHER, "File x\n"),
                (7, Tok::GENERIC_TRACEBACK, ""),
                (7, Tok::OTHER, "File y\n"),
            ]
        );
        assert_eq!(
            tokens(&TABLE, "<File x\n>a"),
            [
                (0, Tok::PUNCTUATION, "<"),
                (1, Tok::GENERIC_TRACEBACK, ""),
                (1, Tok::OTHER, "File x\n"),
                (8, Tok::PUNCTUATION, ">"),
                (9, Tok::NAME, "a"),
            ]
        );
        assert_eq!(
            tokens(&TABLE, "{x}a"),
            [
                (0, Tok::PUNCTUATION, "{"),
                (1, Tok::TEXT, ""),
                (1, Tok::GENERIC, ""),
                (1, Tok::KEYWORD, "x"),
                (2, Tok::PUNCTUATION, "}"),
                (3, Tok::NAME, "a"),
            ]
        );
    }

    #[test]
    fn the_rule_after_a_loop_may_read_nothing_too() {
        static TABLE: LexerTable = table!("t", ["", "", "", r"[^\n]*\n", "F"],
            "root": [
                Rule {
                    guards: &[Guard { at: GuardAt::MatchEnd, expect: true, pattern: 4 }],
                    next: Next::Push(&[Step::State(1)]),
                    ..token(0, Tok::GENERIC_TRACEBACK)
                },
                Rule { next: Next::Push(&[Step::State(2)]), ..token(1, Tok::TEXT) },
            ],
            "file": [Rule { next: Next::Pop(1), ..nothing(2) }],
            "line": [Rule { next: Next::Pop(1), ..token(3, Tok::OTHER) }],
        );
        assert_eq!(
            tokens(&TABLE, "Fx\n"),
            [
                (0, Tok::GENERIC_TRACEBACK, ""),
                (0, Tok::TEXT, ""),
                (0, Tok::OTHER, "Fx\n"),
                (3, Tok::TEXT, ""),
            ]
        );
    }

    /// Pygments ends on these texts, so nothing may be left out.
    #[test]
    fn a_rule_matches_on_several_stacks_at_one_position() {
        static TABLE: LexerTable = table!("t",
            [r"\(", "x", "", r"\(", "", "", "", "y", "y"],
            "root": [
                Rule { next: Next::Push(&[Step::State(1)]), ..token(0, Tok::PUNCTUATION) },
                token(1, Tok::NAME),
                Rule {
                    guards: &[Guard { at: GuardAt::MatchEnd, expect: true, pattern: 8 }],
                    next: Next::Push(&[Step::State(3), Step::State(2)]),
                    ..token(2, Tok::TEXT)
                },
            ],
            "nested": [
                Rule { next: Next::Push(&[Step::PushTop]), ..token(3, Tok::PUNCTUATION) },
                Rule { next: Next::Pop(1), ..token(4, Tok::COMMENT) },
            ],
            "both": [Rule { next: Next::Pop(1), ..token(5, Tok::GENERIC) }],
            "one": [Rule {
                next: Next::Push(&[Step::Pop, Step::State(4), Step::State(2)]),
                ..token(6, Tok::OPERATOR)
            }],
            "two": [Rule { next: Next::Pop(1), ..token(7, Tok::KEYWORD) }],
        );
        // The same state on stacks of three depths.
        assert_eq!(
            tokens(&TABLE, "(((x"),
            [
                (0, Tok::PUNCTUATION, "("),
                (1, Tok::PUNCTUATION, "("),
                (2, Tok::PUNCTUATION, "("),
                (3, Tok::COMMENT, ""),
                (3, Tok::COMMENT, ""),
                (3, Tok::COMMENT, ""),
                (3, Tok::NAME, "x"),
            ]
        );
        // `both` on `one` and then on `two`: the depth is the same.
        assert_eq!(
            tokens(&TABLE, "y"),
            [
                (0, Tok::TEXT, ""),
                (0, Tok::GENERIC, ""),
                (0, Tok::OPERATOR, ""),
                (0, Tok::GENERIC, ""),
                (0, Tok::KEYWORD, "y"),
            ]
        );
    }

    /// A rule matches on the states 0, 1, 2, 3 and, when all but the first
    /// have been removed, on 0, 3. Pygments ends here too.
    #[test]
    fn a_rule_matches_again_when_the_states_below_it_have_changed() {
        static TABLE: LexerTable = table!("t", [r"\(", "x", "", "", ""],
            "root": [
                Rule {
                    next: Next::Push(&[Step::State(1), Step::State(2), Step::State(3)]),
                    ..token(0, Tok::PUNCTUATION)
                },
                token(1, Tok::NAME),
            ],
            "one": [Rule {
                next: Next::Push(&[Step::Pop, Step::State(3)]),
                ..token(2, Tok::OPERATOR)
            }],
            "two": [Rule { next: Next::Pop(1), ..token(3, Tok::GENERIC) }],
            "three": [Rule { next: Next::Pop(1), ..token(4, Tok::COMMENT) }],
        );
        assert_eq!(
            tokens(&TABLE, "(x"),
            [
                (0, Tok::PUNCTUATION, "("),
                (1, Tok::COMMENT, ""),
                (1, Tok::GENERIC, ""),
                (1, Tok::OPERATOR, ""),
                (1, Tok::COMMENT, ""),
                (1, Tok::NAME, "x"),
            ]
        );
    }

    #[test]
    fn recording_leaves_out_the_rules_of_another_table() {
        static INNER: LexerTable = table!("inner", ["a"],
            "root": [Rule { unique: 9, ..token(0, Tok::NAME) }],
        );
        static OUTER: LexerTable = table!("outer",
            ["(<)([^>]*)(>)", r"(\{)([^}]*)(\})", "a", "b", "c"],
            "root": [
                Rule {
                    action: Action::ByGroups(&[Group::Skip, Group::Using(&INNER)]),
                    ..nothing(0)
                },
                Rule {
                    action: Action::ByGroups(&[Group::Skip, Group::UsingThis(None)]),
                    ..nothing(1)
                },
                token(2, Tok::NAME),
                token(3, Tok::NAME),
                token(4, Tok::NAME),
            ],
        );
        let mut hits = RuleHits::new();
        let mut values = Vec::new();
        let mut emit = |_: usize, _: Tok, value| values.push(value);
        lex_recording(&OUTER, "<a>{b}", &[0], &unchanged, &mut emit, &mut hits);
        assert_eq!(hits, RuleHits::from([("outer", BTreeSet::from([0, 1, 3]))]));
        // The numbers are added to those of an earlier text.
        lex_recording(&OUTER, "c", &[0], &unchanged, &mut emit, &mut hits);
        assert_eq!(hits["outer"], BTreeSet::from([0, 1, 3, 4]));
        assert_eq!(values, ["a", "b", "c"]);
    }
}
