//! The types of a lexer table: the states and rules of a Pygments
//! `RegexLexer`, as `tools/gen_pygments_lexers.py` writes them to
//! `generated.rs`.
//!
//! The regex crate has no look-around, and its word boundary is not Python's.
//! A rule therefore holds more than a pattern: a test of the character before
//! the match (`pre`), a group that ends the match early (`rewind`) and further
//! searches (`guards`).

use std::sync::OnceLock;

use regex_automata::meta::Regex;

use super::tokens::Tok;

#[derive(Debug)]
pub(crate) struct LexerTable {
    /// `"python"`, `"pycon-base"`, `"pytb"` or `"c"`.
    #[allow(dead_code)] // read by the tests: the differential names a table by it
    pub(crate) name: &'static str,
    /// The first one is `root`.
    pub(crate) states: &'static [State],
    /// In the regex crate's syntax. A rule or a guard names one by its index.
    pub(crate) patterns: &'static [&'static str],
    /// How many different rules the states hold: [`Rule::unique`] is below it.
    #[allow(dead_code)] // read by the tests: the size of the generated table
    pub(crate) unique_rules: u16,
    /// `patterns`, compiled on the table's first use.
    pub(crate) compiled: OnceLock<Vec<Regex>>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct State {
    #[allow(dead_code)] // Pygments' name of the state, for a reader of the table
    pub(crate) name: &'static str,
    pub(crate) rules: &'static [Rule],
}

/// The first rule of a state that matches at a position is applied. Its
/// pattern must match there, and `pre` and every guard must hold.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rule {
    pub(crate) pattern: u16,
    /// The number of the rule in its table. Rules of several states that agree
    /// in pattern, flags, action and new state share it.
    #[allow(dead_code)] // read by the tests: the differential records the rules that matched
    pub(crate) unique: u16,
    pub(crate) pre: Pre,
    /// A group behind the rule's own ones. When it took part, the match ends
    /// at its start: it holds the character that shows the end of a word.
    pub(crate) rewind: Option<u8>,
    /// At most two.
    pub(crate) guards: &'static [Guard],
    pub(crate) action: Action,
    pub(crate) next: Next,
}

/// A test of the character before the match in the text being lexed.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Pre {
    Any,
    /// Fails at the start of the text.
    OneOf(&'static str),
    /// Passes at the start of the text.
    NoneOf(&'static str),
}

/// One more search, made when the rule's pattern has matched. The guard holds
/// when `pattern` matches at `at` and `expect` is true, or when it does not
/// match there and `expect` is false.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Guard {
    pub(crate) at: GuardAt,
    pub(crate) expect: bool,
    pub(crate) pattern: u16,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum GuardAt {
    /// The end of the match, as `rewind` leaves it.
    MatchEnd,
    /// The start of a group, which every match of the pattern has.
    GroupStart(u8),
}

/// What a match emits.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Action {
    /// `default(…)`: the rule only changes the state.
    Nothing,
    Token(Tok),
    /// `bygroups(…)`: one entry per group, from the first one.
    ByGroups(&'static [Group]),
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Group {
    /// `None` in `bygroups`.
    #[allow(dead_code)] // part of Pygments' model; the generated tables have none
    Skip,
    Token(Tok),
    /// `using(this)`: the same lexer over the group's text, from `root`; with
    /// `state=…` from that state on top of `root`.
    UsingThis(Option<u16>),
    /// `using(…)` of another lexer.
    Using(&'static LexerTable),
}

/// How a match changes the stack of states.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Next {
    Stay,
    /// Leaves at least one state.
    Pop(u8),
    /// The steps in order.
    Push(&'static [Step]),
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Step {
    State(u16),
    /// `'#pop'` among other steps.
    #[allow(dead_code)] // part of Pygments' model; the generated tables have none
    Pop,
    /// `'#push'`: the top state once more.
    PushTop,
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Instant;

    use super::super::generated::{
        C, C_C11_ATOMIC_TYPES, C_C99_TYPES, C_LINUX_TYPES, C_STDLIB_TYPES, PYCON_BASE, PYTB, PYTHON,
    };
    use super::*;

    static TABLES: [&LexerTable; 4] = [&PYTHON, &PYCON_BASE, &PYTB, &C];

    fn rules(table: &LexerTable) -> impl Iterator<Item = &'static Rule> {
        table.states.iter().flat_map(|state| state.rules)
    }

    fn compile(table: &LexerTable) -> Vec<Regex> {
        let compiled = table.patterns.iter().enumerate().map(|(index, pattern)| {
            Regex::new(pattern).unwrap_or_else(|error| {
                panic!("pattern {index} of {}: {error}: {pattern}", table.name)
            })
        });
        compiled.collect()
    }

    #[test]
    fn the_tables_have_pygments_counts() {
        let counts = TABLES.map(|table| {
            assert_eq!(table.states[0].name, "root", "{}", table.name);
            let patterns: BTreeSet<u16> = rules(table).map(|rule| rule.pattern).collect();
            let unique: BTreeSet<u16> = rules(table).map(|rule| rule.unique).collect();
            assert!(unique.into_iter().eq(0..table.unique_rules));
            (
                table.name,
                table.states.len(),
                rules(table).count(),
                patterns.len(),
                table.unique_rules,
            )
        });
        assert_eq!(
            counts,
            [
                ("python", 49, 437, 85, 94),
                ("pycon-base", 3, 11, 10, 11),
                ("pytb", 3, 15, 14, 14),
                ("c", 14, 255, 64, 72),
            ]
        );
    }

    #[test]
    fn every_generated_pattern_compiles() {
        let compiled = TABLES.map(|table| compile(table).len());
        assert_eq!(compiled.iter().sum::<usize>(), 181);
    }

    #[test]
    fn a_rule_has_at_most_two_guards_and_a_known_group() {
        for table in TABLES {
            let compiled = compile(table);
            for rule in rules(table) {
                let context = format!("rule {} of {}", rule.unique, table.name);
                // Without the whole match, which is group 0.
                let mut groups = compiled[usize::from(rule.pattern)].captures_len() - 1;
                if let Some(rewind) = rule.rewind {
                    assert_eq!(usize::from(rewind), groups, "{context}");
                    groups -= 1;
                }
                if let Action::ByGroups(actions) = rule.action {
                    assert!(actions.len() <= groups, "{context}");
                }
                assert!(rule.guards.len() <= 2, "{context}");
                for guard in rule.guards {
                    assert!(usize::from(guard.pattern) < compiled.len(), "{context}");
                    if let GuardAt::GroupStart(group) = guard.at {
                        assert!((1..=groups).contains(&usize::from(group)), "{context}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_rule_names_states_of_its_table() {
        for table in TABLES {
            for rule in rules(table) {
                let steps = match rule.next {
                    Next::Push(steps) => steps,
                    _ => &[],
                };
                let pushed = steps.iter().filter_map(|step| match step {
                    Step::State(state) => Some(*state),
                    _ => None,
                });
                let groups = match rule.action {
                    Action::ByGroups(groups) => groups,
                    _ => &[],
                };
                let used = groups.iter().filter_map(|group| match group {
                    Group::UsingThis(state) => *state,
                    _ => None,
                });
                for state in pushed.chain(used) {
                    let context = format!("rule {} of {}", rule.unique, table.name);
                    assert!(usize::from(state) < table.states.len(), "{context}");
                }
            }
        }
    }

    #[test]
    fn c_type_sets_are_sorted() {
        let sets = [
            C_STDLIB_TYPES,
            C_C99_TYPES,
            C_LINUX_TYPES,
            C_C11_ATOMIC_TYPES,
        ];
        assert_eq!(sets.map(<[&str]>::len), [20, 28, 20, 37]);
        for names in sets {
            assert!(names.windows(2).all(|pair| pair[0] < pair[1]), "{names:?}");
        }
    }

    /// What a process pays for a table's first use.
    #[test]
    #[ignore = "a measurement; run it alone with --nocapture"]
    fn compile_time_of_each_table() {
        for table in TABLES {
            let start = Instant::now();
            let patterns = compile(table).len();
            let time = start.elapsed().as_secs_f64() * 1000.0;
            println!("{}: {patterns} patterns in {time:.1} ms", table.name);
        }
    }
}
