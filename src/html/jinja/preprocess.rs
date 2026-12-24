//! The source rewrites and the static check every template goes through
//! before minijinja compiles it, the project's own templates and the vendored
//! ones alike.
//!
//! minijinja has no `{% trans %}`, rejects a `{% block %}` in a macro, ignores
//! `without context` on an include, and renders a few constructs differently
//! from Jinja2 3.1.6 without saying so. [`preprocess`] rewrites the first
//! three into forms both engines render alike; what cannot be rewritten ends
//! in a [`Finding`] that names the construct and its line. An import of a
//! macro that became a block is known only when the template runs: a guard
//! around the template of the tag reports it. No rewrite moves a line: an
//! error minijinja reports later has the line of the file on disk.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use minijinja::Environment;
use regex::Regex;

use crate::utils::{py_is_word, py_isspace};

/// A construct the static analysis names, at a 1-based line of the template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) line: usize,
    pub(crate) construct: &'static str,
    pub(crate) detail: String,
}

/// A template ready for minijinja.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Preprocessed {
    pub(crate) text: String,
    /// The constructs that render with a documented difference.
    pub(crate) notices: Vec<Finding>,
}

/// What a template's `{% extends %}` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Extends {
    None,
    Literal(String),
    /// Known only when the template runs.
    Computed,
}

/// The macros of `basic/layout.html` that hold blocks. A call to one of these
/// names is a call to that macro in every template but a string without
/// `{% extends %}`.
pub(crate) const DEFAULT_BLOCK_MACROS: [&str; 2] = ["relbar", "sidebar"];

pub(crate) const TRANS_CONTEXT: &str = "trans with a context string";
pub(crate) const MALFORMED_TRANS: &str = "malformed trans block";
pub(crate) const BLOCK_IN_MACRO_WITH_ARGS: &str = "block in a macro with arguments";
pub(crate) const BLOCK_IN_CALL_BODY: &str = "block in a call body";
pub(crate) const BLOCK_MACRO_CALLED_IN_MACRO: &str = "call to a block-holding macro inside a macro";
pub(crate) const RESERVED_MACRO_NAME: &str = "macro named relbar or sidebar";
/// A macro that becomes a block has one definition in its extends chain.
pub(crate) const BLOCK_MACRO_REDEFINED: &str =
    "block-holding macro of an extended template defined again";
/// The parent may define the macro too, and is known only when the template
/// runs.
pub(crate) const BLOCK_MACRO_UNDER_COMPUTED_EXTENDS: &str =
    "block-holding macro in a template with a computed extends";
/// The macro that became a block does not exist as a name any more.
pub(crate) const BLOCK_MACRO_NAME_USED: &str =
    "name of a block-holding macro used other than as a call without arguments";
pub(crate) const DO_STATEMENT: &str = "do statement";
pub(crate) const LOOP_CONTROL: &str = "break or continue statement";
pub(crate) const ROUND_OR_PPRINT: &str = "round or pprint filter";
/// minijinja registers no block it meets in a capture outside every block of
/// an extending template, and prints the capture empty.
pub(crate) const BLOCK_IN_SET_CAPTURE: &str = "block in a set block of an extending template";
/// The same empty print, of a block that is called there and not defined.
pub(crate) const BLOCK_CALL_OUTSIDE_BLOCK: &str =
    "call to a block outside the blocks of an extending template";
/// Reported, not rejected: Jinja2's imported macros do not see the context,
/// minijinja's do.
pub(crate) const IMPORT_WITHOUT_CONTEXT: &str = "import without context";

/// The constructs of an `Err` that Jinja2 3.1.6, in Sphinx's environment,
/// rejects as well.
pub(crate) const SHARED_CONSTRUCTS: [&str; 3] = [MALFORMED_TRANS, DO_STATEMENT, LOOP_CONTROL];

/// The five rewrites and the static check, which reads the import tags as they
/// were written, before the last. `Err` is the first construct that cannot
/// render as Jinja2 renders it. `block_macros` are the block-holding macros
/// of the templates this one extends, `reserved` the names of
/// [`DEFAULT_BLOCK_MACROS`] unless the template cannot see them.
///
/// The text has as many line feeds as `source` has line ends, and what
/// follows a rewritten tag is on the line it was on.
pub(crate) fn preprocess(
    source: &str,
    block_macros: &[String],
    reserved: &[&str],
) -> Result<Preprocessed, Finding> {
    let text = rewrite_trans(&normalize_newlines(source))?;
    let text = macro_to_block(&text, block_macros, reserved)?;
    let text = rewrite_include_without_context(&text);
    let notices = static_check(&text)?;
    let text = rewrite_import_guard(&text);
    Ok(Preprocessed { text, notices })
}

/// `\r\n` and a lone `\r` as `\n`, as Jinja2's lexer reads them
/// (`jinja2/lexer.py:28`).
pub(crate) fn normalize_newlines(source: &str) -> String {
    source.replace("\r\n", "\n").replace('\r', "\n")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Data,
    Comment,
    /// `{% raw %}` to `{% endraw %}`, both tags included.
    Raw,
    /// `{% … %}`
    Statement,
    /// `{{ … }}`
    Expression,
}

/// A piece of a template; the texts of all tokens join to the source.
#[derive(Debug, Clone, Copy)]
struct Token<'s> {
    kind: Kind,
    text: &'s str,
    /// The 1-based line the token starts on.
    line: usize,
}

impl<'s> Token<'s> {
    /// The left whitespace marker (`-`, `+` or nothing), what is between the
    /// markers, and the right marker.
    fn parts(&self) -> (&'s str, &'s str, &'s str) {
        if self.kind == Kind::Data {
            return ("", self.text, "");
        }
        let inner = &self.text[2..self.text.len() - 2];
        let (left, inner) = inner.split_at(usize::from(inner.starts_with(['-', '+'])));
        let marked = usize::from(inner.ends_with(['-', '+']));
        let (inner, right) = inner.split_at(inner.len() - marked);
        (left, inner, right)
    }

    /// A statement's keyword and the rest of its tag; two empty strings for
    /// every other token.
    fn statement(&self) -> (&'s str, &'s str) {
        if self.kind != Kind::Statement {
            return ("", "");
        }
        let inner = self.parts().1.trim_start();
        inner.split_at(inner.find(|c| !py_is_word(c)).unwrap_or(inner.len()))
    }

    /// The line of the byte at `offset` of the token's text.
    fn line_at(&self, offset: usize) -> usize {
        self.line + line_feeds(&self.text[..offset])
    }

    fn finding(&self, construct: &'static str, detail: impl Into<String>) -> Finding {
        Finding {
            line: self.line,
            construct,
            detail: detail.into(),
        }
    }
}

fn line_feeds(text: &str) -> usize {
    text.matches('\n').count()
}

fn tokenize(source: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut rest = source;
    let mut line = 1;
    while !rest.is_empty() {
        // A tag without an end is a syntax error in both engines: what
        // follows it stays as it is, for minijinja to report.
        let (start, kind, end) = next_tag(rest).unwrap_or((rest.len(), Kind::Data, rest.len()));
        for (kind, text) in [(Kind::Data, &rest[..start]), (kind, &rest[start..end])] {
            if !text.is_empty() {
                tokens.push(Token { kind, text, line });
                line += line_feeds(text);
            }
        }
        rest = &rest[end..];
    }
    tokens
}

/// The first tag, comment or raw block of `text`: start, kind, end.
fn next_tag(text: &str) -> Option<(usize, Kind, usize)> {
    static OPEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{[{%#]").unwrap());
    static RAW: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\{%[-+]?\s*raw\s*[-+]?%\}").unwrap());
    static END_RAW: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\{%[-+]?\s*endraw\s*[-+]?%\}").unwrap());

    let start = OPEN.find(text)?.start();
    let tag = &text[start..];
    let (kind, len) = if let Some(comment) = tag.strip_prefix("{#") {
        (Kind::Comment, comment.find("#}")? + 4)
    } else if tag.starts_with("{{") {
        (Kind::Expression, tag_len(tag, "}}")?)
    } else if let Some(open) = RAW.find(tag) {
        let close = END_RAW.find_at(tag, open.end())?;
        (Kind::Raw, close.end())
    } else {
        (Kind::Statement, tag_len(tag, "%}")?)
    };
    Some((start, kind, start + len))
}

/// The length of the tag `text` starts with. As in both engines' lexers, a
/// `close` in a string literal or in an open bracket does not end the tag:
/// `{{ {"a": {}} }}` is one tag.
fn tag_len(text: &str, close: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut at = 2;
    while at < bytes.len() {
        if depth == 0 && bytes[at..].starts_with(close.as_bytes()) {
            return Some(at + close.len());
        }
        match bytes[at] {
            b'\'' | b'"' => at += literal_len(&bytes[at..])? - 1,
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        at += 1;
    }
    None
}

/// The length of the string literal `bytes` starts with, quotes included.
fn literal_len(bytes: &[u8]) -> Option<usize> {
    let mut at = 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            byte if byte == bytes[0] => return Some(at + 1),
            _ => at += 1,
        }
    }
    None
}

/// `code` with every byte of its string literals replaced by `"`: a search
/// in the result finds code only, at the offsets of `code`.
fn mask_literals(code: &str) -> String {
    let mut masked = String::with_capacity(code.len());
    let mut rest = code;
    while let Some(start) = rest.find(['\'', '"']) {
        let len = literal_len(&rest.as_bytes()[start..]).unwrap_or(rest.len() - start);
        masked.push_str(&rest[..start]);
        masked.push_str(&"\"".repeat(len));
        rest = &rest[start + len..];
    }
    masked + rest
}

/// The offset of the first of `stops` in `masked` that is outside every
/// bracket, or the length of `masked`.
fn find_top_level(masked: &str, stops: &[u8]) -> usize {
    let mut depth = 0usize;
    for (at, byte) in masked.bytes().enumerate() {
        match byte {
            _ if depth == 0 && stops.contains(&byte) => return at,
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    masked.len()
}

/// `{{ CALL }}` in place of `replaced`, with the line feeds of `replaced`
/// that CALL does not hold written before the closing delimiter.
fn call_tag(left: &str, call: &str, right: &str, replaced: &str) -> String {
    let padding = "\n".repeat(line_feeds(replaced).saturating_sub(line_feeds(call)));
    format!("{{{{{left} {call}{padding} {right}}}}}")
}

/// `{% trans %}…{% endtrans %}` as a call to `_sphinx_trans`, or to
/// `_sphinx_ntrans` when it holds a `{% pluralize %}`: the message, then the
/// variables as keywords (`jinja2/ext.py:355-587`, old-style gettext).
///
/// A tag of the group whose own syntax is wrong (`{% trans a b %}`,
/// `{% endtrans x %}`) stays in the text: minijinja has no such statement
/// and reports it, as Jinja2 does, as a syntax error of its line.
pub(crate) fn rewrite_trans(source: &str) -> Result<String, Finding> {
    let tokens = tokenize(source);
    let mut out = String::with_capacity(source.len());
    let mut at = 0;
    while at < tokens.len() {
        if tokens[at].statement().0 == "trans" {
            if let Some((call, end)) = trans_call(&tokens, at)? {
                let replaced: String = tokens[at..=end].iter().map(|token| token.text).collect();
                let (left, right) = (tokens[at].parts().0, tokens[end].parts().2);
                out.push_str(&call_tag(left, &call, right, &replaced));
                at = end + 1;
                continue;
            }
        }
        out.push_str(tokens[at].text);
        at += 1;
    }
    Ok(out)
}

/// What a `{% trans … %}` tag declares.
struct TransHeader {
    context: Option<String>,
    trimmed: bool,
    /// Name and expression, in declaration order.
    variables: Vec<(String, String)>,
}

/// `None` where Jinja2 finds a syntax error (`jinja2/ext.py:355-416`).
fn trans_header(args: &str) -> Option<TransHeader> {
    let masked = mask_literals(args);
    let skip_space = |at: usize| masked.len() - masked[at..].trim_start().len();
    let next_is = |at: usize, text: &str| masked[at..].starts_with(text);

    let mut at = skip_space(0);
    let mut context = None;
    if next_is(at, "\"") {
        let len = literal_len(&args.as_bytes()[at..])?;
        context = Some(args[at..at + len].to_string());
        at = skip_space(at + len);
    }
    let mut trimmed = None;
    let mut variables: Vec<(String, String)> = Vec::new();
    while at < masked.len() {
        if !variables.is_empty() {
            if !next_is(at, ",") {
                return None;
            }
            at = skip_space(at + 1);
        }
        if next_is(at, ":") {
            if skip_space(at + 1) < masked.len() {
                return None;
            }
            break;
        }
        let name = leading_name(&masked[at..])?;
        if variables.iter().any(|(declared, _)| declared == name) {
            return None;
        }
        at = skip_space(at + name.len());
        if next_is(at, "=") && !next_is(at, "==") {
            let end = at + 1 + find_top_level(&masked[at + 1..], b",:");
            let expression = args[at + 1..end].trim();
            if expression.is_empty() {
                return None;
            }
            variables.push((name.to_string(), expression.to_string()));
            at = end;
        } else if trimmed.is_none() && matches!(name, "trimmed" | "notrimmed") {
            trimmed = Some(name == "trimmed");
        } else {
            variables.push((name.to_string(), name.to_string()));
        }
    }
    Some(TransHeader {
        context,
        trimmed: trimmed.unwrap_or(false),
        variables,
    })
}

/// The identifier `text` starts with.
fn leading_name(text: &str) -> Option<&str> {
    let end = text.find(|c| !py_is_word(c)).unwrap_or(text.len());
    let name = &text[..end];
    (!name.is_empty() && !name.starts_with(char::is_numeric)).then_some(name)
}

/// The whole of `text`, spaces around it aside, when it is one identifier.
fn only_name(text: &str) -> Option<&str> {
    let text = text.trim();
    leading_name(text).filter(|name| name.len() == text.len())
}

/// The call that replaces the group opened by the token at `open`, and the
/// index of its `{% endtrans %}`. `None`: a tag of the group has a syntax
/// error of its own.
fn trans_call(tokens: &[Token], open: usize) -> Result<Option<(String, usize)>, Finding> {
    let opening = &tokens[open];
    let Some(header) = trans_header(opening.statement().1) else {
        return Ok(None);
    };
    let mut variables = header.variables;
    let mut referenced: Vec<&str> = Vec::new();
    let mut singular = String::new();
    // The plural message, once `{% pluralize %}` is met, and its count.
    let mut plural: Option<String> = None;
    let mut count = variables.first().map(|(_, expression)| expression.clone());

    let mut at = open + 1;
    let end = loop {
        let Some(token) = tokens.get(at) else {
            return Err(opening.finding(MALFORMED_TRANS, "unclosed trans block"));
        };
        let message = plural.as_mut().unwrap_or(&mut singular);
        match token.kind {
            Kind::Data => {
                let mut text = token.text;
                if tokens[at - 1].parts().2 == "-" {
                    text = text.trim_start_matches(py_isspace);
                }
                if tokens.get(at + 1).is_some_and(|next| next.parts().0 == "-") {
                    text = text.trim_end_matches(py_isspace);
                }
                message.push_str(&text.replace('%', "%%"));
            }
            Kind::Raw => message.push_str(&raw_content(token.text).replace('%', "%%")),
            Kind::Comment => {}
            Kind::Expression => {
                let Some(name) = only_name(token.parts().1) else {
                    return Err(token.finding(MALFORMED_TRANS, "expression in a trans body"));
                };
                referenced.push(name);
                message.push_str(&format!("%({name})s"));
            }
            Kind::Statement => match token.statement() {
                ("endtrans", args) => {
                    if !args.trim().is_empty() {
                        return Ok(None);
                    }
                    break at;
                }
                ("pluralize", args) if plural.is_none() => {
                    if let Some(name) = only_name(args) {
                        let declared = variables.iter().find(|(declared, _)| declared == name);
                        let Some((_, expression)) = declared else {
                            return Err(
                                token.finding(MALFORMED_TRANS, "unknown variable for pluralize")
                            );
                        };
                        count = Some(expression.clone());
                    } else if !args.trim().is_empty() {
                        return Ok(None);
                    } else if count.is_none() {
                        // No variable is declared: the singular's first one.
                        count = referenced.first().map(ToString::to_string);
                    }
                    plural = Some(String::new());
                }
                _ => {
                    return Err(token.finding(MALFORMED_TRANS, "control structure in a trans body"));
                }
            },
        }
        at += 1;
    };

    for name in &referenced {
        if !variables.iter().any(|(declared, _)| declared == name) {
            variables.push((name.to_string(), name.to_string()));
        }
    }
    let literal = |message: &str| {
        let mut message = message.to_string();
        if header.trimmed {
            message = trim_message(&message);
        }
        if referenced.is_empty() {
            message = message.replace("%%", "%");
        }
        string_literal(&message)
    };
    let mut call = match (&plural, count) {
        (None, _) => format!("_sphinx_trans({}", literal(&singular)),
        (Some(plural), Some(count)) => format!(
            "_sphinx_ntrans({}, {}, ({})",
            literal(&singular),
            literal(plural),
            on_one_line(&count)
        ),
        (Some(_), None) => {
            return Err(opening.finding(MALFORMED_TRANS, "pluralize without variables"));
        }
    };
    if let Some(context) = header.context {
        return Err(opening.finding(TRANS_CONTEXT, context));
    }
    for (name, expression) in &variables {
        call.push_str(&format!(", {name}=({expression})"));
    }
    call.push(')');
    Ok(Some((call, end)))
}

/// The text a raw block prints: what is between its two tags, stripped where
/// their inner markers say so.
fn raw_content(raw: &str) -> &str {
    let start = raw.find("%}").map_or(0, |at| at + 2);
    let end = raw.rfind("{%").unwrap_or(raw.len());
    let mut content = &raw[start..end];
    if raw[..start].ends_with("-%}") {
        content = content.trim_start_matches(py_isspace);
    }
    if raw[end..].starts_with("{%-") {
        content = content.trim_end_matches(py_isspace);
    }
    content
}

/// `trimmed`: the message stripped, each line end with the white space
/// around it one space (`jinja2/ext.py:477-478`).
fn trim_message(message: &str) -> String {
    static LINE_END: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\s\x1c-\x1f]*\n[\s\x1c-\x1f]*").unwrap());
    LINE_END
        .replace_all(message.trim_matches(py_isspace), " ")
        .into_owned()
}

fn string_literal(text: &str) -> String {
    let mut literal = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => literal.push_str("\\\\"),
            '"' => literal.push_str("\\\""),
            '\n' => literal.push_str("\\n"),
            '\r' => literal.push_str("\\r"),
            '\t' => literal.push_str("\\t"),
            c => literal.push(c),
        }
    }
    literal.push('"');
    literal
}

/// The same expression without a line feed. The count of a plural is written
/// twice, and its second copy may not move the lines after it.
fn on_one_line(expression: &str) -> String {
    let masked = mask_literals(expression);
    expression
        .char_indices()
        .map(|(at, c)| match (c, masked.as_bytes()[at]) {
            ('\n', b'\n') => " ".to_string(),
            ('\n', _) => "\\n".to_string(),
            (c, _) => c.to_string(),
        })
        .collect()
}

/// A `{% macro %}` or `{% call %}` with its body.
struct Region<'s> {
    /// The index of the opening tag.
    open: usize,
    /// The index of the closing tag; `None` where it is missing or malformed,
    /// a syntax error in both engines.
    close: Option<usize>,
    /// The region around this one.
    parent: Option<usize>,
    /// Name and parameter list; `None` for a `{% call %}` and for a macro tag
    /// without them.
    signature: Option<(&'s str, &'s str)>,
    is_call: bool,
    holds_block: bool,
}

impl Region<'_> {
    /// The name of a macro that becomes a block.
    fn block_name(&self) -> Option<&str> {
        let (name, parameters) = self.signature?;
        (self.holds_block && self.close.is_some() && parameters.is_empty()).then_some(name)
    }
}

/// The macros and calls of a template in source order, and for each token
/// the innermost region whose body holds it.
fn regions<'s>(tokens: &[Token<'s>]) -> (Vec<Region<'s>>, Vec<Option<usize>>) {
    let mut regions: Vec<Region> = Vec::new();
    let mut enclosing = Vec::with_capacity(tokens.len());
    let mut current: Option<usize> = None;
    for (at, token) in tokens.iter().enumerate() {
        let (name, args) = token.statement();
        if let ("endmacro" | "endcall", Some(index)) = (name, current) {
            if regions[index].is_call == (name == "endcall") {
                regions[index].close = args.trim().is_empty().then_some(at);
                current = regions[index].parent;
            }
        }
        enclosing.push(current);
        match name {
            "macro" | "call" => {
                regions.push(Region {
                    open: at,
                    close: None,
                    parent: current,
                    signature: if name == "macro" {
                        macro_signature(args)
                    } else {
                        None
                    },
                    is_call: name == "call",
                    holds_block: false,
                });
                current = Some(regions.len() - 1);
            }
            "block" => {
                let mut around = current;
                while let Some(index) = around {
                    regions[index].holds_block = true;
                    around = regions[index].parent;
                }
            }
            _ => {}
        }
    }
    (regions, enclosing)
}

/// Name and parameter list, trimmed, of a `{% macro NAME(…) %}` tag.
fn macro_signature(args: &str) -> Option<(&str, &str)> {
    let args = args.trim();
    let name = leading_name(args)?;
    let parameters = args[name.len()..].trim_start();
    let parameters = parameters.strip_prefix('(')?.strip_suffix(')')?;
    Some((name, parameters.trim()))
}

/// The macros of a template that hold a `{% block %}`, in source order.
pub(crate) fn block_macro_names(source: &str) -> Vec<String> {
    let (regions, _) = regions(&tokenize(source));
    regions
        .iter()
        .filter(|region| region.holds_block)
        .filter_map(|region| region.signature)
        .map(|(name, _)| name.to_string())
        .collect()
}

/// The names the tags of a template bind: `from`, `set`, `with`, `for`,
/// `macro` and `call`, whose parameters are names too. Other words of the
/// tags are among them, but none of a string.
pub(crate) fn bound_names(source: &str) -> Vec<String> {
    let tokens = tokenize(source);
    let bound = tokens.iter().flat_map(|token| {
        let (name, args) = token.statement();
        let masked = mask_literals(args);
        let bound = match name {
            "from" => masked.find("import").map_or("", |at| &masked[at..]),
            "set" => &masked[..find_top_level(&masked, b"=")],
            "with" | "for" | "macro" | "call" => &masked,
            _ => "",
        };
        let words = bound.split(|c| !py_is_word(c));
        words.map(str::to_string).collect::<Vec<_>>()
    });
    bound.filter(|name| !name.is_empty()).collect()
}

/// A macro without parameters that holds blocks becomes a block parked in a
/// dead branch, and its call sites become calls to that block:
///
/// ```text
/// {% macro NAME() %}…{% endmacro %} → {% if false %}{% block __m_NAME %}…{% endblock %}{% endif %}
/// {{ NAME() }}                      → {{ self.__m_NAME() }}
/// ```
///
/// minijinja registers a block even in a branch that never runs, and
/// `self.NAME()` outside a macro renders its most-derived override. In a
/// macro `self` has no blocks, hence the constructs that end in `Err`. Call
/// sites are matched by name: `reserved`, `block_macros` and
/// the block-holding macros of this file. Such a name is reserved: a file
/// defines it once, as the macro that becomes a block, and uses it only in
/// calls without arguments.
pub(crate) fn macro_to_block(
    source: &str,
    block_macros: &[String],
    reserved: &[&str],
) -> Result<String, Finding> {
    let tokens = tokenize(source);
    let (regions, enclosing) = regions(&tokens);
    let names: BTreeSet<&str> = reserved
        .iter()
        .copied()
        .chain(block_macros.iter().map(String::as_str))
        .chain(
            regions
                .iter()
                .filter(|region| region.holds_block)
                .filter_map(|region| Some(region.signature?.0)),
        )
        .collect();
    let computed = extends_target(source) == Extends::Computed;
    check_macros(
        &tokens,
        &regions,
        &enclosing,
        &names,
        block_macros,
        reserved,
        computed,
    )?;

    let mut texts: Vec<String> = tokens
        .iter()
        .map(|token| rewrite_call_sites(token, &names))
        .collect();
    for region in &regions {
        let (Some(name), Some(close)) = (region.block_name(), region.close) else {
            continue;
        };
        let (left, _, right) = tokens[region.open].parts();
        let padding = "\n".repeat(line_feeds(tokens[region.open].text));
        texts[region.open] =
            format!("{{%{left} if false %}}{{% block __m_{name}{padding} {right}%}}");
        let (left, _, right) = tokens[close].parts();
        let padding = "\n".repeat(line_feeds(tokens[close].text));
        texts[close] = format!("{{%{left} endblock %}}{{% endif{padding} {right}%}}");
    }
    Ok(texts.concat())
}

/// What [`macro_to_block`] cannot rewrite: a macro, a call, or a use of one
/// of `names`, of which the templates this one extends define `inherited`;
/// `computed`: which one it extends is known only when it runs.
/// The first outermost macro or call with a finding decides (a tag outside
/// them counts as one), and in it the order of the checks, then the
/// source order.
fn check_macros(
    tokens: &[Token],
    regions: &[Region],
    enclosing: &[Option<usize>],
    names: &BTreeSet<&str>,
    inherited: &[String],
    reserved: &[&str],
    computed: bool,
) -> Result<(), Finding> {
    let extends = tokens.iter().any(|token| token.statement().0 == "extends");
    // The regions around a token, innermost first.
    let around = |at: usize| {
        std::iter::successors(enclosing[at], |&index| regions[index].parent)
            .map(|index| &regions[index])
    };
    let outermost = |at: usize| around(at).last().map_or(at, |region| region.open);

    let mut findings: Vec<((usize, u8), Finding)> = Vec::new();
    let mut defined = BTreeSet::new();
    for region in regions {
        let Some((name, parameters)) = region.signature else {
            continue;
        };
        let token = &tokens[region.open];
        let plain_block_macro = region.holds_block && parameters.is_empty();
        let is_first = defined.insert(name);
        let is_inherited = inherited.iter().any(|macro_name| macro_name == name);
        if reserved.contains(&name) && (extends || !plain_block_macro) {
            let finding = token.finding(RESERVED_MACRO_NAME, format!("macro {name}"));
            findings.push(((outermost(region.open), 1), finding));
        } else if is_inherited || (!is_first && names.contains(name)) {
            let finding = token.finding(BLOCK_MACRO_REDEFINED, format!("macro {name}"));
            findings.push(((outermost(region.open), 2), finding));
        } else if region.holds_block && !parameters.is_empty() {
            let finding = token.finding(BLOCK_IN_MACRO_WITH_ARGS, format!("macro {name}"));
            findings.push(((outermost(region.open), 3), finding));
        } else if region.holds_block && computed {
            let construct = BLOCK_MACRO_UNDER_COMPUTED_EXTENDS;
            let finding = token.finding(construct, format!("macro {name}"));
            findings.push(((outermost(region.open), 3), finding));
        }
    }
    for (at, token) in tokens.iter().enumerate() {
        if token.statement().0 == "block" && around(at).any(|region| region.is_call) {
            let finding = token.finding(BLOCK_IN_CALL_BODY, block_tag(token));
            findings.push(((outermost(at), 4), finding));
        }
        let in_macro = around(at).any(|region| region.block_name().is_none());
        for used in name_uses(token, names) {
            let (rank, construct, detail) = match used.call_end {
                Some(_) if !in_macro => continue,
                Some(_) => (5, BLOCK_MACRO_CALLED_IN_MACRO, format!("{}()", used.name)),
                None => (6, BLOCK_MACRO_NAME_USED, used.name.to_string()),
            };
            let finding = Finding {
                line: token.line_at(used.start),
                construct,
                detail,
            };
            findings.push(((outermost(at), rank), finding));
        }
    }
    // The first of equal keys: source order.
    match findings.into_iter().min_by_key(|(key, _)| *key) {
        Some((_, finding)) => Err(finding),
        None => Ok(()),
    }
}

/// `block NAME` of a `{% block NAME … %}` tag.
fn block_tag(token: &Token) -> String {
    let name = token.statement().1.split_whitespace().next();
    format!("block {}", name.unwrap_or_default())
}

/// A name of *names* in a tag, with the offset it starts at.
struct NameUse<'s> {
    name: &'s str,
    start: usize,
    /// Where the call `NAME()` ends, when this is one that is rewritten.
    call_end: Option<usize>,
}

/// The uses of `names` as a variable or a function in a tag. Not one: a name
/// in a string literal, of an attribute, of a filter or a test, and the name
/// a `macro` or `block` tag or its end tag gives. Calls in a `macro` or
/// `call` tag are not rewritten.
fn name_uses<'s>(token: &Token<'s>, names: &BTreeSet<&str>) -> Vec<NameUse<'s>> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\w+").unwrap());
    static NO_ARGUMENTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\(\s*\)").unwrap());
    static OTHER_NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:[.|]|\bis(?:\s+not)?)\s*$").unwrap());

    if !matches!(token.kind, Kind::Expression | Kind::Statement) {
        return Vec::new();
    }
    let keyword = token.statement().0;
    // The keyword is no name; the word after these is a macro's or a filter's.
    let skipped = match keyword {
        "block" | "endblock" | "endmacro" => return Vec::new(),
        "macro" | "filter" => 2,
        _ => usize::from(!keyword.is_empty()),
    };
    let masked = mask_literals(token.text);
    WORD.find_iter(&masked)
        .skip(skipped)
        .filter(|word| names.contains(word.as_str()))
        .filter(|word| !OTHER_NAME.is_match(&masked[..word.start()]))
        .map(|word| NameUse {
            name: &token.text[word.range()],
            start: word.start(),
            call_end: NO_ARGUMENTS
                .find(&masked[word.end()..])
                .filter(|_| !matches!(keyword, "macro" | "call"))
                .map(|arguments| word.end() + arguments.end()),
        })
        .collect()
}

fn rewrite_call_sites(token: &Token, names: &BTreeSet<&str>) -> String {
    let mut out = String::with_capacity(token.text.len());
    let mut copied = 0;
    for used in name_uses(token, names) {
        let Some(end) = used.call_end else { continue };
        out.push_str(&token.text[copied..used.start]);
        let padding = "\n".repeat(line_feeds(&token.text[used.start..end]));
        out.push_str(&format!("self.__m_{}({padding})", used.name));
        copied = end;
    }
    out + &token.text[copied..]
}

/// The statements that have an `end…` tag, `set` aside.
const PAIRED: [&str; 9] = [
    "autoescape",
    "block",
    "call",
    "filter",
    "for",
    "if",
    "macro",
    "trans",
    "with",
];

/// `{% set NAME %}…{% endset %}`, as against `{% set NAME = … %}`.
fn is_set_capture(token: &Token) -> bool {
    let (name, args) = token.statement();
    let masked = mask_literals(args);
    name == "set" && find_top_level(&masked, b"=") == masked.len()
}

/// Whether a statement has a body, up to its end tag.
fn opens_body(token: &Token) -> bool {
    PAIRED.contains(&token.statement().0) || is_set_capture(token)
}

fn closes_body(token: &Token) -> bool {
    let opener = token.statement().0.strip_prefix("end");
    opener.is_some_and(|name| name == "set" || PAIRED.contains(&name))
}

/// The parent a template names: a literal when its one `{% extends %}` tag
/// stands outside every other tag pair and holds one string.
pub(crate) fn extends_target(source: &str) -> Extends {
    let mut target = Extends::None;
    let mut depth = 0usize;
    for token in &tokenize(source) {
        let (name, args) = token.statement();
        if name == "extends" {
            target = match (target, literal_name(args.trim())) {
                (Extends::None, Some(name)) if depth == 0 => Extends::Literal(name),
                _ => Extends::Computed,
            };
        } else if opens_body(token) {
            depth += 1;
        } else if closes_body(token) {
            depth = depth.saturating_sub(1);
        }
    }
    target
}

/// The value of `code` when it is one string literal. A literal with an
/// escape other than of a quote or a backslash is no template name.
fn literal_name(code: &str) -> Option<String> {
    if !code.starts_with(['\'', '"']) || literal_len(code.as_bytes()) != Some(code.len()) {
        return None;
    }
    let mut name = String::new();
    let mut chars = code[1..code.len() - 1].chars();
    while let Some(c) = chars.next() {
        name.push(match c {
            '\\' => chars.next().filter(|c| matches!(c, '\\' | '\'' | '"'))?,
            c => c,
        });
    }
    Some(name)
}

/// `{% include EXPR [ignore missing] without context %}` as a call to
/// `_sphinx_include_without_context` (`jinja2/parser.py:345-355`). minijinja
/// parses the words and gives the included template the context all the same.
pub(crate) fn rewrite_include_without_context(source: &str) -> String {
    static WITHOUT_CONTEXT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)^(.*?)(\bignore\s+missing\s+)?\bwithout\s+context\s*$").unwrap()
    });

    let include = |token: &Token| -> Option<String> {
        let (name, args) = token.statement();
        if name != "include" {
            return None;
        }
        let masked = mask_literals(args);
        let captures = WITHOUT_CONTEXT.captures(&masked)?;
        let expression = args[captures.get(1)?.range()].trim();
        // `a, b` and `a=b` are no expression, but would read as arguments.
        let code = ["==", "!=", "<=", ">="]
            .iter()
            .fold(mask_literals(expression), |code, operator| {
                code.replace(operator, "  ")
            });
        if expression.is_empty() || find_top_level(&code, b",=") < code.len() {
            return None;
        }
        let ignore_missing = if captures.get(2).is_some() {
            ", ignore_missing=true"
        } else {
            ""
        };
        let call = format!("_sphinx_include_without_context({expression}{ignore_missing})");
        let (left, _, right) = token.parts();
        Some(call_tag(left, &call, right, token.text))
    };
    tokenize(source)
        .iter()
        .map(|token| include(token).unwrap_or_else(|| token.text.to_string()))
        .collect()
}

/// The template of each `{% from EXPR import NAMES %}` and `{% import EXPR as
/// NAME %}` as `_sphinx_import_guard((EXPR), LINE, "NAME", …)`, without names
/// for the second form: a call that returns `EXPR` and reports the macros
/// [`macro_to_block`] took from that template. A tag without a template or a
/// name stays as it is, for minijinja to report.
///
/// In front of the tag, with its left whitespace mark, stands a copy of the
/// expression that never runs: `{% if false %}{{ EXPR }}{% endif %}`. A macro
/// of minijinja holds the outer names it finds in its body, and it does not
/// look for them in an import tag.
pub(crate) fn rewrite_import_guard(source: &str) -> String {
    let guarded = |token: &Token| -> Option<String> {
        let (keyword, args) = token.statement();
        let masked = mask_literals(args);
        let (end, names) = match keyword {
            "from" => {
                let end = find_keyword(&masked, "import")?;
                (end, imported_names(&masked[end + "import".len()..])?)
            }
            "import" => (find_keyword(&masked, "as")?, Vec::new()),
            _ => return None,
        };
        // `a, b` is no expression, but would be one in the brackets.
        if args[..end].trim().is_empty() || find_top_level(&masked[..end], b",") < end {
            return None;
        }
        let expression = args[..end].trim_matches([' ', '\t']);
        let names: String = names.iter().map(|name| format!(", \"{name}\"")).collect();
        let start = token.text.find(keyword)? + keyword.len();
        let (before, after) = (&token.text[..start], &token.text[start + end..]);
        let copy = on_one_line(expression.trim());
        // The error of one that does not compile has its line in the tag only.
        let (open, before) = if Environment::empty().compile_expression(&copy).is_ok() {
            let (left, ..) = token.parts();
            let open = format!("{{%{left} if false %}}{{{{ {copy} }}}}{{% endif %}}{{%");
            (open, &before[2 + left.len()..])
        } else {
            (String::new(), before)
        };
        Some(format!(
            "{open}{before} _sphinx_import_guard(({expression}), {}{names}) {after}",
            token.line
        ))
    };
    tokenize(source)
        .iter()
        .map(|token| guarded(token).unwrap_or_else(|| token.text.to_string()))
        .collect()
}

/// The offset in `masked` of the word `keyword` that ends an expression: one
/// outside every bracket that names no attribute. `None` after a bracket
/// that closes none.
fn find_keyword(masked: &str, keyword: &str) -> Option<usize> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\w+").unwrap());

    let depth = |code: &str| {
        code.bytes().try_fold(0usize, |depth, byte| match byte {
            b'(' | b'[' | b'{' => Some(depth + 1),
            b')' | b']' | b'}' => depth.checked_sub(1),
            _ => Some(depth),
        })
    };
    let mut words = WORD.find_iter(masked).filter(|word| {
        let before = &masked[..word.start()];
        word.as_str() == keyword && depth(before) == Some(0) && !before.trim_end().ends_with('.')
    });
    words.next().map(|word| word.start())
}

/// The names a `{% from %}` tag imports, each before its `as`; `None` where
/// `list`, what follows `import`, is no list of names.
fn imported_names(list: &str) -> Option<Vec<&str>> {
    static CONTEXT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\bwith(?:out)?\s+context\s*$").unwrap());

    let end = CONTEXT
        .find(list)
        .map_or(list.len(), |marker| marker.start());
    let list = list[..end].trim();
    let names = list.strip_suffix(',').unwrap_or(list).split(',');
    names.map(|name| leading_name(name.trim_start())).collect()
}

/// The first call `self.NAME(` of a block in a tag: its line, and the name
/// as the template writes it, before [`macro_to_block`].
fn block_call(token: &Token) -> Option<(usize, String)> {
    static SELF_CALL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\bself\s*\.\s*(\w+)\s*\(").unwrap());

    if !matches!(token.kind, Kind::Expression | Kind::Statement) {
        return None;
    }
    let masked = mask_literals(token.text);
    let call = SELF_CALL.captures_iter(&masked).find(|call| {
        let before = call.get(0).map_or(0, |call| call.start());
        !masked[..before].trim_end().ends_with('.')
    })?;
    let name = call.get(1)?;
    let written = name.as_str();
    Some((
        token.line_at(name.start()),
        written.strip_prefix("__m_").unwrap_or(written).to_string(),
    ))
}

/// The constructs minijinja accepts, or fails on without naming them, where
/// Jinja2 renders something else: `Err` for the first that is rejected, else
/// the ones to report. A branch that never runs is checked like any other.
pub(crate) fn static_check(source: &str) -> Result<Vec<Finding>, Finding> {
    static FILTER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\|\s*(round|pprint)\b").unwrap());
    static WITH_CONTEXT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\bwith\s+context\s*$").unwrap());

    let tokens = tokenize(source);
    let extends = tokens.iter().any(|token| token.statement().0 == "extends");
    let mut blocks = 0usize;
    // The open set captures, and the open macros and calls, that stand
    // outside every block.
    let mut captures = 0usize;
    let mut macros = 0usize;
    // The open tags of every kind.
    let mut depth = 0usize;
    let mut notices = Vec::new();
    for token in &tokens {
        let (name, args) = token.statement();
        // Outside its blocks an extending template prints nothing, a block
        // call in a statement or a capture included. Jinja2 runs that one and
        // drops only what a `{{ }}` at the top level prints. In a macro
        // `self.NAME()` fails when it runs, and is reported then.
        let block_is_lost = extends
            && blocks == 0
            && macros == 0
            && !(depth == 0 && token.kind == Kind::Expression);
        if opens_body(token) {
            depth += 1;
        } else if closes_body(token) {
            depth = depth.saturating_sub(1);
        }
        match name {
            "do" => return Err(token.finding(DO_STATEMENT, "")),
            "break" | "continue" => return Err(token.finding(LOOP_CONTROL, name)),
            "block" => {
                if extends && captures > 0 && blocks == 0 {
                    return Err(token.finding(BLOCK_IN_SET_CAPTURE, block_tag(token)));
                }
                blocks += 1;
            }
            "endblock" => blocks = blocks.saturating_sub(1),
            "set" if blocks == 0 && is_set_capture(token) => captures += 1,
            "endset" if blocks == 0 => captures = captures.saturating_sub(1),
            "macro" | "call" if blocks == 0 => macros += 1,
            "endmacro" | "endcall" if blocks == 0 => macros = macros.saturating_sub(1),
            "import" | "from" if !WITH_CONTEXT.is_match(&mask_literals(args)) => {
                notices.push(token.finding(IMPORT_WITHOUT_CONTEXT, token.parts().1.trim()));
            }
            _ => {}
        }
        if let Some((line, name)) = block_call(token).filter(|_| block_is_lost) {
            return Err(Finding {
                line,
                construct: BLOCK_CALL_OUTSIDE_BLOCK,
                detail: format!("{name}()"),
            });
        }
        if matches!(token.kind, Kind::Expression | Kind::Statement) {
            let masked = mask_literals(token.text);
            if let Some(filter) = FILTER.captures(&masked).and_then(|found| found.get(1)) {
                return Err(Finding {
                    line: token.line_at(filter.start()),
                    construct: ROUND_OR_PPRINT,
                    detail: filter.as_str().to_string(),
                });
            }
        }
    }
    Ok(notices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vendored;

    const BASIC: &str = "sphinx-9.1.0/themes/basic";
    const ALABASTER: &str = "alabaster-1.0.0";

    /// The vendored templates preprocessing changes: path below `vendor/`,
    /// golden, 1-based lines that differ.
    const GOLDENS: [(&str, &str, &[usize]); 5] = [
        (
            "sphinx-9.1.0/themes/basic/layout.html",
            include_str!("../../../tests/fixtures/jinja_preprocess/basic__layout.html"),
            &[
                16, 36, 38, 73, 115, 147, 168, 173, 183, 184, 185, 189, 190, 191, 201, 204,
            ],
        ),
        (
            "alabaster-1.0.0/layout.html",
            include_str!("../../../tests/fixtures/jinja_preprocess/alabaster__layout.html"),
            &[47],
        ),
        (
            "sphinx-9.1.0/themes/basic/search.html",
            include_str!("../../../tests/fixtures/jinja_preprocess/basic__search.html"),
            &[20, 21, 28, 29],
        ),
        (
            "sphinx-9.1.0/themes/basic/opensearch.xml",
            include_str!("../../../tests/fixtures/jinja_preprocess/basic__opensearch.xml"),
            &[4],
        ),
        (
            "sphinx-9.1.0/themes/basic/genindex-single.html",
            include_str!("../../../tests/fixtures/jinja_preprocess/basic__genindex-single.html"),
            &[26],
        ),
    ];

    #[derive(serde::Deserialize)]
    struct Units {
        rows: Vec<Row>,
    }

    /// One case of `units.json`: `text` with `notices`, or `error`.
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Row {
        name: String,
        source: String,
        block_macros: Vec<String>,
        text: Option<String>,
        notices: Option<Vec<RowFinding>>,
        error: Option<RowFinding>,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct RowFinding {
        line: usize,
        construct: String,
        detail: Option<String>,
    }

    impl RowFinding {
        /// A row without a `detail` does not pin it.
        fn matches(&self, finding: &Finding) -> bool {
            self.line == finding.line
                && self.construct == finding.construct
                && self
                    .detail
                    .as_ref()
                    .is_none_or(|detail| *detail == finding.detail)
        }
    }

    impl Row {
        fn matches(&self, actual: &Result<Preprocessed, Finding>) -> bool {
            match (actual, &self.text, &self.notices, &self.error) {
                (Ok(actual), Some(text), Some(notices), None) => {
                    actual.text == *text
                        && actual.notices.len() == notices.len()
                        && notices
                            .iter()
                            .zip(&actual.notices)
                            .all(|(row, notice)| row.matches(notice))
                }
                (Err(finding), None, None, Some(error)) => error.matches(finding),
                _ => false,
            }
        }
    }

    fn unit_rows() -> Vec<Row> {
        let units: Units = serde_json::from_str(include_str!(
            "../../../tests/fixtures/jinja_preprocess/units.json"
        ))
        .expect("units.json parses");
        assert_eq!(units.rows.len(), 92);
        units.rows
    }

    fn vendored_text(path: &str) -> &'static str {
        vendored::text(path).unwrap_or_else(|| panic!("{path} is not vendored text"))
    }

    fn vendored_templates() -> Vec<(&'static str, &'static str)> {
        let templates: Vec<_> = [BASIC, ALABASTER]
            .into_iter()
            .flat_map(vendored::under)
            .map(|file| file.path)
            .filter(|path| {
                [".html", ".xml", ".jinja", "_t"]
                    .iter()
                    .any(|suffix| path.ends_with(suffix))
            })
            .map(|path| (path, vendored_text(path)))
            .collect();
        assert_eq!(templates.len(), 24);
        templates
    }

    #[test]
    fn goldens_differ_from_vendored_only_at_the_listed_lines() {
        for (path, golden, changed) in GOLDENS {
            let source: Vec<_> = vendored_text(path).split('\n').collect();
            let golden: Vec<_> = golden.split('\n').collect();
            assert_eq!(source.len(), golden.len(), "{path}");
            let differing: Vec<_> = (1..=source.len())
                .filter(|line| source[line - 1] != golden[line - 1])
                .collect();
            assert_eq!(differing, changed, "{path}");
        }
    }

    #[test]
    fn vendored_templates_preprocess_to_goldens() {
        let mut unchanged = 0;
        for (path, source) in vendored_templates() {
            let golden = GOLDENS.iter().find(|golden| golden.0 == path);
            unchanged += usize::from(golden.is_none());
            let expected = golden.map_or(source, |golden| golden.1);
            let actual = preprocess(source, &[], &DEFAULT_BLOCK_MACROS)
                .unwrap_or_else(|err| panic!("{path}: {err:?}"));
            assert_eq!(actual.text, expected, "{path}");
            assert_eq!(actual.notices, [], "{path}");
        }
        assert_eq!(unchanged, 19);
    }

    #[test]
    fn preprocess_unit_rows() {
        let mismatches: Vec<_> = unit_rows()
            .iter()
            .filter_map(|row| {
                let actual = preprocess(&row.source, &row.block_macros, &DEFAULT_BLOCK_MACROS);
                (!row.matches(&actual)).then(|| format!("{}: {actual:?}", row.name))
            })
            .collect();
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    #[test]
    fn preprocess_keeps_line_numbers() {
        let line_feeds = |text: &str| text.matches('\n').count();
        for (path, source) in vendored_templates() {
            let text = preprocess(source, &[], &DEFAULT_BLOCK_MACROS).unwrap().text;
            assert_eq!(
                line_feeds(&text),
                line_feeds(&normalize_newlines(source)),
                "{path}"
            );
        }
        for row in unit_rows().iter().filter(|row| row.text.is_some()) {
            let text = preprocess(&row.source, &row.block_macros, &DEFAULT_BLOCK_MACROS)
                .unwrap()
                .text;
            assert_eq!(
                line_feeds(&text),
                line_feeds(&normalize_newlines(&row.source)),
                "{}",
                row.name
            );
        }
        // Tags and expressions that hold line feeds themselves.
        for source in [
            "{% macro\nm(\n)\n%}{% block b %}{% endblock %}{%\nendmacro\n%}{{ m(\n) }}",
            "{% trans\nn=f(1,\n\"a\nb\")\n%}x\n{% pluralize\nn %}y{% endtrans\n%}",
            "{% include\n[\"a\",\n\"b\"]\nignore\nmissing\nwithout\ncontext\n%}",
        ] {
            let text = preprocess(source, &[], &DEFAULT_BLOCK_MACROS).unwrap().text;
            assert_ne!(text, source);
            assert_eq!(line_feeds(&text), line_feeds(source), "{text}");
        }
    }

    #[test]
    fn normalize_newlines_folds_cr_and_crlf() {
        assert_eq!(normalize_newlines("a\r\nb\rc\n"), "a\nb\nc\n");
        assert_eq!(normalize_newlines("x\r"), "x\n");
        assert_eq!(normalize_newlines("y\n"), "y\n");
    }

    #[test]
    fn extends_target_rows() {
        let literal = |name: &str| Extends::Literal(name.to_string());
        for (source, expected) in [
            ("{% extends \"base.html\" %}", literal("base.html")),
            ("{%- extends '!layout.html' -%}", literal("!layout.html")),
            (
                vendored_text("sphinx-9.1.0/themes/basic/genindex-single.html"),
                literal("layout.html"),
            ),
            (
                vendored_text("alabaster-1.0.0/layout.html"),
                literal("basic/layout.html"),
            ),
            ("{% extends name %}", Extends::Computed),
            ("{% extends \"a\" if x else \"b\" %}", Extends::Computed),
            (
                "{% if x %}{% extends \"a\" %}{% else %}{% extends \"b\" %}{% endif %}",
                Extends::Computed,
            ),
            ("<p/>", Extends::None),
            ("{# {% extends \"x\" %} #}", Extends::None),
        ] {
            assert_eq!(extends_target(source), expected, "{source}");
        }
    }

    #[test]
    fn block_macro_names_rows() {
        for (source, expected) in [
            (
                vendored_text("sphinx-9.1.0/themes/basic/layout.html"),
                &["relbar", "sidebar"][..],
            ),
            (vendored_text("alabaster-1.0.0/layout.html"), &[]),
            (
                vendored_text("sphinx-9.1.0/themes/basic/genindex.html"),
                &[],
            ),
            (
                "{% macro m(x) %}{% block b %}{% endblock %}{% endmacro %}",
                &["m"],
            ),
        ] {
            assert_eq!(block_macro_names(source), expected, "{source}");
        }
    }

    /// Jinja2 prints `a[]b`: the included template sees no context.
    /// minijinja ignores `without context` and prints `a[3]b`.
    #[test]
    fn include_without_context_renders_as_jinja2() {
        use crate::html::jinja::{CompatEnv, LoadError, TemplateSource, TemplateText};

        struct Included;
        impl TemplateSource for Included {
            fn load(&self, name: &str) -> Result<Option<TemplateText>, LoadError> {
                Ok((name == "i").then(|| TemplateText {
                    text: "[{{ n }}]".to_string(),
                    block_macros: Vec::new(),
                }))
            }

            fn inherited_block_macros(&self, _name: &str, _text: &str) -> Vec<String> {
                Vec::new()
            }
        }
        let rendered = CompatEnv::new(std::sync::Arc::new(Included))
            .render_string(
                "a{% include \"i\" without context %}b",
                minijinja::context! { n => 3 },
            )
            .unwrap();
        assert_eq!(rendered.text, "a[]b");
    }

    #[test]
    fn import_guards_keep_the_line_count() {
        let text = |source: &str| preprocess(source, &[], &DEFAULT_BLOCK_MACROS).unwrap().text;
        for (source, expected) in [
            (
                "a\n{%- from \"m.html\"\n import box as b, c -%}\nz",
                "a\n{%- if false %}{{ \"m.html\" }}{% endif %}\
                 {% from _sphinx_import_guard((\"m.html\"\n), 2, \"box\", \"c\") import box as \
                 b, c -%}\nz",
            ),
            (
                "{% import x ~ \".html\" as m with context %}",
                "{% if false %}{{ x ~ \".html\" }}{% endif %}\
                 {% import _sphinx_import_guard((x ~ \".html\"), 1) as m with context %}",
            ),
            // The words in a literal, in brackets and of an attribute.
            (
                "{% from {\"a\": \"x import y\"}[\"a\"] import b, without context %}",
                "{% if false %}{{ {\"a\": \"x import y\"}[\"a\"] }}{% endif %}\
                 {% from _sphinx_import_guard(({\"a\": \"x import y\"}[\"a\"]), 1, \"b\") import b, \
                 without context %}",
            ),
            (
                "{%import x.as\n[\"\n\"] as m%}",
                "{% if false %}{{ x.as [\"\\n\"] }}{% endif %}\
                 {%import _sphinx_import_guard((x.as\n[\"\n\"]), 1) as m%}",
            ),
            (
                "{%+ from \"a%}b\" import f %}",
                "{%+ if false %}{{ \"a%}b\" }}{% endif %}\
                 {% from _sphinx_import_guard((\"a%}b\"), 1, \"f\") import f %}",
            ),
            // No expression: its error has its own line only in the tag.
            (
                "{% from\n a b import f %}",
                "{% from _sphinx_import_guard((\n a b), 1, \"f\") import f %}",
            ),
        ] {
            assert_eq!(text(source), expected);
            assert_eq!(line_feeds(expected), line_feeds(source), "{source}");
        }

        for source in [
            "{% include \"import.html\" %}{{ import }}{# {% import \"m\" as m %} #}\
             {% raw %}{% import \"m\" as m %}{% endraw %}",
            // No import tags, for minijinja to report.
            "{% import \"m\" %}",
            "{% from \"m\" import %}",
            "{% from \"m\" import \"a\" %}",
            "{% from import a %}",
            "{% from \"m\", \"n\" import a %}",
            "{% from \"m\") or (\"n\" import a %}",
        ] {
            assert_eq!(rewrite_import_guard(source), source);
        }
    }

    /// A tag Jinja2 rejects for its own syntax passes the rewrites unchanged,
    /// and minijinja rejects the template at that tag's line.
    #[test]
    fn malformed_tags_are_left_for_minijinja_to_reject() {
        for tags in [
            "{% trans a b %}x{% endtrans %}",
            "{% trans a= %}x{% endtrans %}",
            "{% trans a=1, a=2 %}x{% endtrans %}",
            "{% trans a, %}x{% endtrans %}",
            "{% trans %}x{% endtrans a %}",
            "{% trans a %}x{% pluralize a b %}y{% endtrans %}",
            "{% macro m() %}{% block b %}{% endblock %}{% endmacro m %}",
            "{% macro m() %}{% block b %}{% endblock %}",
            "{% include \"a\", \"b\" without context %}",
            "{{ {\"a\": [1} }}{% trans %}x{% endtrans %}",
        ] {
            let source = format!("\n{tags}");
            let text = preprocess(&source, &[], &DEFAULT_BLOCK_MACROS)
                .unwrap()
                .text;
            assert_eq!(text, source);
            let err = minijinja::Environment::new()
                .render_str(&text, ())
                .unwrap_err();
            assert_eq!(err.kind(), minijinja::ErrorKind::SyntaxError, "{tags}");
            assert_eq!(err.line(), Some(2), "{tags}: {err}");
        }
    }

    /// Jinja2 reads these messages (`_parse_block` over the lexer's tokens):
    /// a raw block is text, a marker strips the text next to it only, a
    /// closing delimiter in a literal or an open bracket ends no tag, and an
    /// undeclared variable of the singular counts a plural.
    #[test]
    fn trans_bodies_read_as_jinja2_reads_them() {
        for (source, expected) in [
            (
                "{% trans %}a {% raw %}{{ x }} %{% endraw %} {{ s }}{% endtrans %}",
                r#"{{ _sphinx_trans("a {{ x }} %% %(s)s", s=(s)) }}"#,
            ),
            (
                "{% trans %}a  {%- raw -%}  b  {%- endraw -%}  c{{ s }}{% endtrans %}",
                r#"{{ _sphinx_trans("abc%(s)s", s=(s)) }}"#,
            ),
            (
                "{% trans %}a  {# c #}{%- endtrans %}",
                r#"{{ _sphinx_trans("a  ") }}"#,
            ),
            (
                "{% trans -%}  {# c #}  a{% endtrans %}",
                r#"{{ _sphinx_trans("  a") }}"#,
            ),
            (
                "{% trans a={\"k\": {\"z\": [1, 2]}}[\"k\"][\"z\"][1] %}{{ a }}{% endtrans %}",
                r#"{{ _sphinx_trans("%(a)s", a=({"k": {"z": [1, 2]}}["k"]["z"][1])) }}"#,
            ),
            (
                "{% trans a=\"%}{{ , = : \" %}{{ a }}{% endtrans %}",
                r#"{{ _sphinx_trans("%(a)s", a=("%}{{ , = : ")) }}"#,
            ),
            (
                "{% trans %}{{ n }} x{% pluralize %}{{ n }} xs {{ s }}{% endtrans %}",
                r#"{{ _sphinx_ntrans("%(n)s x", "%(n)s xs %(s)s", (n), n=(n), s=(s)) }}"#,
            ),
        ] {
            assert_eq!(rewrite_trans(source).as_deref(), Ok(expected), "{source}");
        }
        let unknown = rewrite_trans("{% trans %}{{ n }} x{% pluralize n %}xs{% endtrans %}");
        assert_eq!(
            unknown.unwrap_err().detail,
            "unknown variable for pluralize"
        );
        // An import tag is checked as it was written, once.
        let import = "\n{% from\n \"p.html\"|round import f %}";
        let finding = preprocess(import, &[], &DEFAULT_BLOCK_MACROS).unwrap_err();
        assert_eq!((finding.construct, finding.line), (ROUND_OR_PPRINT, 3));
        // A filter after nested brackets is still in the tag.
        let filter = static_check(r#"{{ {"a": {"b": 2.5}}["a"]["b"]|round }}"#);
        assert_eq!(filter.unwrap_err().construct, ROUND_OR_PPRINT);
    }
}
