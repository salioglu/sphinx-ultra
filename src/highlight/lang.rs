//! Sphinx's `PygmentsBridge.highlight_block` (`SP/sphinx/highlighting.py`): the
//! lexer of a language name, its options, the retry after an error token, and
//! the two warnings.
//!
//! What the port does not do as Pygments does, it says in a notice: a lexer it
//! does not have, a guessed one, and an option it does not apply.

use super::format_html::{format_tokens, FormatOptions};
use super::lexers::{tokens, LexerOptions, Ported};
use super::preprocess::preprocess;
use super::tokens::Tok;
use super::{HighlightRequest, HighlightWarning, Highlighted};
use crate::html::pytext::{py_repr, PyLiteral};
use crate::pyformat;
use crate::rst::pygments_aliases::LEXER_ALIASES;
use crate::utils::{py_repr_str, py_split};

/// The lexer `get_lexer` builds for a language name and a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    /// A lexer of the port. `keeps_newlines`: Sphinx takes it from its own
    /// table, whose lexers have `stripnl=False`, not from Pygments by its name.
    Ported { lexer: Ported, keeps_newlines: bool },
    /// A name, in lower case, of a Pygments lexer that the port does not have.
    Unported(&'static str),
    /// `guess`: the lexer whose `analyse_text` likes the source best.
    Guess,
    /// No lexer has the name: Sphinx warns and takes the one of `none`.
    Unknown,
}

/// The names of Sphinx's own are case sensitive, those of Pygments are not.
pub(crate) fn choose(language: &str, source: &str) -> Choice {
    let lexer = match language {
        "default" | "python" | "py" | "python3" | "py3" => {
            if source.starts_with(">>>") {
                Ported::PythonConsole
            } else {
                Ported::Python
            }
        }
        "pycon" | "pycon3" => Ported::PythonConsole,
        "none" => Ported::Text,
        "c" => Ported::C,
        "guess" => return Choice::Guess,
        _ => return choose_by_alias(language),
    };
    Choice::Ported {
        lexer,
        keeps_newlines: true,
    }
}

/// `pygments.lexers.get_lexer_by_name`.
fn choose_by_alias(name: &str) -> Choice {
    let Ok(index) = LEXER_ALIASES.binary_search(&name.to_lowercase().as_str()) else {
        return Choice::Unknown;
    };
    let alias = LEXER_ALIASES[index];
    let lexer = match alias {
        "text" => Ported::Text,
        "python" | "py" | "sage" | "python3" | "py3" | "bazel" | "starlark" | "pyi" => {
            Ported::Python
        }
        "pycon" | "python-console" => Ported::PythonConsole,
        "pytb" | "py3tb" => Ported::PythonTraceback,
        "c" => Ported::C,
        _ => return Choice::Unported(alias),
    };
    Choice::Ported {
        lexer,
        keeps_newlines: false,
    }
}

/// An exception out of Pygments that ends Sphinx's build, with its message:
///
/// - an option of `highlight_options` that Pygments refuses:
///   `pygments.util.OptionError`, `pygments.util.ClassNotFound` for a filter
///   without that name, and `TypeError` for one that is a list or a dict;
/// - a `tabsize` that is too large: `OverflowError`, `MemoryError`;
/// - an error token when the option `filters` names `raiseonerror`:
///   `pygments.filters.ErrorToken`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OptionCrash {
    /// As the last line of a Python traceback names it.
    pub(crate) exception: &'static str,
    pub(crate) message: String,
    /// What Sphinx logged before the exception.
    pub(crate) warnings: Vec<HighlightWarning>,
}

const OPTION_ERROR: &str = "pygments.util.OptionError";
const CLASS_NOT_FOUND: &str = "pygments.util.ClassNotFound";

impl OptionCrash {
    /// Without its warnings, which [`highlight`] puts in.
    fn new(exception: &'static str, message: impl Into<String>) -> OptionCrash {
        OptionCrash {
            exception,
            message: message.into(),
            warnings: Vec::new(),
        }
    }
}

/// `PygmentsBridge.highlight_block` with the arguments of `request`, and
/// `nowrap=True` for the inline call.
#[allow(dead_code)] // 5b-T38
pub(crate) fn highlight(
    request: &HighlightRequest<'_>,
    nowrap: bool,
) -> Result<Highlighted, OptionCrash> {
    let mut warnings = Vec::new();
    match highlight_logging(request, nowrap, &mut warnings) {
        Ok((html, notices)) => Ok(Highlighted {
            html,
            warnings,
            notices,
        }),
        Err(crash) => Err(OptionCrash { warnings, ..crash }),
    }
}

/// The HTML and the notices. `warnings` gets what Sphinx logs, up to the
/// exception if there is one.
fn highlight_logging(
    request: &HighlightRequest<'_>,
    nowrap: bool,
    warnings: &mut Vec<HighlightWarning>,
) -> Result<(String, Vec<String>), OptionCrash> {
    let (source, language) = (request.source, request.language);
    let none = || Lexer::new(choose("none", source), "none", request.options);
    let not_known = || HighlightWarning {
        message: format!("Pygments lexer name {} is not known", py_repr_str(language)),
    };

    let choice = choose(language, source);
    if choice == Choice::Unknown {
        warnings.push(not_known());
    }
    let lexer = match Lexer::new(choice, language, request.options) {
        // The exception of an unknown filter is that of an unknown lexer:
        // Sphinx takes one for the other where it asks Pygments for a lexer.
        Err(crash) if crash.exception == CLASS_NOT_FOUND && !keeps_newlines(choice, language) => {
            warnings.push(not_known());
            none()?
        }
        lexer => lexer?,
    };
    let mut tokens = lexer.tokens(source)?;

    // Sphinx adds the filter `raiseonerror` to a block that is not forced.
    let raises = !request.force || lexer.raises_on_error;
    let mut errors = tokens.iter().filter(|(tok, _)| *tok == Tok::ERROR);
    let first_error = errors.next().map(|(_, value)| value.clone());
    if let Some(value) = first_error.filter(|_| raises) {
        let silent = language == "default";
        if !silent {
            warnings.push(HighlightWarning {
                message: format!(
                    "Lexing literal_block {} as \"{language}\" resulted in an error at token: {}. \
                     Retrying in relaxed mode.",
                    py_repr_str(source),
                    py_repr_str(&value)
                ),
            });
        }
        if silent || request.force {
            tokens = none()?.tokens(source)?;
        } else if lexer.raises_on_error {
            // The retry is forced, but the option's own filter is still there.
            return Err(OptionCrash::new("pygments.filters.ErrorToken", value));
        }
    }

    let options = FormatOptions {
        linenos: request.linenos,
        hl_lines: request.args.hl_lines.as_deref(),
        linenostart: request.args.linenostart.as_deref(),
        nowrap,
    };
    let classes = tokens
        .iter()
        .map(|(tok, value)| (tok.class(), value.as_str()));
    let html = format_tokens(classes, &options);
    Ok((html, notices(choice, language, &lexer.ignored)))
}

/// What the port did not do as Pygments does.
fn notices(choice: Choice, language: &str, ignored: &[String]) -> Vec<String> {
    let lexer = match choice {
        Choice::Unported(alias) => Some(format!(
            "highlighting: sphinx-ultra has no '{alias}' lexer; code in that language is not \
             highlighted"
        )),
        Choice::Guess => Some(
            "highlighting: sphinx-ultra does not guess a lexer; 'guess' code is not highlighted"
                .to_string(),
        ),
        Choice::Ported { .. } | Choice::Unknown => None,
    };
    let options = ignored.iter().map(|name| {
        format!(
            "highlighting: sphinx-ultra ignores the lexer option {} of highlight_options[{}]",
            py_repr_str(name),
            py_repr_str(language)
        )
    });
    lexer.into_iter().chain(options).collect()
}

/// Whether Sphinx builds the lexer from its own table, whose lexers all have
/// `stripnl=False`: for the names in it, and for an unknown name, which gets
/// the lexer of `none`. Pygments builds every other one.
fn keeps_newlines(choice: Choice, language: &str) -> bool {
    match choice {
        Choice::Ported { keeps_newlines, .. } => keeps_newlines,
        // The name of the table; `REST` is Pygments' name of the same lexer.
        Choice::Unported(_) => language == "rest",
        Choice::Guess => false,
        Choice::Unknown => true,
    }
}

/// A lexer with its options read.
struct Lexer {
    /// The lexer that runs: `Text` where the port does not have the right one.
    ported: Ported,
    options: LexerOptions,
    /// Whether the option `filters` names `raiseonerror`.
    raises_on_error: bool,
    /// The names of the options that the port does not apply.
    ignored: Vec<String>,
}

/// The options some lexer of the port reads. A lexer that is given an option of
/// another one leaves it alone, here and in Pygments. `encoding` and
/// `inencoding` are for a source in bytes.
const OPTIONS: [&str; 12] = [
    "stdlibhighlighting",
    "c99highlighting",
    "c11highlighting",
    "platformhighlighting",
    "python3",
    "stripnl",
    "stripall",
    "ensurenl",
    "tabsize",
    "filters",
    "encoding",
    "inencoding",
];

impl Lexer {
    /// Reads the options in the order of Pygments, whose first refusal ends the
    /// build: those of the lexer, then those of every lexer. `options` is a
    /// dict: `convert_highlight_options` leaves no other value.
    fn new(
        choice: Choice,
        language: &str,
        options: Option<&PyLiteral>,
    ) -> Result<Lexer, OptionCrash> {
        let option = |name: &str| options.and_then(|options| options.get(name));
        let flag = |name: &str, default: bool| {
            option(name).map_or(Ok(default), |value| bool_option(name, value))
        };
        let ported = match choice {
            Choice::Ported { lexer, .. } => lexer,
            Choice::Unported(_) | Choice::Guess | Choice::Unknown => Ported::Text,
        };
        let mut ignored = Vec::new();
        let mut read = LexerOptions::PYGMENTS;
        match ported {
            Ported::C => {
                read.c.stdlib = flag("stdlibhighlighting", true)?;
                read.c.c99 = flag("c99highlighting", true)?;
                read.c.c11 = flag("c11highlighting", true)?;
                read.c.platform = flag("platformhighlighting", true)?;
            }
            // Python 2's lexers are not ported.
            Ported::PythonConsole => {
                if !flag("python3", true)? {
                    ignored.push("python3".to_string());
                }
            }
            Ported::Text | Ported::Python | Ported::PythonTraceback => {}
        }
        read.stripnl = flag("stripnl", !keeps_newlines(choice, language))?;
        read.stripall = flag("stripall", false)?;
        read.ensurenl = flag("ensurenl", true)?;
        read.tabsize = match choice {
            // This lexer puts its own value over the one it is given.
            Choice::Unported("robotframework") => 2,
            _ => option("tabsize").map_or(Ok(0), tabsize_option)?,
        };
        let filters = option("filters").map_or(Ok(Filters::default()), filters_option)?;
        if filters.others {
            ignored.push("filters".to_string());
        }
        // An option of a lexer that is not here may be one it knows.
        if let (Choice::Ported { .. }, Some(PyLiteral::Dict(items))) = (choice, options) {
            let names = items.iter().map(|(name, _)| name);
            let others = names.filter(|name| !OPTIONS.contains(&name.as_str()));
            ignored.extend(others.cloned());
        }
        Ok(Lexer {
            ported,
            options: read,
            raises_on_error: filters.raiseonerror,
            ignored,
        })
    }

    /// `get_tokens`, with what `str.expandtabs` raises for a large `tabsize`.
    fn tokens(&self, source: &str) -> Result<Vec<(Tok, String)>, OptionCrash> {
        if self.options.tabsize > i64::from(i32::MAX) {
            return Err(OptionCrash::new(
                "OverflowError",
                "Python int too large to convert to C int",
            ));
        }
        if too_many_spaces(source, &self.options) {
            return Err(OptionCrash::new("MemoryError", ""));
        }
        Ok(tokens(self.ported, source, &self.options))
    }
}

/// The most spaces the port writes for the tabs of one block: 256 MiB. Python
/// has no limit but the memory of the machine, and one tab may ask for 2 GB.
const MAX_TAB_SPACES: usize = 1 << 28;

/// Whether the tabs of `source`, each as wide as `tabsize`, pass that limit.
fn too_many_spaces(source: &str, options: &LexerOptions) -> bool {
    let tabsize = usize::try_from(options.tabsize).unwrap_or(0);
    let passes = |text: &str| {
        let tabs = text.matches('\t').count();
        tabs.saturating_mul(tabsize) > MAX_TAB_SPACES
    };
    // The tabs that `stripall` removes are not expanded.
    let unexpanded = LexerOptions {
        tabsize: 0,
        ..*options
    };
    passes(source) && passes(&preprocess(source, &unexpanded))
}

/// `pygments.util.get_bool_opt` for a value that is there.
fn bool_option(name: &str, value: &PyLiteral) -> Result<bool, OptionCrash> {
    let refused = |what: &str| {
        let value = py_repr(value);
        let message = format!(
            "Invalid {what} {value} for option {name}; use 1/0, yes/no, true/false, on/off"
        );
        Err(OptionCrash::new(OPTION_ERROR, message))
    };
    match value {
        PyLiteral::Bool(_) | PyLiteral::Int(_) | PyLiteral::BigInt(_) => Ok(value.is_truthy()),
        PyLiteral::Str(text) => match text.to_lowercase().as_str() {
            "1" | "yes" | "true" | "on" => Ok(true),
            "0" | "no" | "false" | "off" => Ok(false),
            _ => refused("value"),
        },
        _ => refused("type"),
    }
}

/// `pygments.util.get_int_opt` for `tabsize`: Python's `int(value)`. One outside
/// `i64` gives the end of `i64` on its side, which no C `int` holds either.
fn tabsize_option(value: &PyLiteral) -> Result<i64, OptionCrash> {
    let refused = |what: &str| {
        let value = py_repr(value);
        let message =
            format!("Invalid {what} {value} for option tabsize; you must give an integer value");
        Err(OptionCrash::new(OPTION_ERROR, message))
    };
    let nearest = |negative: bool, digits: &str| {
        let magnitude: i64 = digits.parse().unwrap_or(i64::MAX);
        if negative {
            -magnitude
        } else {
            magnitude
        }
    };
    match value {
        PyLiteral::Bool(value) => Ok(i64::from(*value)),
        PyLiteral::Int(value) => Ok(*value),
        PyLiteral::BigInt(text) => Ok(match text.strip_prefix('-') {
            Some(digits) => nearest(true, digits),
            None => nearest(false, text),
        }),
        PyLiteral::Float(value) if value.is_nan() => refused("value"),
        PyLiteral::Float(value) if value.is_infinite() => Err(OptionCrash::new(
            "OverflowError",
            "cannot convert float infinity to integer",
        )),
        PyLiteral::Float(value) => Ok(*value as i64),
        PyLiteral::Str(text) => match pyformat::int(text) {
            Ok((negative, digits)) => Ok(nearest(negative, &digits)),
            Err(_) => refused("value"),
        },
        PyLiteral::None | PyLiteral::List(_) | PyLiteral::Tuple(_) | PyLiteral::Dict(_) => {
            refused("type")
        }
    }
}

/// What the option `filters` names.
#[derive(Default)]
struct Filters {
    raiseonerror: bool,
    /// A filter of Pygments that is not ported.
    others: bool,
}

/// The names of `pygments.filters.FILTERS` but `raiseonerror`.
const UNPORTED_FILTERS: [&str; 7] = [
    "codetagify",
    "gobble",
    "highlight",
    "keywordcase",
    "symbols",
    "tokenmerge",
    "whitespace",
];

/// `pygments.util.get_list_opt` for `filters`, and `Lexer.add_filter` for each
/// name in it.
fn filters_option(value: &PyLiteral) -> Result<Filters, OptionCrash> {
    let mut filters = Filters::default();
    match value {
        PyLiteral::Str(text) => {
            for name in py_split(text) {
                filters.add(name)?;
            }
        }
        PyLiteral::List(items) | PyLiteral::Tuple(items) => {
            for item in items {
                match (item, unhashable(item)) {
                    (PyLiteral::Str(name), _) => filters.add(name)?,
                    // The name is looked up in a dict.
                    (_, Some(type_name)) => {
                        let message = format!("unhashable type: '{type_name}'");
                        return Err(OptionCrash::new("TypeError", message));
                    }
                    (_, None) => return Err(no_filter(&py_repr(item))),
                }
            }
        }
        _ => {
            let value = py_repr(value);
            let message =
                format!("Invalid type {value} for option filters; you must give a list value");
            return Err(OptionCrash::new(OPTION_ERROR, message));
        }
    }
    Ok(filters)
}

impl Filters {
    fn add(&mut self, name: &str) -> Result<(), OptionCrash> {
        if name == "raiseonerror" {
            self.raiseonerror = true;
        } else if UNPORTED_FILTERS.contains(&name) {
            self.others = true;
        } else {
            return Err(no_filter(&py_repr_str(name)));
        }
        Ok(())
    }
}

/// `pygments.filters.get_filter_by_name` for a name without a filter.
fn no_filter(name: &str) -> OptionCrash {
    OptionCrash::new(CLASS_NOT_FOUND, format!("filter {name} not found"))
}

/// The type for which Python's `hash(value)` raises a `TypeError`.
fn unhashable(value: &PyLiteral) -> Option<&'static str> {
    match value {
        PyLiteral::List(_) | PyLiteral::Dict(_) => Some(value.type_name()),
        PyLiteral::Tuple(items) => items.iter().find_map(unhashable),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::highlight::{HighlightArgs, LineNos};
    use crate::python_config::parse_python_literal_ordered;

    const PYTHON: Choice = table(Ported::Python);
    const CONSOLE: Choice = table(Ported::PythonConsole);

    /// A lexer of Sphinx's own table.
    const fn table(lexer: Ported) -> Choice {
        Choice::Ported {
            lexer,
            keeps_newlines: true,
        }
    }

    /// A lexer Pygments makes by its name.
    const fn named(lexer: Ported) -> Choice {
        Choice::Ported {
            lexer,
            keeps_newlines: false,
        }
    }

    /// The options as `conf.py` writes them.
    fn literal(options: &str) -> PyLiteral {
        parse_python_literal_ordered(options).unwrap()
    }

    fn call(
        source: &str,
        language: &str,
        options: &PyLiteral,
        force: bool,
    ) -> Result<Highlighted, OptionCrash> {
        let request = HighlightRequest {
            source,
            language,
            options: Some(options),
            force,
            linenos: LineNos::Off,
            args: HighlightArgs::default(),
        };
        highlight(&request, false)
    }

    /// The call without options that neither fails nor forces.
    fn plain_call(source: &str, language: &str) -> Highlighted {
        call(source, language, &literal("{}"), false).unwrap()
    }

    /// What Sphinx gives for the lines `inner` with these warnings, and the
    /// notices of the port.
    fn highlighted(inner: &str, warnings: &[&str], notices: &[&str]) -> Highlighted {
        Highlighted {
            html: format!("<div class=\"highlight\"><pre><span></span>{inner}</pre></div>\n"),
            warnings: logged(warnings),
            notices: notices.iter().map(|notice| notice.to_string()).collect(),
        }
    }

    fn logged(warnings: &[&str]) -> Vec<HighlightWarning> {
        let warning = |message: &&str| HighlightWarning {
            message: message.to_string(),
        };
        warnings.iter().map(warning).collect()
    }

    fn crash(exception: &'static str, message: &str, warnings: &[&str]) -> OptionCrash {
        OptionCrash {
            exception,
            message: message.to_string(),
            warnings: logged(warnings),
        }
    }

    #[test]
    fn choice_rows() {
        for (language, plain, prompt) in [
            ("py", PYTHON, CONSOLE),
            ("python", PYTHON, CONSOLE),
            ("py3", PYTHON, CONSOLE),
            ("python3", PYTHON, CONSOLE),
            ("default", PYTHON, CONSOLE),
        ] {
            assert_eq!(choose(language, "x = 1"), plain, "{language}");
            assert_eq!(choose(language, ">>> x"), prompt, "{language}");
        }
        assert_eq!(choose("default", ">>>"), CONSOLE);
        assert_eq!(choose("default", ">>>x"), CONSOLE);
        assert_eq!(choose("default", " >>> x"), PYTHON);
        assert_eq!(choose("default", ""), PYTHON);
        for (language, expected) in [
            ("pycon", CONSOLE),
            ("pycon3", CONSOLE),
            ("none", table(Ported::Text)),
            ("c", table(Ported::C)),
            ("rest", Choice::Unported("rest")),
            ("guess", Choice::Guess),
            ("Python", named(Ported::Python)),
            ("PYTHON", named(Ported::Python)),
            ("PY3", named(Ported::Python)),
            ("sage", named(Ported::Python)),
            ("bazel", named(Ported::Python)),
            ("starlark", named(Ported::Python)),
            ("pyi", named(Ported::Python)),
            ("Pycon", named(Ported::PythonConsole)),
            ("python-console", named(Ported::PythonConsole)),
            ("pytb", named(Ported::PythonTraceback)),
            ("py3tb", named(Ported::PythonTraceback)),
            ("C", named(Ported::C)),
            ("text", named(Ported::Text)),
            ("TEXT", named(Ported::Text)),
            ("ruby", Choice::Unported("ruby")),
            ("bash", Choice::Unported("bash")),
            ("Bash", Choice::Unported("bash")),
            // U+212A, the Kelvin sign, is a `k` in lower case.
            ("\u{212a}otlin", Choice::Unported("kotlin")),
            ("c++", Choice::Unported("c++")),
            ("udiff", Choice::Unported("udiff")),
            ("REST", Choice::Unported("rest")),
            ("python2", Choice::Unported("python2")),
            ("", Choice::Unknown),
            ("None", Choice::Unknown),
            ("NONE", Choice::Unknown),
            ("Default", Choice::Unknown),
            ("Guess", Choice::Unknown),
            ("Pycon3", Choice::Unknown),
            (" python", Choice::Unknown),
            ("python ", Choice::Unknown),
            ("python   ", Choice::Unknown),
            ("nosuchlang", Choice::Unknown),
        ] {
            for source in ["x = 1", ">>> x"] {
                assert_eq!(choose(language, source), expected, "{language:?}");
            }
        }
    }

    /// The names by which Pygments 2.21.0 finds the five lexers of the port.
    #[test]
    fn every_other_alias_has_no_lexer_here() {
        let ported: Vec<&str> = LEXER_ALIASES
            .iter()
            .copied()
            .filter(|alias| !matches!(choose(alias, ""), Choice::Unported(name) if name == *alias))
            .collect();
        let expected = [
            "bazel",
            "c",
            "py",
            "py3",
            "py3tb",
            "pycon",
            "pyi",
            "pytb",
            "python",
            "python-console",
            "python3",
            "sage",
            "starlark",
            "text",
        ];
        assert_eq!(ported, expected);
    }

    #[test]
    fn retry_rows() {
        const MARKED: &str = "<span class=\"n\">x</span> <span class=\"o\">=</span> \
                              <span class=\"err\">$</span>\n";
        const WARNING: &str = "Lexing literal_block 'x = $' as \"python\" resulted in an error \
                               at token: '$'. Retrying in relaxed mode.";
        const RAISE: &str = "{'filters': ['raiseonerror']}";
        let calls = |source, language, options, force| {
            call(source, language, &literal(options), force).unwrap()
        };
        // Under `default` the retry is plain text, without a word.
        for options in ["{}", RAISE] {
            for force in [false, true] {
                let expected = match (options, force) {
                    ("{}", true) => MARKED,
                    _ => "x = $\n",
                };
                let actual = calls("x = $", "default", options, force);
                assert_eq!(actual, highlighted(expected, &[], &[]), "{options} {force}");
            }
        }
        assert_eq!(
            plain_call(">>> x = $\n", "default"),
            highlighted("&gt;&gt;&gt; x = $\n", &[], &[])
        );
        // Under any other name the error stays, marked.
        assert_eq!(
            plain_call("x = $", "python"),
            highlighted(MARKED, &[WARNING], &[])
        );
        assert_eq!(
            calls("x = $", "python", "{}", true),
            highlighted(MARKED, &[], &[])
        );
        assert_eq!(
            plain_call(">>> x = $\n", "pycon"),
            highlighted(
                &format!("<span class=\"gp\">&gt;&gt;&gt; </span>{MARKED}"),
                &[
                    "Lexing literal_block '>>> x = $\\n' as \"pycon\" resulted in an error at \
                   token: '$'. Retrying in relaxed mode."
                ],
                &[]
            )
        );
        // The first of two error tokens.
        assert_eq!(
            plain_call("$ ?", "python").warnings,
            logged(&[
                "Lexing literal_block '$ ?' as \"python\" resulted in an error at token: '$'. \
                 Retrying in relaxed mode."
            ])
        );
        assert_eq!(
            plain_call("a = 'q' + \"d\"\n$\n", "python3").warnings,
            logged(&[
                "Lexing literal_block 'a = \\'q\\' + \"d\"\\n$\\n' as \"python3\" resulted in an \
                 error at token: '$'. Retrying in relaxed mode."
            ])
        );
        // The filter raises where the block is forced too, and once more in
        // the retry of one that is not.
        assert_eq!(
            calls("x = $", "python", RAISE, true),
            highlighted("x = $\n", &[WARNING], &[])
        );
        for options in [RAISE, "{'filters': ' whitespace\\traiseonerror'}"] {
            assert_eq!(
                call("x = $", "python", &literal(options), false),
                Err(crash("pygments.filters.ErrorToken", "$", &[WARNING])),
                "{options}"
            );
        }
        // The plain text is that of `none`, which keeps the newlines the
        // first lexer lost.
        let source = "\n\nx = $\n\n";
        let warning = "Lexing literal_block '\\n\\nx = $\\n\\n' as \"Python\" resulted in an \
                       error at token: '$'. Retrying in relaxed mode.";
        assert_eq!(
            plain_call(source, "Python"),
            highlighted(MARKED, &[warning], &[])
        );
        assert_eq!(
            calls(source, "Python", RAISE, true),
            highlighted("\n\nx = $\n\n", &[warning], &[])
        );
        // `Generic.Error` is no `Error`.
        let traceback = "Traceback (most recent call last):\n  File \"a\", line 1\nValueError: x\n";
        assert_eq!(plain_call(traceback, "pytb").warnings, []);
    }

    #[test]
    fn unknown_and_unported_rows() {
        assert_eq!(
            plain_call("\n\nx = $\n\n", "nosuchlang"),
            highlighted(
                "\n\nx = $\n\n",
                &["Pygments lexer name 'nosuchlang' is not known"],
                &[]
            )
        );
        assert_eq!(
            plain_call("x", "python   "),
            highlighted(
                "x\n",
                &["Pygments lexer name 'python   ' is not known"],
                &[]
            )
        );
        // The options of an unknown name are those of the plain text.
        let options = literal("{'tabsize': 4, 'nosuchoption': 1}");
        assert_eq!(
            call("\tx", "it's", &options, false).unwrap(),
            highlighted(
                "    x\n",
                &["Pygments lexer name \"it's\" is not known"],
                &[]
            )
        );
        let ruby = "highlighting: sphinx-ultra has no 'ruby' lexer; code in that language is not \
                    highlighted";
        assert_eq!(
            plain_call("puts 1", "Ruby"),
            highlighted("puts 1\n", &[], &[ruby])
        );
        // The lexer is chosen before its options are read.
        let filters = "highlighting: sphinx-ultra ignores the lexer option 'filters' of \
                       highlight_options['ruby']";
        assert_eq!(
            call(
                "puts 1",
                "ruby",
                &literal("{'filters': ['symbols']}"),
                false
            ),
            Ok(highlighted("puts 1\n", &[], &[ruby, filters]))
        );
    }

    #[test]
    fn unported_alias_rows() {
        const SOURCE: &str = "\n\n\techo $X\n\n";
        for (alias, inner) in [
            ("bash", "\techo $X\n"),
            ("console", "\techo $X\n"),
            ("json", "\techo $X\n"),
            ("yaml", "\techo $X\n"),
            ("rst", "\techo $X\n"),
            ("javascript", "\techo $X\n"),
            ("toml", "\techo $X\n"),
            ("udiff", "\techo $X\n"),
            ("ruby", "\techo $X\n"),
            ("robotframework", "  echo $X\n"),
            ("rest", "\n\n\techo $X\n\n"),
            ("php", "\techo $X\n"),
        ] {
            let notice = format!(
                "highlighting: sphinx-ultra has no '{alias}' lexer; code in that language is not \
                 highlighted"
            );
            // An option only the language's own lexer reads is not looked at.
            for options in ["{}", "{'startinline': True}", "{'startinline': 'maybe'}"] {
                assert_eq!(
                    call(SOURCE, alias, &literal(options), false),
                    Ok(highlighted(inner, &[], &[&notice])),
                    "{alias} {options}"
                );
            }
        }
        // Only this spelling is a name of Sphinx's own table.
        for language in ["REST", "Rest"] {
            let html = plain_call(SOURCE, language).html;
            assert_eq!(html, highlighted("\techo $X\n", &[], &[]).html);
        }
        assert_eq!(
            plain_call(SOURCE, "guess"),
            highlighted(
                "\techo $X\n",
                &[],
                &[
                    "highlighting: sphinx-ultra does not guess a lexer; 'guess' code is not \
                   highlighted"
                ]
            )
        );
    }

    /// The options that end the build, with the whole message.
    #[test]
    fn option_rows() {
        const OPTION: &str = "pygments.util.OptionError";
        const FILTER: &str = "pygments.util.ClassNotFound";
        const FLAG: &str = "use 1/0, yes/no, true/false, on/off";
        const NUMBER: &str = "you must give an integer value";
        let flag = |text: &str| (OPTION, format!("Invalid {text}; {FLAG}"));
        let number = |text: &str| (OPTION, format!("Invalid {text}; {NUMBER}"));
        for (language, options, (exception, message)) in [
            (
                "text",
                "{'stripnl': 'maybe'}",
                flag("value 'maybe' for option stripnl"),
            ),
            (
                "text",
                "{'stripnl': []}",
                flag("type [] for option stripnl"),
            ),
            (
                "text",
                "{'stripall': None}",
                flag("type None for option stripall"),
            ),
            (
                "text",
                "{'ensurenl': 0.0}",
                flag("type 0.0 for option ensurenl"),
            ),
            (
                "python",
                "{'tabsize': 'x'}",
                number("value 'x' for option tabsize"),
            ),
            (
                "python",
                "{'tabsize': None}",
                number("type None for option tabsize"),
            ),
            (
                "c",
                "{'stdlibhighlighting': 'maybe'}",
                flag("value 'maybe' for option stdlibhighlighting"),
            ),
            (
                "C",
                "{'c99highlighting': None}",
                flag("type None for option c99highlighting"),
            ),
            (
                "c",
                "{'c11highlighting': 2.5}",
                flag("type 2.5 for option c11highlighting"),
            ),
            (
                "c",
                "{'platformhighlighting': {}}",
                flag("type {} for option platformhighlighting"),
            ),
            (
                "pycon",
                "{'python3': 'maybe'}",
                flag("value 'maybe' for option python3"),
            ),
            (
                "python",
                "{'filters': 5}",
                (
                    OPTION,
                    "Invalid type 5 for option filters; you must give a list value".to_string(),
                ),
            ),
            (
                "python",
                "{'filters': ['nosuch']}",
                (FILTER, "filter 'nosuch' not found".to_string()),
            ),
            // The order in which Pygments reads them, not that of the dict.
            (
                "text",
                "{'tabsize': 'x', 'stripnl': 'maybe'}",
                flag("value 'maybe' for option stripnl"),
            ),
        ] {
            assert_eq!(
                call("\tx", language, &literal(options), false),
                Err(crash(exception, &message, &[])),
                "{language} {options}"
            );
        }

        // What Sphinx logs before the exception.
        let refused = "Invalid value 'maybe' for option stripnl; use 1/0, yes/no, true/false, \
                       on/off";
        let missing = "filter 'nosuch' not found";
        for (language, options, exception, message, known) in [
            ("nosuchlang", "{'stripnl': 'maybe'}", OPTION, refused, false),
            (
                "nosuchlang",
                "{'filters': ['nosuch']}",
                FILTER,
                missing,
                false,
            ),
            ("guess", "{'filters': ['nosuch']}", FILTER, missing, false),
            ("guess", "{'stripnl': 'maybe'}", OPTION, refused, true),
            ("text", "{'filters': ['nosuch']}", FILTER, missing, false),
            ("Python", "{'filters': ['nosuch']}", FILTER, missing, false),
            ("ruby", "{'filters': ['nosuch']}", FILTER, missing, false),
            ("ruby", "{'stripnl': 'maybe'}", OPTION, refused, true),
            ("REST", "{'filters': ['nosuch']}", FILTER, missing, false),
            ("rest", "{'filters': ['nosuch']}", FILTER, missing, true),
            ("default", "{'filters': ['nosuch']}", FILTER, missing, true),
        ] {
            let warning = format!("Pygments lexer name '{language}' is not known");
            let warnings: &[&str] = if known { &[] } else { &[&warning] };
            assert_eq!(
                call("x = 1", language, &literal(options), false),
                Err(crash(exception, message, warnings)),
                "{language} {options}"
            );
        }

        // Values that are read.
        for (options, inner) in [
            ("{'tabsize': '8'}", "\n        x\n\n"),
            ("{'tabsize': -1}", "\n\tx\n\n"),
            ("{'stripnl': 'no'}", "\n\tx\n\n"),
            ("{'stripnl': 'Yes'}", "\tx\n"),
            ("{'stripall': 'ON'}", "x\n"),
            (
                "{'ensurenl': 'off', 'tabsize': '4', 'stripnl': 1}",
                "    x\n",
            ),
            ("{'encoding': 'x', 'inencoding': 5}", "\n\tx\n\n"),
            ("{'filters': []}", "\n\tx\n\n"),
        ] {
            assert_eq!(
                call("\n\tx\n\n", "none", &literal(options), false),
                Ok(highlighted(inner, &[], &[])),
                "{options}"
            );
        }
    }

    /// Each flag of the C lexer, off, leaves the types of its own list names.
    #[test]
    fn c_flag_rows() {
        let types = ["size_t", "uint8_t", "atomic_int", "pid_t"];
        for (index, flag) in [
            "stdlibhighlighting",
            "c99highlighting",
            "c11highlighting",
            "platformhighlighting",
        ]
        .into_iter()
        .enumerate()
        {
            let options = literal(&format!("{{'{flag}': 'off'}}"));
            let html = call(&types.join(" "), "c", &options, false).unwrap().html;
            let class = |at: usize| if at == index { "n" } else { "kt" };
            let spans = types
                .iter()
                .enumerate()
                .map(|(at, name)| format!("<span class=\"{}\">{name}</span>", class(at)));
            let line = spans.collect::<Vec<_>>().join("<span class=\"w\"> </span>");
            assert_eq!(
                html,
                highlighted(&format!("{line}\n"), &[], &[]).html,
                "{flag}"
            );
        }
    }

    /// The options that are not applied: one notice each.
    #[test]
    fn ignored_option_rows() {
        let notice = |name: &str, language: &str| {
            format!(
                "highlighting: sphinx-ultra ignores the lexer option '{name}' of \
                 highlight_options['{language}']"
            )
        };
        for (source, language, options, expected) in [
            (
                "x",
                "python",
                "{'filters': ['whitespace']}",
                vec!["filters"],
            ),
            (
                "x",
                "python",
                "{'filters': 'codetagify gobble highlight keywordcase symbols tokenmerge'}",
                vec!["filters"],
            ),
            (
                "x",
                "nosuchlang",
                "{'filters': ['whitespace']}",
                vec!["filters"],
            ),
            (
                ">>> x",
                "pycon",
                "{'python3': False, 'stripnl': True}",
                vec!["python3"],
            ),
            (">>> x", "default", "{'python3': 'no'}", vec!["python3"]),
            (">>> x", "default", "{'python3': True}", vec![]),
            ("x", "python", "{'nosuchoption': 1}", vec!["nosuchoption"]),
            (
                ">>> x",
                "Pycon",
                "{'b': 1, 'filters': ['symbols', 'raiseonerror'], 'a': 2, 'python3': 0}",
                vec!["python3", "filters", "b", "a"],
            ),
            // Pygments' lexer does not read an option of another one either.
            (
                "x",
                "python",
                "{'python3': False, 'c99highlighting': 'maybe'}",
                vec![],
            ),
            ("x", "python", "{'encoding': 'x'}", vec![]),
            ("x", "nosuchlang", "{'nosuchoption': 1}", vec![]),
        ] {
            let actual = call(source, language, &literal(options), false).unwrap();
            let expected: Vec<String> =
                expected.iter().map(|name| notice(name, language)).collect();
            assert_eq!(actual.notices, expected, "{language} {options}");
        }
    }

    /// `tabsize` at the ends of what Python takes. `float` values that no
    /// literal of a `conf.py` gives are among them.
    #[test]
    fn tab_size_rows() {
        let tabsize = |value| PyLiteral::Dict(vec![("tabsize".to_string(), value)]);
        let overflow = "Python int too large to convert to C int";
        let digits = |count: usize| "9".repeat(count);
        for (value, exception, message) in [
            (
                PyLiteral::Int(2_147_483_648),
                "OverflowError",
                overflow.to_string(),
            ),
            (
                PyLiteral::Int(i64::MAX),
                "OverflowError",
                overflow.to_string(),
            ),
            (
                PyLiteral::BigInt(digits(30)),
                "OverflowError",
                overflow.to_string(),
            ),
            (
                PyLiteral::Float(1e300),
                "OverflowError",
                overflow.to_string(),
            ),
            (
                PyLiteral::Str(digits(4300)),
                "OverflowError",
                overflow.to_string(),
            ),
            (
                PyLiteral::Str(digits(4301)),
                "pygments.util.OptionError",
                format!(
                    "Invalid value '{}' for option tabsize; you must give an integer value",
                    digits(4301)
                ),
            ),
            (
                PyLiteral::Float(f64::NAN),
                "pygments.util.OptionError",
                "Invalid value nan for option tabsize; you must give an integer value".to_string(),
            ),
            (
                PyLiteral::Float(f64::INFINITY),
                "OverflowError",
                "cannot convert float infinity to integer".to_string(),
            ),
            (
                PyLiteral::Float(f64::NEG_INFINITY),
                "OverflowError",
                "cannot convert float infinity to integer".to_string(),
            ),
        ] {
            let actual = call("x", "python", &tabsize(value), false);
            assert_eq!(actual, Err(crash(exception, &message, &[])));
        }
        for value in [
            PyLiteral::Int(i64::MIN),
            PyLiteral::BigInt(format!("-{}", digits(30))),
            PyLiteral::Float(-1e300),
            PyLiteral::Float(0.9),
            PyLiteral::Str(format!("-{}", digits(4300))),
        ] {
            let actual = call("\tx", "text", &tabsize(value), false);
            assert_eq!(actual, Ok(highlighted("\tx\n", &[], &[])));
        }
    }

    /// Python makes a text of tabs as long as `tabsize` says, until no memory
    /// holds it. The port stops at a size of its own.
    #[test]
    fn the_spaces_for_tabs_have_a_limit() {
        let memory_error = |warnings: &[&str]| Err(crash("MemoryError", "", warnings));
        let widest = literal("{'tabsize': 2147483647}");
        let tabs = "\tx\n".repeat(100_000);
        assert_eq!(call(&tabs, "python", &widest, false), memory_error(&[]));
        assert_eq!(
            call(&tabs, "nosuchlang", &widest, true),
            memory_error(&["Pygments lexer name 'nosuchlang' is not known"])
        );
        let options = |tabsize, stripall| LexerOptions {
            tabsize,
            stripall,
            ..LexerOptions::PYGMENTS
        };
        let text = "\t".repeat(16);
        assert!(!too_many_spaces(&text, &options(1 << 24, false)));
        assert!(too_many_spaces(&text, &options((1 << 24) + 1, false)));
        // Only the tabs that are left when the text is stripped count.
        assert!(!too_many_spaces(&text, &options(1 << 30, true)));
        assert!(too_many_spaces("\tx\t\ty", &options(1 << 30, true)));
        let stripped = literal("{'tabsize': 2147483647, 'stripall': True}");
        let expected = highlighted("x\n", &[], &[]);
        assert_eq!(call("\tx", "text", &stripped, false), Ok(expected));
    }

    /// 200 brackets are the most that a Python source nests.
    #[test]
    fn long_and_deep_values_are_printed_whole() {
        let list = format!("{}{}", "[".repeat(199), "]".repeat(199));
        let text = "é".repeat(1_000_000);
        for (value, kind) in [(list, "type"), (format!("'{text}'"), "value")] {
            let actual = call(
                "x",
                "text",
                &literal(&format!("{{'stripnl': {value}}}")),
                false,
            );
            let message = format!(
                "Invalid {kind} {value} for option stripnl; use 1/0, yes/no, true/false, on/off"
            );
            assert!(actual == Err(crash("pygments.util.OptionError", &message, &[])));
        }
    }
}
