//! The template layer: Sphinx's Jinja2 templates, the vendored themes' and
//! the user's, rendered by minijinja.
//!
//! [`CompatEnv`] is the environment Sphinx builds (`sphinx/jinja2glue.py`,
//! `BuiltinTemplateLoader.init`). A template it cannot render as Jinja2 does
//! ends in a [`TemplateError`] that names the template, the line and the
//! construct; `tests/fixtures/jinja_compat.json` holds what each construct
//! does.

// `TemplateError` is large, and a render costs far more than its move.
#![allow(clippy::result_large_err)]

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use minijinja::{AutoEscape, Environment, Error, ErrorKind, Value};

use crate::html::pytext::markupsafe_escape;
use crate::utils::{py_is_word, py_repr_str};
use globals::py_str_value;
use preprocess::{
    block_macro_names, bound_names, extends_target, Extends, Finding, DEFAULT_BLOCK_MACROS,
    SHARED_CONSTRUCTS,
};

#[cfg(test)]
pub(crate) mod capture;
pub(crate) mod filters;
pub(crate) mod globals;
pub(crate) mod loader;
pub(crate) mod preprocess;

/// Where a [`CompatEnv`] finds its templates.
pub(crate) trait TemplateSource: Send + Sync {
    /// The template as Jinja2's loader finds it (a leading `!` is part of
    /// the name), before any rewrite. `Ok(None)`: not found. `Err`: found,
    /// but unreadable or not UTF-8.
    fn load(&self, name: &str) -> Result<Option<TemplateText>, LoadError>;

    /// The block-holding macros of the templates that `text`, the template
    /// `name`, extends, as far as the `{% extends %}` names are literals.
    fn inherited_block_macros(&self, name: &str, text: &str) -> Vec<String>;
}

/// Why a template that is found has no text, with the detail.
#[derive(Debug)]
pub(crate) enum LoadError {
    Unreadable(String),
    /// Jinja2 fails on it too, but Sphinx goes on: it leaves out the page,
    /// with a warning (`handle_page`,
    /// `SP/sphinx/builders/html/__init__.py:1209-1218`).
    NotUtf8(String),
}

pub(crate) struct TemplateText {
    pub(crate) text: String,
    /// [`TemplateSource::inherited_block_macros`] of this template.
    pub(crate) block_macros: Vec<String>,
}

/// Sphinx's Jinja2 environment over a [`TemplateSource`]. A template is
/// loaded, preprocessed and compiled by the first render that needs it.
pub(crate) struct CompatEnv {
    env: Environment<'static>,
    source: Arc<dyn TemplateSource>,
    names: Arc<Mutex<Names>>,
}

/// Names in the templates loaded so far.
#[derive(Default)]
struct Names {
    /// The macros that became blocks.
    block_macros: BTreeSet<String>,
    /// The macros that became blocks, of each template: its own, then those of
    /// the templates it extends, as far as their names are literals.
    exported: BTreeMap<String, Vec<String>>,
    /// What a tag binds ([`bound_names`]): a name that can be undefined here
    /// and have a value in Jinja2.
    bound: BTreeSet<String>,
}

#[derive(Debug)]
pub(crate) struct Rendered {
    pub(crate) text: String,
    /// The messages of `warning()` in call order, prefixed as Sphinx prefixes
    /// them where the context holds a `pagename`
    /// (`sphinx/jinja2glue.py:110-117`).
    pub(crate) warnings: Vec<String>,
    /// One text for each construct that renders with a documented difference:
    /// those of the templates this render was the first to load, and those
    /// only a render finds.
    pub(crate) notices: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TemplateFailure {
    /// The static analysis or a guard refuses what Jinja2 renders.
    Rejected,
    /// The template fails when it runs, on a construct Jinja2 has. Jinja2
    /// renders it, but for a few that fail there for another reason.
    LayerOnly,
    /// Jinja2 fails too.
    Shared,
}

/// Why a template has no text.
#[derive(Debug, Clone)]
pub(crate) struct TemplateError {
    pub(crate) kind: TemplateFailure,
    pub(crate) template: String,
    pub(crate) line: Option<usize>,
    pub(crate) construct: String,
    pub(crate) detail: String,
    /// As [`Rendered::warnings`], up to the failure.
    pub(crate) warnings: Vec<String>,
    /// As [`Rendered::notices`], up to the failure.
    pub(crate) notices: Vec<String>,
}

impl TemplateError {
    pub(crate) fn message(&self) -> String {
        let mut message = format!(
            "sphinx-ultra cannot render template {}",
            py_repr_str(&self.template)
        );
        if let Some(line) = self.line {
            message.push_str(&format!(" (line {line})"));
        }
        message.push_str(&format!(": {}", self.construct));
        if !self.detail.is_empty() {
            message.push_str(&format!(": {}", self.detail));
        }
        message
    }
}

/// The name of a template [`CompatEnv::render_string`] renders.
pub(crate) const STRING_TEMPLATE: &str = "<string>";

pub(crate) const UNREACHABLE_BLOCK: &str =
    "block-holding macro called from a macro, an included template or below a computed extends";
pub(crate) const IMPORTED_BLOCK_MACRO: &str = "import of a block-holding macro";
pub(crate) const PYTHON_METHOD_OR_OPERATOR: &str = "Python method or operator";
pub(crate) const JINJA2_ONLY: &str = "Jinja2 feature minijinja lacks";
pub(crate) const TEMPLATE_SYNTAX: &str = "template syntax";
pub(crate) const MISSING_TEMPLATE: &str = "missing template";
pub(crate) const UNREADABLE_TEMPLATE: &str = "unreadable template";
pub(crate) const UNDECODABLE_TEMPLATE: &str = "template that is not UTF-8";
pub(crate) const UNDEFINED_NAME: &str = "undefined name";
pub(crate) const RENDER_FAILURE: &str = "render failure";

/// A failure this layer raises itself: the source of the minijinja error
/// that carries it through the engine.
#[derive(Debug, Clone)]
struct LayerFailure {
    kind: TemplateFailure,
    construct: &'static str,
    detail: String,
    /// The template and line at fault, for a failure to load a template.
    /// Without it the failure is where the engine was.
    at: Option<(String, Option<usize>)>,
}

impl fmt::Display for LayerFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.construct)
    }
}

impl std::error::Error for LayerFailure {}

impl From<LayerFailure> for Error {
    fn from(failure: LayerFailure) -> Error {
        Error::new(ErrorKind::InvalidOperation, failure.construct).with_source(failure)
    }
}

/// The error a filter or a global of this layer returns to fail as `kind`,
/// at the tag that runs.
pub(in crate::html) fn failure(
    kind: TemplateFailure,
    construct: &'static str,
    detail: impl Into<String>,
) -> Error {
    LayerFailure {
        kind,
        construct,
        detail: detail.into(),
        at: None,
    }
    .into()
}

/// The error a function of a page's context returns for a call Jinja2 makes
/// and this crate does not model.
pub(crate) fn unsupported(detail: impl Into<String>) -> Error {
    failure(TemplateFailure::LayerOnly, JINJA2_ONLY, detail)
}

/// Stands in for a filter, test or function that Jinja2 has and minijinja
/// lacks: it fails, as a construct Jinja2 renders.
fn jinja2_only(
    what: &'static str,
    name: &'static str,
) -> impl Fn(&[Value]) -> Result<Value, Error> + Send + Sync + 'static {
    move |_| {
        let detail = format!("{what} {name}");
        Err(failure(TemplateFailure::LayerOnly, JINJA2_ONLY, detail))
    }
}

/// What the current render of this thread has collected. minijinja gives the
/// loader no render state, and a render never leaves its thread.
#[derive(Default)]
struct Collected {
    warnings: Vec<String>,
    notices: Vec<String>,
    /// Where the stack was when the outermost render of the thread began.
    stack_start: Option<usize>,
}

thread_local! {
    static COLLECTED: RefCell<Collected> = RefCell::default();
}

/// How many `warning()` calls the render that runs on this thread has made.
pub(crate) fn warnings_so_far() -> usize {
    COLLECTED.with_borrow(|collected| collected.warnings.len())
}

impl CompatEnv {
    pub(crate) fn new(source: Arc<dyn TemplateSource>) -> CompatEnv {
        let names = Arc::<Mutex<Names>>::default();
        let mut env = Environment::new();
        // An error then has the text of its template; by default it has it
        // in a debug build only.
        env.set_debug(true);
        env.set_auto_escape_callback(|_| AutoEscape::None);
        env.set_formatter(|out, state, value| {
            let mut text = py_str_value(value);
            if state.auto_escape() != AutoEscape::None && !value.is_safe() {
                text = markupsafe_escape(&text);
            }
            Ok(out.write_str(&text)?)
        });
        filters::register(&mut env);
        globals::register(&mut env, &names);
        let (loader, loaded) = (Arc::clone(&source), Arc::clone(&names));
        env.set_loader(move |name| match loader.load(name) {
            Ok(Some(template)) => {
                let reserved = &DEFAULT_BLOCK_MACROS;
                prepare(
                    name,
                    &template.text,
                    &template.block_macros,
                    reserved,
                    &loaded,
                )
                .map(Some)
            }
            Ok(None) => Ok(None),
            Err(error) => {
                let (construct, detail) = match error {
                    LoadError::Unreadable(detail) => (UNREADABLE_TEMPLATE, detail),
                    LoadError::NotUtf8(detail) => (UNDECODABLE_TEMPLATE, detail),
                };
                Err(LayerFailure {
                    kind: TemplateFailure::Shared,
                    construct,
                    detail,
                    at: Some((name.to_string(), None)),
                }
                .into())
            }
        });
        CompatEnv { env, source, names }
    }

    pub(crate) fn render(&self, template: &str, context: Value) -> Result<Rendered, TemplateError> {
        self.collect(template, || {
            self.env.get_template(template)?.render(context)
        })
    }

    /// Whether the loader chain has a template of this name; one it cannot
    /// read counts.
    pub(crate) fn has_template(&self, name: &str) -> bool {
        !matches!(self.source.load(name), Ok(None))
    }

    /// Renders `source` itself, under the name [`STRING_TEMPLATE`].
    pub(crate) fn render_string(
        &self,
        source: &str,
        context: Value,
    ) -> Result<Rendered, TemplateError> {
        self.collect(STRING_TEMPLATE, || {
            let inherited = self.source.inherited_block_macros(STRING_TEMPLATE, source);
            // Without a parent it cannot have the macros of basic's layout,
            // and their names are free.
            let reserved = match extends_target(source) {
                Extends::None => &[][..],
                _ => &DEFAULT_BLOCK_MACROS,
            };
            let text = prepare(STRING_TEMPLATE, source, &inherited, reserved, &self.names)?;
            self.env.render_named_str(STRING_TEMPLATE, &text, context)
        })
    }

    fn collect(
        &self,
        template: &str,
        render: impl FnOnce() -> Result<String, Error>,
    ) -> Result<Rendered, TemplateError> {
        // A function of the context may render with another environment.
        let outer = COLLECTED.take();
        let stack_start = outer.stack_start.or_else(|| Some(stack_address()));
        COLLECTED.with_borrow_mut(|collected| collected.stack_start = stack_start);
        let result = render();
        let collected = COLLECTED.replace(outer);
        match result {
            Ok(text) => Ok(Rendered {
                text,
                warnings: collected.warnings,
                notices: collected.notices,
            }),
            Err(error) => Err(TemplateError {
                warnings: collected.warnings,
                notices: collected.notices,
                ..self.report(template, &error)
            }),
        }
    }

    /// The report of a failed render of `template`. An error of an included
    /// template, of a block or of a macro has the error around it as its
    /// outer one: the innermost says what failed, and the innermost that
    /// names a template says where.
    fn report(&self, template: &str, error: &Error) -> TemplateError {
        let mut innermost = error;
        let mut place = (template, None);
        let mut raised = None;
        // What minijinja says of each include around the failure.
        let mut includes = BTreeSet::new();
        let mut includes_itself = false;
        let mut next: Option<&(dyn std::error::Error + 'static)> = Some(error);
        while let Some(current) = next {
            if let Some(error) = current.downcast_ref::<Error>() {
                innermost = error;
                if error.kind() == ErrorKind::BadInclude {
                    includes_itself |= !includes.insert(error.detail());
                }
                if let Some(name) = error.name() {
                    place = (name, error.line());
                }
            } else if let Some(failure) = current.downcast_ref::<LayerFailure>() {
                raised = Some(failure);
                if let Some((name, line)) = &failure.at {
                    place = (name, *line);
                }
            }
            next = current.source();
        }
        let (kind, construct, detail) = match raised {
            Some(failure) => (
                failure.kind.clone(),
                failure.construct,
                failure.detail.clone(),
            ),
            None => {
                if let Some(name) = self.undefined_name(innermost) {
                    let detail = format!("{name} is unknown");
                    (TemplateFailure::Shared, UNDEFINED_NAME, detail)
                } else {
                    let (kind, construct) = self.classify(innermost, includes_itself);
                    let detail = match innermost.detail() {
                        // The template calls the block by its macro's name.
                        Some(detail) => detail.replace("'__m_", "'"),
                        None => innermost.kind().to_string(),
                    };
                    (kind, construct, detail)
                }
            }
        };
        TemplateError {
            kind,
            template: place.0.to_string(),
            line: place.1,
            construct: construct.to_string(),
            detail,
            warnings: Vec::new(),
            notices: Vec::new(),
        }
    }

    /// The name a call or a method call failed on because it is undefined,
    /// where minijinja does not say it. `None` where Jinja2 may have the value
    /// that is undefined here: the callee is no plain name, a tag binds it, it
    /// is a macro that became a block, or a name Jinja2 defines in a block or
    /// a macro.
    fn undefined_name(&self, error: &Error) -> Option<String> {
        let detail = error.detail()?;
        let (source, range) = (error.template_source()?, error.range()?);
        let name = if detail.starts_with(NO_METHOD_OF_UNDEFINED) {
            // The range starts at the dot of the method.
            let object = source.get(..range.start)?.trim_end();
            let before = object.trim_end_matches(py_is_word);
            if before.trim_end().ends_with('.') {
                return None;
            }
            &object[before.len()..]
        } else if detail == UNDEFINED_CALLED {
            source.get(range)?.split('(').next()?.trim_end()
        } else {
            return None;
        };
        let names = lock(&self.names);
        let certain = !name.is_empty()
            && name.chars().all(py_is_word)
            && !["super", "varargs", "kwargs"].contains(&name)
            && !names.bound.contains(name)
            && !names.block_macros.contains(name);
        certain.then(|| name.to_string())
    }

    /// Kind and construct of an error minijinja raised. `includes_itself`: a
    /// template around it is included in itself.
    fn classify(&self, error: &Error, includes_itself: bool) -> (TemplateFailure, &'static str) {
        use TemplateFailure::{LayerOnly, Shared};

        let detail = error.detail().unwrap_or_default();
        let name = unknown_name(detail);
        match error.kind() {
            ErrorKind::TemplateNotFound => (Shared, MISSING_TEMPLATE),
            ErrorKind::SyntaxError => (Shared, TEMPLATE_SYNTAX),
            ErrorKind::UnknownBlock => (LayerOnly, UNREACHABLE_BLOCK),
            ErrorKind::UnknownFunction if lock(&self.names).block_macros.contains(name) => {
                (LayerOnly, UNREACHABLE_BLOCK)
            }
            ErrorKind::InvalidOperation if detail.starts_with(EXTENDS_CYCLE) => {
                (Shared, RENDER_FAILURE)
            }
            // Jinja2 may go deeper than minijinja into macros and blocks.
            ErrorKind::InvalidOperation if detail == TOO_DEEP => {
                let kind = if includes_itself { Shared } else { LayerOnly };
                (kind, RENDER_FAILURE)
            }
            ErrorKind::UnknownMethod | ErrorKind::InvalidOperation => {
                (LayerOnly, PYTHON_METHOD_OR_OPERATOR)
            }
            ErrorKind::TooManyArguments | ErrorKind::MissingArgument => (LayerOnly, JINJA2_ONLY),
            // The names only Jinja2 has are registered, and fail on purpose.
            ErrorKind::UnknownFilter
            | ErrorKind::UnknownTest
            | ErrorKind::UnknownFunction
            | ErrorKind::UndefinedError => (Shared, UNDEFINED_NAME),
            _ => (Shared, RENDER_FAILURE),
        }
    }
}

/// Details of minijinja that tell more than the kind of their error.
const EXTENDS_CYCLE: &str = "cycle in template inheritance";
const TOO_DEEP: &str = "recursion limit exceeded";
const NO_METHOD_OF_UNDEFINED: &str = "undefined has no method named ";
const UNDEFINED_CALLED: &str = "value of type undefined is not callable";

/// An address in the stack frame of a function called from here.
#[inline(never)]
pub(super) fn stack_address() -> usize {
    let local = 0u8;
    std::ptr::from_ref(std::hint::black_box(&local)) as usize
}

/// The name in a detail of minijinja: `filter NAME is unknown`, `test NAME
/// is unknown` or, for a function, `NAME is unknown`.
fn unknown_name(detail: &str) -> &str {
    let name = detail.strip_suffix(" is unknown").unwrap_or_default();
    name.strip_prefix("filter ")
        .or_else(|| name.strip_prefix("test "))
        .unwrap_or(name)
}

/// The names are whole after any panic, so a poisoned lock is no obstacle.
fn lock(names: &Mutex<Names>) -> std::sync::MutexGuard<'_, Names> {
    names.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The text minijinja compiles for the template `name`. Its notices go to
/// the current render, what [`Names`] keeps to `names`. `reserved` are the
/// macros of basic's layout it may see, `block_macros` those of the templates
/// it extends.
fn prepare(
    name: &str,
    source: &str,
    block_macros: &[String],
    reserved: &[&str],
    names: &Mutex<Names>,
) -> Result<String, Error> {
    let preprocessed =
        preprocess::preprocess(source, block_macros, reserved).map_err(|finding| {
            let shared = SHARED_CONSTRUCTS.contains(&finding.construct);
            LayerFailure {
                kind: if shared {
                    TemplateFailure::Shared
                } else {
                    TemplateFailure::Rejected
                },
                construct: finding.construct,
                detail: finding.detail,
                at: Some((name.to_string(), Some(finding.line))),
            }
        })?;
    {
        let mut names = lock(names);
        let mut exported = block_macro_names(source);
        names.block_macros.extend(exported.iter().cloned());
        // A name the template defines too was refused above.
        exported.extend_from_slice(block_macros);
        names.exported.insert(name.to_string(), exported);
        names.bound.extend(bound_names(source));
    }
    let notices = preprocessed
        .notices
        .iter()
        .map(|finding| notice(name, finding));
    COLLECTED.with_borrow_mut(|collected| collected.notices.extend(notices));
    Ok(preprocessed.text)
}

/// The text of the one construct that is reported and not rejected.
fn notice(template: &str, finding: &Finding) -> String {
    format!(
        "template {}, line {}: {}: macros of the imported template see the caller's context in \
         sphinx-ultra and not in Sphinx",
        py_repr_str(template),
        finding.line,
        finding.construct
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use serde_json::Value as Json;

    use super::globals::{markup, to_value};
    use super::preprocess::{
        extends_target, Extends, BLOCK_MACRO_NAME_USED, BLOCK_MACRO_REDEFINED, DO_STATEMENT,
    };
    use super::*;
    use crate::html::on_render_stack;
    use crate::html::pytext::PyLiteral;

    /// The cases of the fixture that print another text than Jinja2: case,
    /// row of the design's table of template constructs, the text
    /// sphinx-ultra prints.
    const DOCUMENTED_DIVERGENCES: &[(&str, &str, &str)] = &[
        ("g5_m2b_base", "16", "\n<body>\n<ul>\n  <li>base x v=macro-local p= delim= > n=1</li>\n</ul>\n<ul>\n  <li>base x v=macro-local p= delim= > n=2</li>\n</ul>\n</body>"),
        ("g5_m2b_child", "16", "\n<body>\n<ul>\n  <li>child x v=macro-local p= delim= > n=1</li>[\n  <li>base x v=macro-local p= delim= > n=2</li>]\n</ul>\n<ul>\n  <li>child x v=macro-local p= delim= > n=3</li>[\n  <li>base x v=macro-local p= delim= > n=4</li>]\n</ul>\n</body>"),
        ("B_block_unscoped_in_for", "16", "[b][a][c]"),
        ("B_block_sees_outer_set", "16", "[L]"),
        ("D_filter_attr", "19", "1"),
        ("D_filter_dictsort", "10", "[['alpha', 2], ['zeta', 1]]"),
        ("D_filter_items", "10", "[['zeta', 1], ['alpha', 2]]"),
        ("D_filter_groupby", "10", "[['a', [{'k': 'a', 'v': 1}, {'k': 'a', 'v': 3}]], ['b', [{'k': 'b', 'v': 2}]]]"),
        ("F_tuple_literal", "25", "[1, 2]"),
        ("F_tuple_single", "25", "[1]"),
        ("d26_plural_count_twice", "26", "2 item|3"),
        ("d27_block_in_toplevel_with", "27", "<v>"),
        ("d27_block_in_toplevel_filter", "27", "<v>"),
        ("d28_import_truth", "28", "<n>"),
        ("d28_import_inherited", "28", "<n>"),
        ("d29_tilde_list", "29", "x[\"a\", 1e20]"),
        ("d29_upper_list", "29", "[\"A\"]"),
        ("d30_tuple_plus", "30", "['2019, First', '2020, Second', 'only']"),
        ("d30_tuple_times", "30", "['only', 'only']"),
        ("d30_tuple_slice", "30", "['2019, First']"),
        ("d30_tuple_equals_list", "30", "True"),
        ("d31_print_dict_items", "31", "[('zeta', 1), ('alpha', 2)]"),
        ("d31_print_dict_keys", "31", "['zeta', 'alpha']"),
        ("d31_print_macro", "31", "<macro f>"),
        ("d31_print_loop", "31", "<loop 0/3><loop 1/3><loop 2/3>"),
        ("d31_print_namespace", "31", "{\"a\": 1}"),
        ("d32_floor_division", "32", "-3"),
        ("d32_modulo", "32", "1"),
        ("d33_tilde_safe", "33", "&lt;b&gt;safe&lt;/b&gt;&lt;"),
        ("d34_slice_of_none", "34", "[]"),
        ("d34_map_is_sequence", "34", "True"),
        ("d35_titlesuffix", "35", " &amp;#8212; P &amp;amp; Q"),
        ("d35_text_plus_safe", "35", "<h1>P &amp; Q"),
        ("d36_set_in_include", "36", "[1]"),
        ("d36_set_before_super", "36", "child"),
        ("d36_macro_default", "36", ""),
        ("d36_with", "36", "1"),
        ("d36_loop_last_of_string", "36", "a,b,"),
        ("d37_accesskey_in_include", "37", "accesskey=\"I\""),
        ("d38_escaped_slash", "38", "</script>"),
        ("d38_escaped_bell", "38", "\\a"),
        ("B_import_sees_context_default", "15", "<3>"),
        ("n15_from_import", "15", "<3>"),
    ];

    #[derive(serde::Deserialize)]
    struct Fixture {
        header: Header,
        cases: Vec<Case>,
    }

    #[derive(serde::Deserialize)]
    struct Header {
        jinja2: String,
        markupsafe: String,
        sphinx: String,
        cases: usize,
    }

    #[derive(serde::Deserialize)]
    struct Case {
        name: String,
        templates: BTreeMap<String, String>,
        entry: String,
        context: Json,
        jinja2: Jinja2,
        expect: String,
        at: Option<At>,
    }

    #[derive(serde::Deserialize)]
    #[serde(rename_all = "lowercase")]
    enum Jinja2 {
        Ok(String),
        Err(String),
    }

    #[derive(serde::Deserialize)]
    struct At {
        template: String,
        line: usize,
        construct: String,
    }

    fn fixture() -> Fixture {
        serde_json::from_str(include_str!("../../../tests/fixtures/jinja_compat.json")).unwrap()
    }

    /// Templates in memory, with the names that were loaded.
    #[derive(Default)]
    struct Templates {
        texts: BTreeMap<String, String>,
        loads: Mutex<Vec<String>>,
    }

    impl TemplateSource for Templates {
        fn load(&self, name: &str) -> Result<Option<TemplateText>, LoadError> {
            self.loads.lock().unwrap().push(name.to_string());
            if name == "bad" {
                return Err(LoadError::NotUtf8("invalid utf-8".to_string()));
            }
            if name == "locked" {
                return Err(LoadError::Unreadable("permission denied".to_string()));
            }
            Ok(self.texts.get(name).map(|text| TemplateText {
                text: text.clone(),
                block_macros: self.inherited_block_macros(name, text),
            }))
        }

        /// Follows an extends cycle once.
        fn inherited_block_macros(&self, _name: &str, text: &str) -> Vec<String> {
            let mut names = Vec::new();
            let mut visited = BTreeSet::new();
            let mut target = extends_target(text);
            while let Extends::Literal(parent) = target {
                let Some(text) = self.texts.get(&parent) else {
                    break;
                };
                if !visited.insert(parent) {
                    break;
                }
                names.extend(block_macro_names(text));
                target = extends_target(text);
            }
            names
        }
    }

    fn templates(texts: &[(&str, &str)]) -> Arc<Templates> {
        let texts = texts
            .iter()
            .map(|&(name, text)| (name.to_string(), text.to_string()))
            .collect();
        Arc::new(Templates {
            texts,
            ..Templates::default()
        })
    }

    impl Case {
        fn env(&self) -> CompatEnv {
            CompatEnv::new(Arc::new(Templates {
                texts: self.templates.clone(),
                ..Templates::default()
            }))
        }

        /// The context, with a `tick()` that counts its calls from 1.
        fn context(&self) -> Value {
            let calls = AtomicUsize::new(0);
            let tick = Value::from_function(move || calls.fetch_add(1, Ordering::Relaxed) + 1);
            let items = self.context["items"].as_array().unwrap();
            items
                .iter()
                .map(|item| {
                    let value = &item[1];
                    let value = if value["__py__"] == "markup" {
                        markup(value["text"].as_str().unwrap().to_string())
                    } else {
                        to_value(&PyLiteral::from_py_json(value).unwrap())
                    };
                    (item[0].as_str().unwrap().to_string(), value)
                })
                .chain([("tick".to_string(), tick)])
                .collect()
        }

        /// Whether a render of the case may have a notice.
        fn imports_without_context(&self) -> bool {
            self.templates
                .values()
                .flat_map(|text| text.split("{%").skip(1))
                .filter_map(|rest| rest.split("%}").next())
                .map(|tag| tag.trim_matches(['-', '+']).trim())
                .any(|tag| {
                    (tag.starts_with("import ") || tag.starts_with("from "))
                        && !tag.ends_with("with context")
                })
        }

        fn matches(&self, actual: &Result<Rendered, TemplateError>) -> bool {
            let (class, row) = self
                .expect
                .split_once(':')
                .unwrap_or((self.expect.as_str(), ""));
            let kind = match class {
                "same" => {
                    return matches!((actual, &self.jinja2), (Ok(actual), Jinja2::Ok(text))
                        if actual.text == *text);
                }
                "error" => return actual.is_err() && matches!(self.jinja2, Jinja2::Err(_)),
                "D" | "N" => {
                    let documented = DOCUMENTED_DIVERGENCES
                        .iter()
                        .find(|(name, ..)| *name == self.name);
                    return matches!((actual, documented, &self.jinja2),
                        (Ok(actual), Some((_, documented_row, text)), Jinja2::Ok(jinja2))
                            if row == *documented_row
                                && actual.text == *text
                                && text != jinja2
                                && (class == "D" || actual.notices.len() == 1));
                }
                "X" if ["12", "13"].contains(&row) => TemplateFailure::Shared,
                "X" => TemplateFailure::Rejected,
                "E" => TemplateFailure::LayerOnly,
                _ => panic!("{}: unknown class {}", self.name, self.expect),
            };
            let at = self.at.as_ref().unwrap();
            matches!(actual, Err(error)
                if error.kind == kind
                    && error.template == at.template
                    && error.line == Some(at.line)
                    && error.construct == at.construct)
        }
    }

    #[test]
    fn jinja_compat_matches_jinja2() {
        let fixture = fixture();
        let header = &fixture.header;
        assert_eq!(
            [&header.jinja2, &header.markupsafe, &header.sphinx],
            ["3.1.6", "3.0.3", "9.1.0"]
        );
        assert_eq!(fixture.cases.len(), header.cases);
        assert_eq!(header.cases, 487);

        let mut mismatches = Vec::new();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for case in &fixture.cases {
            let actual = case.env().render(&case.entry, case.context());
            let quiet = case.expect.starts_with('N')
                || case.imports_without_context()
                || !matches!(&actual, Ok(rendered) if !rendered.notices.is_empty());
            if !case.matches(&actual) || !quiet {
                let expected = match &case.jinja2 {
                    Jinja2::Ok(text) => format!("{text:?}"),
                    Jinja2::Err(error) => error.clone(),
                };
                mismatches.push(format!(
                    "{}: expected {}, Jinja2 {expected}, actual {actual:?}",
                    case.name, case.expect
                ));
            }
            let class = case.expect.split(':').next().unwrap();
            *counts.entry(class).or_default() += 1;
        }
        println!("cases per class: {counts:?}");
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));

        let documented: BTreeSet<_> = DOCUMENTED_DIVERGENCES
            .iter()
            .map(|(name, ..)| *name)
            .collect();
        let divergent: BTreeSet<_> = fixture
            .cases
            .iter()
            .filter(|case| case.expect.starts_with(['D', 'N']))
            .map(|case| case.name.as_str())
            .collect();
        assert_eq!(documented, divergent);
        assert_eq!(documented.len(), DOCUMENTED_DIVERGENCES.len());
    }

    #[test]
    fn warning_calls_are_collected_with_the_page_prefix() {
        let env = CompatEnv::new(templates(&[]));
        let source = "a{{ warning('careful') }}b{{ warning('again') }}";

        let page = minijinja::context! { pagename => "guide/intro", file_suffix => ".html" };
        let rendered = env.render_string(source, page).unwrap();
        assert_eq!(rendered.text, "ab");
        assert_eq!(
            rendered.warnings,
            [
                "in rendering guide/intro.html: careful",
                "in rendering guide/intro.html: again"
            ]
        );

        let rendered = env.render_string(source, minijinja::context! {}).unwrap();
        assert_eq!(rendered.warnings, ["careful", "again"]);

        let rendered = env.render_string("{{ warning(message='by name') }}", ().into());
        assert_eq!(rendered.unwrap().warnings, ["by name"]);

        for source in [
            "{{ warning('x %s', 1) }}",
            "{{ warning('x', type='y') }}",
            "{{ warning(message='x', type='y') }}",
        ] {
            let error = env.render_string(source, ().into()).unwrap_err();
            assert_eq!(error.kind, TemplateFailure::LayerOnly);
            assert_eq!(error.construct, "warning() with arguments");
        }
    }

    #[test]
    fn notices_are_reported_once_per_template() {
        let fixture = fixture();
        let case = fixture
            .cases
            .iter()
            .find(|case| case.name == "B_import_sees_context_default")
            .unwrap();
        let env = case.env();
        let notices = || env.render(&case.entry, case.context()).unwrap().notices;
        assert_eq!(
            notices(),
            [
                "template 't', line 1: import without context: macros of the imported template \
                 see the caller's context in sphinx-ultra and not in Sphinx"
            ]
        );
        assert_eq!(notices(), Vec::<String>::new());
    }

    #[test]
    fn templates_compile_on_first_use() {
        let source = templates(&[("a", "[{% include \"b\" %}]"), ("b", "B"), ("c", "C")]);
        let env = CompatEnv::new(source.clone());
        let loads = || source.loads.lock().unwrap().clone();
        assert_eq!(loads(), Vec::<String>::new());
        for _ in 0..2 {
            let rendered = env.render("a", minijinja::context! {}).unwrap();
            assert_eq!(rendered.text, "[B]");
            assert_eq!(loads(), ["a", "b"]);
        }
    }

    #[test]
    fn render_string_preprocesses_its_source() {
        let env = CompatEnv::new(templates(&[]));
        let rendered = env.render_string("{% trans %}x{% endtrans %}", minijinja::context! {});
        assert_eq!(rendered.unwrap().text, "x");

        let error = env
            .render_string("{% do f() %}", minijinja::context! {})
            .unwrap_err();
        assert_eq!(error.kind, TemplateFailure::Shared);
        assert_eq!(error.construct, DO_STATEMENT);
        assert_eq!(error.template, "<string>");
        assert_eq!(error.line, Some(1));
    }

    #[test]
    fn accesskey_state_is_per_render() {
        let fixture = fixture();
        let case = fixture
            .cases
            .iter()
            .find(|case| case.name == "s_accesskey")
            .unwrap();
        let env = case.env();
        for _ in 0..2 {
            assert_eq!(
                env.render(&case.entry, case.context()).unwrap().text,
                "accesskey=\"I\"|||accesskey=\"N\"|"
            );
        }
    }

    #[test]
    fn unreadable_template_is_a_shared_failure() {
        let env = CompatEnv::new(templates(&[
            ("t", "\n{% include \"bad\" %}"),
            ("l", "\n{% include \"locked\" %}"),
        ]));
        for (entries, construct, detail) in [
            (["bad", "t"], UNDECODABLE_TEMPLATE, "invalid utf-8"),
            (["locked", "l"], UNREADABLE_TEMPLATE, "permission denied"),
        ] {
            for entry in entries {
                let error = env.render(entry, minijinja::context! {}).unwrap_err();
                assert_eq!(error.kind, TemplateFailure::Shared);
                assert_eq!(error.construct, construct);
                assert_eq!(error.template, entries[0]);
                assert_eq!(error.detail, detail);
            }
        }

        let error = env.render("absent", minijinja::context! {}).unwrap_err();
        assert_eq!(error.kind, TemplateFailure::Shared);
        assert_eq!(error.construct, MISSING_TEMPLATE);
        assert_eq!(error.template, "absent");
    }

    #[test]
    fn template_error_message_names_the_template_line_and_construct() {
        let mut error = TemplateError {
            kind: TemplateFailure::Rejected,
            template: "base.html".to_string(),
            line: Some(2),
            construct: "block in a macro with arguments".to_string(),
            detail: "macro bar".to_string(),
            warnings: Vec::new(),
            notices: Vec::new(),
        };
        assert_eq!(
            error.message(),
            "sphinx-ultra cannot render template 'base.html' (line 2): block in a macro with \
             arguments: macro bar"
        );
        error.line = None;
        error.detail.clear();
        assert_eq!(
            error.message(),
            "sphinx-ultra cannot render template 'base.html': block in a macro with arguments"
        );
    }

    /// `CompatEnv::report` reads these.
    #[test]
    fn minijinja_error_details_keep_their_shape() {
        on_render_stack(check_minijinja_error_details);
    }

    fn check_minijinja_error_details() {
        for (source, detail) in [
            ("{{ 1|nope }}", "filter nope is unknown"),
            ("{{ 1 is nope }}", "test nope is unknown"),
            ("{{ nope() }}", "nope is unknown"),
        ] {
            let error = Environment::new().render_str(source, ()).unwrap_err();
            assert_eq!(error.detail(), Some(detail));
            assert_eq!(unknown_name(detail), "nope");
        }

        let mut env = Environment::new();
        env.add_template("t", "{% extends 't' %}").unwrap();
        for (source, detail) in [
            ("{% include 't' %}", EXTENDS_CYCLE),
            ("{% macro m() %}{{ m() }}{% endmacro %}{{ m() }}", TOO_DEEP),
            ("{{ nope.x() }}", NO_METHOD_OF_UNDEFINED),
            (
                "{% macro m() %}{{ nope() }}{% endmacro %}{{ m() }}",
                UNDEFINED_CALLED,
            ),
        ] {
            let error = env.render_str(source, ()).unwrap_err();
            let mut innermost = &error;
            while let Some(source) = std::error::Error::source(innermost) {
                innermost = source.downcast_ref().unwrap();
            }
            let innermost = innermost.detail().unwrap();
            assert!(innermost.starts_with(detail), "{innermost}");
        }
    }

    #[test]
    fn to_value_keeps_order_and_marks_tuples() {
        let text = |text: &str| PyLiteral::Str(text.to_string());
        let dict = [("zeta", 1), ("alpha", 2)]
            .map(|(key, value)| (key.to_string(), PyLiteral::Int(value)));
        for (literal, expected) in [
            (PyLiteral::Dict(dict.into()), "{'zeta': 1, 'alpha': 2}"),
            (
                PyLiteral::Tuple(vec![text("2019, First"), text("2020, Second")]),
                "('2019, First', '2020, Second')",
            ),
            (PyLiteral::Tuple(vec![text("only")]), "('only',)"),
            (PyLiteral::Tuple(Vec::new()), "()"),
            (
                PyLiteral::List(vec![
                    PyLiteral::None,
                    PyLiteral::Bool(true),
                    PyLiteral::Bool(false),
                    PyLiteral::Int(1),
                    text("a"),
                ]),
                "[None, True, False, 1, 'a']",
            ),
            (PyLiteral::Float(1e16), "1e+16"),
            (PyLiteral::Float(1e-5), "1e-05"),
            (PyLiteral::Float(100.0), "100.0"),
            // An int outside `i64`, up to the last one minijinja holds.
            (
                PyLiteral::List(vec![
                    PyLiteral::BigInt(i128::MIN.to_string()),
                    PyLiteral::BigInt(u128::MAX.to_string()),
                ]),
                "[-170141183460469231731687303715884105728, \
                 340282366920938463463374607431768211455]",
            ),
        ] {
            assert_eq!(py_str_value(&to_value(&literal)), expected);
        }
    }

    /// The names of `sphinx.jinja2glue`'s environment (Jinja2 3.1.6, Sphinx
    /// 9.1.0), and the four functions the rewrites call.
    #[test]
    fn environment_has_the_names_of_sphinx() {
        const FILTERS: &str = "abs attr batch capitalize center count d default dictsort e escape \
            filesizeformat first float forceescape format groupby indent int items join last \
            length list lower map max min pprint random reject rejectattr replace reverse round \
            safe select selectattr slice slice_index sort string striptags sum title tobool todim \
            toint tojson trim truncate unique upper urlencode urlize wordcount wordwrap xmlattr";
        const TESTS: &str = "!= < <= == > >= boolean callable defined divisibleby eq equalto \
            escaped even false filter float ge greaterthan gt in integer iterable le lessthan \
            lower lt mapping ne none number odd sameas sequence string test true undefined upper";
        const FUNCTIONS: &str = "_ accesskey cycler debug dict gettext idgen joiner lipsum \
            namespace ngettext npgettext pgettext range warning";
        const LAYER_FUNCTIONS: &str = "_sphinx_import_guard _sphinx_include_without_context \
            _sphinx_ntrans _sphinx_trans";
        fn names(text: &str) -> BTreeSet<&str> {
            text.split_whitespace().collect()
        }

        let env = CompatEnv::new(templates(&[])).env;
        let functions: BTreeSet<_> = env.globals().map(|(name, _)| name).collect();
        assert_eq!(functions, &names(FUNCTIONS) | &names(LAYER_FUNCTIONS));

        // minijinja lists its tests and filters in its `Debug` output only.
        let text = format!("{env:?}");
        let listed = |field: &str| -> BTreeSet<&str> {
            let (_, rest) = text.split_once(field).unwrap();
            let (list, _) = rest.split_once(']').unwrap();
            list.split('"').skip(1).step_by(2).collect()
        };
        assert_eq!(listed(", tests: ["), names(TESTS));
        assert_eq!(listed(", filters: ["), names(FILTERS));
    }

    #[test]
    fn unmodelled_keywords_fail_as_layer_only() {
        let env = CompatEnv::new(templates(&[]));
        for (call, detail) in [
            ("_('x', a=1)", "keyword argument a"),
            ("_(a=1)", "keyword argument a"),
            ("gettext('x', message='y')", "keyword argument message"),
            ("ngettext('a', 'b', num=2)", "keyword argument num"),
            ("pgettext('c', 'x', a=1)", "keyword argument a"),
            ("npgettext('c', 'a', 'b', a=1)", "keyword argument a"),
            ("accesskey(name='I')", "keyword argument name"),
            ("debug(a=1)", "keyword argument a"),
            ("idgen(a=1)", "too many arguments"),
            ("idgen().next(a=1)", "too many arguments"),
            ("{}.get(key='a')", "keyword argument key"),
            ("{}.get('a', default=1)", "keyword argument default"),
            ("{}.items(a=1)", "too many arguments"),
            ("nope|default(value='x')", "keyword argument value"),
            (
                "nope|d('x', default_value='y')",
                "keyword argument default_value",
            ),
            ("[]|join(sep=',')", "keyword argument sep"),
            ("[]|join(attribute='k')", "join filter with an attribute"),
            ("[]|slice_index(n=2)", "keyword argument n"),
            ("1|tobool(a=1)", "too many arguments"),
            ("1|toint(base=1)", "too many arguments"),
            ("1|todim(a=1)", "too many arguments"),
            ("1|string(a=1)", "too many arguments"),
            ("1|title(a=1)", "too many arguments"),
            ("1|striptags(a=1)", "too many arguments"),
            ("1|e(a=1)", "too many arguments"),
            ("'a'|length(a=1)", "too many arguments"),
        ] {
            let error = env.render_string(&format!("{{{{ {call} }}}}"), ().into());
            let error = error.unwrap_err();
            assert_eq!(error.kind, TemplateFailure::LayerOnly, "{call}");
            assert_eq!(error.construct, JINJA2_ONLY, "{call}");
            assert_eq!(error.detail, detail, "{call}");
        }
    }

    /// The columns are made at once, so an absurd number of them is refused;
    /// Jinja2 makes them one at a time and need not end.
    // oracle: `final2/fix-pages/p5_red.out`.
    #[test]
    fn an_absurd_number_of_columns_is_refused() {
        const ENTRIES: &str = "[('a', [[], [], none]), ('b', [[], [('s', [])], none])]";
        let env = CompatEnv::new(templates(&[]));
        let render = |source: &str| env.render_string(source, ().into());
        for (filter, items) in [("slice", "[1, 2]"), ("slice_index", ENTRIES)] {
            for columns in ["1000001", "1000000000000000000"] {
                let source =
                    format!("{{% set x = {items} %}}{{{{ x|{filter}({columns})|first }}}}");
                let error = render(&source).unwrap_err();
                assert_eq!(error.kind, TemplateFailure::LayerOnly, "{source}");
                assert_eq!(error.construct, RENDER_FAILURE, "{source}");
                let detail = format!("{filter} filter: more than 1000000 columns");
                assert_eq!(error.detail, detail);
            }
            let source = format!("{{% set x = {items} %}}{{{{ x|{filter}(200000)|list|length }}}}");
            assert_eq!(render(&source).unwrap().text, "200000");
        }
        for (source, expected) in [
            (
                "{% for c in [1, 2]|slice(5) %}{{ c }}{% endfor %}".to_string(),
                "[1][2][][][]",
            ),
            (
                "{% for c in [1, 2]|slice(5, 'f') %}{{ c }}{% endfor %}".to_string(),
                "[1][2]['f']['f']['f']",
            ),
            (
                format!(
                    "{{% set x = {ENTRIES} %}}{{% for c in x|slice_index(5) %}}{{{{ c|length }}}},\
                     {{% endfor %}}"
                ),
                "1,1,0,0,0,",
            ),
        ] {
            assert_eq!(render(&source).unwrap().text, expected, "{source}");
        }
    }

    /// What Jinja2 prints where the fixture has no case: `{% trans %}` and an
    /// include in an autoescape region, and an imported module, which is no
    /// dict although minijinja makes a map of it, as of `loop` and a macro.
    #[test]
    fn autoescape_regions_and_modules_render_as_jinja2() {
        let env = CompatEnv::new(templates(&[
            ("i", "<i>[{{ n }}]</i>"),
            ("m", "body{% macro items() %}M{% endmacro %}"),
        ]));
        for (source, expected) in [
            (
                "{% autoescape true %}{% trans %}<b>{{ s }}</b>{% endtrans %}{% endautoescape %}",
                "<b>&lt;</b>",
            ),
            (
                "{% autoescape true %}{% include 'i' without context %}{% endautoescape %}",
                "<i>[]</i>",
            ),
            (
                "{% import 'm' as m with context %}{{ m }}|{{ m.items() }}|{{ m is sequence }}",
                "body|M|False",
            ),
            (
                "{% import 'm' as m with context %}{{ m is iterable }}|{{ m.items is iterable }}|\
                 {% for x in [1] %}{{ loop is iterable }}{% endfor %}",
                "False|False|True",
            ),
        ] {
            let rendered = env.render_string(source, minijinja::context! { s => "<", n => 3 });
            assert_eq!(rendered.unwrap().text, expected, "{source}");
        }
    }

    /// Jinja2 fails on each of these too.
    #[test]
    fn failures_raised_by_the_layer_name_their_construct() {
        let env = CompatEnv::new(templates(&[("t", "\n{% include 't' without context %}")]));
        for (source, line, detail) in [
            ("\n{{ none|toint }}", 2, "toint filter of None"),
            (
                "{% trans n=1 %}5% done{% endtrans %}",
                1,
                "no format for the % before ' done'",
            ),
            (
                "{% include 't' without context %}",
                2,
                "too many includes in each other",
            ),
        ] {
            let error = on_render_stack(|| env.render_string(source, ().into()));
            let error = error.unwrap_err();
            assert_eq!(error.kind, TemplateFailure::Shared, "{source}");
            assert_eq!(error.construct, RENDER_FAILURE);
            assert_eq!((error.line, error.detail.as_str()), (Some(line), detail));
        }
    }

    // oracle: `scratch/final/fix-templates/probe_jinja.out`, as for the next
    // four tests.
    #[test]
    fn a_string_template_knows_the_block_macros_of_its_extends_chain() {
        let env = CompatEnv::new(templates(&[
            (
                "a",
                "{% macro box() %}[{% block i %}base{% endblock %}]{% endmacro %}\
                 <{% block c %}{% endblock %}{{ box() }}>",
            ),
            ("b", "{% extends \"a\" %}"),
        ]));
        for parent in ["a", "b"] {
            let source = |rest: &str| format!("{{% extends \"{parent}\" %}}{rest}");
            let called = source("{% block c %}{{ box() }}{% endblock %}");
            let rendered = env.render_string(&called, ().into()).unwrap();
            assert_eq!(rendered.text, "<[base][base]>");
            for redefined in [
                "{% macro box() %}CHILD{% block j %}{% endblock %}{% endmacro %}",
                "{% macro box() %}CHILD{% endmacro %}{% block c %}{{ box() }}{% endblock %}",
            ] {
                let error = env.render_string(&source(redefined), ().into());
                let error = error.unwrap_err();
                assert_eq!(error.kind, TemplateFailure::Rejected);
                assert_eq!(error.construct, BLOCK_MACRO_REDEFINED);
                assert_eq!((error.template.as_str(), error.line), ("<string>", Some(1)));
            }
        }
    }

    #[test]
    fn a_string_template_without_extends_may_use_the_names_of_basic() {
        let env = CompatEnv::new(templates(&[("p", "")]));
        for (source, expected) in [
            ("{% if sidebar %}on{% endif %}", "on"),
            ("{% for sidebar in [1, 2] %}{{ sidebar }}{% endfor %}", "12"),
            ("{{ dict(relbar=2)[\"relbar\"] }}", "2"),
            (
                "{% macro sidebar(x) %}<{{ x }}>{% endmacro %}{{ sidebar(1) }}",
                "<1>",
            ),
        ] {
            let rendered = env.render_string(source, minijinja::context! { sidebar => true });
            assert_eq!(rendered.unwrap().text, expected, "{source}");
        }
        // One that extends can inherit the macros.
        let source = "{% extends \"p\" %}{% if sidebar %}on{% endif %}";
        let error = env.render_string(source, ().into()).unwrap_err();
        assert_eq!(error.construct, BLOCK_MACRO_NAME_USED);
    }

    /// Each include without context starts minijinja's count of the depth
    /// again. Without a limit on the stack this test ends the process.
    #[test]
    fn includes_without_context_in_a_cycle_do_not_exhaust_the_stack() {
        for nested in [0, 10, 60] {
            let text = format!(
                "{{% macro m(n) %}}{{% if n %}}{{{{ m(n-1) }}}}{{% else %}}\
                 {{% include \"a\" without context %}}{{% endif %}}{{% endmacro %}}{{{{ m({nested}) }}}}"
            );
            let render = || {
                let env = CompatEnv::new(templates(&[("a", &text)]));
                env.render("a", ().into()).unwrap_err()
            };
            let error = on_render_stack(render);
            assert_eq!(error.kind, TemplateFailure::Shared, "{nested}");
            assert_eq!(error.construct, RENDER_FAILURE, "{nested}");
            assert_eq!(error.detail, "too many includes in each other", "{nested}");
        }
    }

    /// A stack that overflows ends the process: that this test passes is
    /// the proof.
    #[test]
    fn recursive_templates_end_in_the_layer_s_error_on_the_render_stack() {
        use TemplateFailure::{LayerOnly, Shared};

        const CYCLE: &str = "too many includes in each other";
        let render = |t: &str| {
            let block = "{% block a %}{{ self.a() }}{% endblock %}";
            let env = CompatEnv::new(templates(&[("t", t), ("b", block)]));
            on_render_stack(|| env.render("t", ().into()).unwrap_err())
        };
        for (template, kind, detail) in [
            ("{% include 'b' %}", LayerOnly, TOO_DEEP),
            (
                "{% macro m() %}{{ m() }}{% endmacro %}{{ m() }}",
                LayerOnly,
                TOO_DEEP,
            ),
            ("x{% include 't' %}", Shared, TOO_DEEP),
            ("{% include 't' without context %}", Shared, CYCLE),
        ] {
            let error = render(template);
            assert_eq!(error.kind, kind, "{template}");
            assert_eq!(error.construct, RENDER_FAILURE, "{template}");
            assert_eq!(error.detail, detail, "{template}");
        }

        // `n` levels of a block, then an include that starts a new count.
        // How many levels fit before it depends on the build's profile.
        for n in [36, 200, 400] {
            let error = render(&format!(
                "{{% set ns = namespace(n=0) %}}{{% block a %}}{{% if ns.n < {n} %}}\
                 {{% set ns.n = ns.n + 1 %}}{{{{ self.a() }}}}{{% else %}}\
                 {{% include 'b' without context %}}{{% endif %}}{{% endblock %}}"
            ));
            assert_eq!(error.construct, RENDER_FAILURE, "{n}");
            let detail = error.detail.as_str();
            assert!([TOO_DEEP, CYCLE].contains(&detail), "{n}: {detail}");
        }

        // A chain that ends.
        let include = |next| format!("{{% include 'c{next}' without context %}}");
        let mut chain: Vec<_> = (0..40).map(|n| (format!("c{n}"), include(n + 1))).collect();
        chain.push(("c40".to_string(), "end".to_string()));
        let chain: Vec<(&str, &str)> = chain.iter().map(|(n, t)| (&**n, &**t)).collect();
        let env = CompatEnv::new(templates(&chain));
        let rendered = on_render_stack(|| env.render("c0", ().into()));
        assert_eq!(rendered.unwrap().text, "end");
    }

    #[test]
    fn a_cycle_of_templates_is_a_shared_failure() {
        on_render_stack(check_cycles_of_templates);
    }

    fn check_cycles_of_templates() {
        let env = CompatEnv::new(templates(&[
            ("itself", "{% extends \"itself\" %}"),
            ("one", "{% extends \"two\" %}"),
            ("two", "{% extends \"one\" %}"),
            ("included", "x{% include \"included\" %}"),
        ]));
        for (entry, detail) in [
            ("itself", "cycle in template inheritance"),
            ("one", "cycle in template inheritance"),
            ("included", "recursion limit exceeded"),
        ] {
            let error = env.render(entry, ().into()).unwrap_err();
            assert_eq!(error.kind, TemplateFailure::Shared, "{entry}");
            assert_eq!(error.construct, RENDER_FAILURE, "{entry}");
            assert!(error.detail.starts_with(detail), "{}", error.detail);
        }
        // Jinja2 renders this one.
        let deep = "{% macro m(n) %}{% if n %}{{ m(n-1) }}{% else %}end{% endif %}{% endmacro %}\
                    {{ m(150) }}";
        let error = env.render_string(deep, ().into()).unwrap_err();
        assert_eq!(error.kind, TemplateFailure::LayerOnly);
        assert_eq!(error.construct, RENDER_FAILURE);
        assert_eq!(error.detail, "recursion limit exceeded");
    }

    #[test]
    fn a_call_on_an_undefined_name_is_an_undefined_name() {
        use TemplateFailure::{LayerOnly, Shared};

        let env = CompatEnv::new(templates(&[
            (
                "m",
                "{% macro box() %}[{% block i %}base{% endblock %}]{% endmacro %}",
            ),
            ("i", "{% macro q() %}{{ box() }}{% endmacro %}{{ q() }}"),
        ]));
        let method = PYTHON_METHOD_OR_OPERATOR;
        for (source, kind, construct, detail) in [
            ("{{ nope.x() }}", Shared, UNDEFINED_NAME, "nope is unknown"),
            (
                "{% macro m() %}é{{ nope( 1 ) }}{% endmacro %}{{ m() }}",
                Shared,
                UNDEFINED_NAME,
                "nope is unknown",
            ),
            ("{{ nope() }}", Shared, UNDEFINED_NAME, "nope is unknown"),
            (
                "{{ n() }}",
                LayerOnly,
                method,
                "value of type number is not callable",
            ),
            // Jinja2 renders these: the layer lacks the value.
            (
                "{% from \"m\" import box as b %}{{ b() }}",
                LayerOnly,
                IMPORTED_BLOCK_MACRO,
                "macro box of 'm'",
            ),
            (
                "{% macro box() %}[{% block i %}base{% endblock %}]{% endmacro %}\
                 {% include \"i\" %}",
                LayerOnly,
                method,
                "value of type undefined is not callable",
            ),
            (
                "{% macro m() %}{{ kwargs.get(1) }}{% endmacro %}{{ m() }}",
                LayerOnly,
                method,
                "undefined has no method named get",
            ),
            (
                "{% set up = \"x\".upper %}{{ up() }}",
                LayerOnly,
                method,
                "value of type undefined is not callable",
            ),
            (
                "{% import \"m\" as m %}{{ m[\"box\"]() }}",
                LayerOnly,
                method,
                "value of type undefined is not callable",
            ),
        ] {
            let error = env.render_string(source, minijinja::context! { n => 3 });
            let error = error.unwrap_err();
            assert_eq!(error.kind, kind, "{source}: {error:?}");
            assert_eq!(error.construct, construct, "{source}");
            assert_eq!(error.detail, detail, "{source}");
        }
    }

    /// Jinja2 renders all of these but the import of a template that does not
    /// exist; the texts in the comments are its own.
    //
    // oracle: `S5b/plan5b2/probes/p03_import_block_macro.out`.
    #[test]
    fn an_import_of_a_block_holding_macro_is_named() {
        use TemplateFailure::{LayerOnly, Shared};

        const M: &str = "{% macro box() %}[{% block i %}base{% endblock %}]{% endmacro %}\
                         {% macro plain() %}P{% endmacro %}";
        let included = "\n{% from \"m.html\"\n import box %}";
        let env = CompatEnv::new(templates(&[("m.html", M), ("i.html", included)]));
        let render = |source: &str| env.render_string(source, ().into());

        let error = render("{% include \"i.html\" %}").unwrap_err();
        assert_eq!(error.construct, IMPORTED_BLOCK_MACRO);
        assert_eq!((error.template.as_str(), error.line), ("i.html", Some(2)));
        for (source, line) in [
            // <[base]>
            ("{% from \"m.html\" import box %}<{{ box() }}>", 1),
            // <[base]>
            ("{% from \"m.html\" import box as b %}<{{ b() }}>", 1),
            // <y>
            (
                "{% from \"m.html\" import box %}<{% if box %}y{% else %}n{% endif %}>",
                1,
            ),
            // <P>
            ("{% from \"m.html\" import plain, box %}<{{ plain() }}>", 1),
            // <[base]>
            (
                "{% from \"m.html\" import box with context %}<{{ box() }}>",
                1,
            ),
            // <[base]>
            (
                "{% set t = \"m.html\" %}{% from t import box %}<{{ box() }}>",
                1,
            ),
            // Nothing.
            ("\n\n{%- from \"m.html\"\n   import box %}", 3),
        ] {
            let error = render(source).unwrap_err();
            assert_eq!(error.kind, LayerOnly, "{source}");
            assert_eq!(error.construct, IMPORTED_BLOCK_MACRO, "{source}");
            assert_eq!(error.detail, "macro box of 'm.html'", "{source}");
            assert_eq!(error.template, STRING_TEMPLATE, "{source}");
            assert_eq!(error.line, Some(line), "{source}");
        }
        for (source, expected) in [
            ("{% from \"m.html\" import plain %}<{{ plain() }}>", "<P>"),
            (
                "{% if false %}{% from \"m.html\" import box %}{% endif %}<ok>",
                "<ok>",
            ),
            (
                "{% from \"m.html\" import nosuch %}<{{ nosuch is defined }}>",
                "<False>",
            ),
        ] {
            assert_eq!(render(source).unwrap().text, expected, "{source}");
        }
        let error = render("{% from \"absent.html\" import box %}").unwrap_err();
        assert_eq!(
            (error.kind, error.construct.as_str()),
            (Shared, MISSING_TEMPLATE)
        );

        let notice = "template '<string>', line 1: import of a template with block-holding \
                      macros: 'm.html' defines box, which the imported name does not have in \
                      sphinx-ultra"
            .to_string();
        for (source, expected) in [
            // <y>
            (
                "{% import \"m.html\" as m %}<{% if m.box %}y{% else %}n{% endif %}>",
                "<n>",
            ),
            ("{% import \"m.html\" as m %}<{{ m.plain() }}>", "<P>"),
        ] {
            let rendered = render(source).unwrap();
            assert_eq!(rendered.text, expected, "{source}");
            let notices = &rendered.notices;
            assert!(notices.contains(&notice), "{source}: {notices:?}");
        }
        // A tag that runs twice is reported once. Jinja2: <[base]>.
        let twice = "{% for i in [1, 2] %}{% import \"m.html\" as m %}{% endfor %}";
        let error = render(&format!("{twice}<{{{{ m.box() }}}}>")).unwrap_err();
        assert_eq!(error.notices.iter().filter(|n| **n == notice).count(), 1);
        let error = render("{% import \"m.html\" as m %}<{{ m.box() }}>").unwrap_err();
        assert_eq!(error.kind, LayerOnly);
        assert_eq!(error.construct, PYTHON_METHOD_OR_OPERATOR);
        assert_eq!(error.detail, "map has no method named box");
    }

    /// The guard wraps the expression of the tag: it runs once, at its line.
    //
    // oracle: `S5b/t16c/probe_guard_once.out`.
    #[test]
    fn an_import_evaluates_its_template_once() {
        let env = CompatEnv::new(templates(&[
            ("p.html", "{% macro f() %}<f>{% endmacro %}"),
            ("q.html", "{% macro f() %}<q>{% endmacro %}"),
        ]));
        let render = |source: &str| env.render_string(source, ().into());
        for (source, expected, warnings) in [
            (
                "{% from (\"p.html\" if accesskey(\"a\") else \"q.html\") import f with context %}\
                 {{ f() }}",
                "<f>",
                &[][..],
            ),
            (
                "{% import (\"p.html\" if accesskey(\"a\") else \"q.html\") as m with context %}\
                 {{ m.f() }}",
                "<f>",
                &[],
            ),
            (
                "{% for i in [1,1,2] %}{% from (\"p.html\" if loop.changed(i) else \"q.html\") \
                 import f with context %}{{ f() }}{% endfor %}",
                "<f><q><f>",
                &[],
            ),
            (
                "{% from warning(\"x\") or \"p.html\" import f with context %}{{ f() }}",
                "<f>",
                &["x"],
            ),
        ] {
            let rendered = render(source).unwrap();
            assert_eq!(rendered.text, expected, "{source}");
            assert_eq!(rendered.warnings, warnings, "{source}");
        }
        let error = render("a\n{% from\n\n \"x\"|nope import f %}").unwrap_err();
        assert_eq!(error.construct, UNDEFINED_NAME);
        assert_eq!(error.line, Some(4));

        // What is no expression alone is none in the call of the guard.
        for tag in [
            "from \"absent\" ignore missing import f",
            "from \"p.html\", \"q.html\" import f",
            "from *[\"p.html\"] import f",
            "from ) or (\"p.html\" import f",
            "from \"p.html\") or (\"q.html\" import f",
            "from x=\"p.html\" import f",
        ] {
            let error = render(&format!("\n{{% {tag} %}}")).unwrap_err();
            assert_eq!(error.kind, TemplateFailure::Shared, "{tag}");
            assert_eq!(error.construct, TEMPLATE_SYNTAX, "{tag}");
            assert_eq!(error.line, Some(2), "{tag}");
        }
    }

    /// A macro of minijinja holds the outer names its body uses, and an import
    /// tag is not searched for them. Its white space and lines stay too.
    //
    // oracle: `S5b/t16c/probe_closure.out`.
    #[test]
    fn an_import_in_a_macro_body_sees_the_outer_names() {
        let env = CompatEnv::new(templates(&[
            ("p.html", "{% macro f() %}<f>{% endmacro %}"),
            ("q.html", "{% macro f() %}<q>{% endmacro %}"),
            ("a%}b", "{% macro f() %}<s>{% endmacro %}"),
        ]));
        let render = |source: &str| env.render_string(source, ().into());
        let in_macro = |tag: &str| {
            format!(
                "{{% set t = \"p.html\" %}}{{% set p = \"p\" %}}\
                 {{% macro o() %}}{{% {tag} %}}{{{{ f() }}}}{{% endmacro %}}{{{{ o() }}}}"
            )
        };
        let sources = [
            (
                in_macro("from t or \"q.html\" import f with context"),
                "<f>",
            ),
            (in_macro("from t import f with context"), "<f>"),
            (
                in_macro("from \"a%}b\" if t else \"q.html\" import f with context"),
                "<s>",
            ),
            (
                in_macro("from p\n ~ \".html\"\n import f with context"),
                "<f>",
            ),
            (
                "{% set t = \"p.html\" %}{% macro o() %}\
                 {% import (\"p.html\" if t else \"q.html\") as m with context %}{{ m.f() }}\
                 {% endmacro %}{{ o() }}"
                    .to_string(),
                "<f>",
            ),
            (
                "{% set t = \"p.html\" %}{% macro w() %}[{{ caller() }}]{% endmacro %}\
                 {% call w() %}{% from t import f with context %}{{ f() }}{% endcall %}"
                    .to_string(),
                "[<f>]",
            ),
            (
                "{% macro o() %}{% from caller() import f with context %}{{ f() }}{% endmacro %}\
                 {% call o() %}p.html{% endcall %}"
                    .to_string(),
                "<f>",
            ),
        ];
        let outside = [
            (
                "a \n {%- from \"p.html\" import f with context %} \n b{{ f() }}",
                "a \n b<f>",
            ),
            (
                "a \n {%- from \"p.html\" import f with context -%} \n b{{ f() }}",
                "ab<f>",
            ),
            (
                "a \n {% from \"p.html\" import f with context -%} \n b{{ f() }}",
                "a \n b<f>",
            ),
            (
                "a \n {%- import \"p.html\" as m with context -%} \n b{{ m.f() }}",
                "ab<f>",
            ),
            (
                "a \n {%+ from \"p.html\" import f with context +%} \n b{{ f() }}",
                "a \n  \n b<f>",
            ),
        ];
        let outside = outside.map(|(source, expected)| (source.to_string(), expected));
        let mut mismatches = Vec::new();
        for (source, expected) in sources.into_iter().chain(outside) {
            match render(&source) {
                Ok(rendered) if rendered.text == expected => {}
                other => mismatches.push(format!("{source}: {other:?}")),
            }
        }
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));

        for (source, construct) in [
            // After the tag, and in its expression.
            (
                "{% from\n \"p.html\"\n import f with context %}\n{{ 1|nope }}",
                UNDEFINED_NAME,
            ),
            ("\n{% from\n\n \"x\" ~ ~ \"y\" import f %}", TEMPLATE_SYNTAX),
        ] {
            let error = render(source).unwrap_err();
            assert_eq!(error.construct, construct, "{source}");
            assert_eq!(error.line, Some(4), "{source}");
        }
    }

    /// Jinja2 exports the macros of the templates an imported one extends:
    /// `y`, `[base]` and `P` here.
    //
    // oracle: `S5b/t16c/probe_guard_once.out`.
    #[test]
    fn an_import_sees_the_macros_of_the_extends_chain() {
        const M: &str = "{% macro box() %}[{% block i %}base{% endblock %}]{% endmacro %}\
                         {% macro plain() %}P{% endmacro %}";
        let env = CompatEnv::new(templates(&[
            ("m.html", M),
            ("kid.html", "{% extends \"m.html\" %}"),
            ("kid2.html", "{% extends \"kid.html\" %}"),
            (
                "over.html",
                "{% extends \"m.html\" %}{% macro box() %}plain box{% endmacro %}",
            ),
        ]));
        let render = |source: &str| env.render_string(source, ().into());
        for kid in ["kid.html", "kid2.html"] {
            for rest in [
                "{% if box %}y{% else %}n{% endif %}",
                "{{ box() }}",
                "{{ plain() }}",
            ] {
                let source = format!("{{% from \"{kid}\" import plain, box %}}{rest}");
                let error = render(&source).unwrap_err();
                assert_eq!(error.kind, TemplateFailure::LayerOnly, "{source}");
                assert_eq!(error.construct, IMPORTED_BLOCK_MACRO, "{source}");
                assert_eq!(error.detail, format!("macro box of '{kid}'"), "{source}");
            }
            let plain = format!("{{% from \"{kid}\" import plain %}}{{{{ plain() }}}}");
            assert_eq!(render(&plain).unwrap().text, "P", "{plain}");

            let source = format!(
                "{{% import \"{kid}\" as k %}}{{% if k.box %}}y{{% else %}}n{{% endif %}}\
                 {{{{ k.plain() }}}}"
            );
            let rendered = render(&source).unwrap();
            assert_eq!(rendered.text, "nP", "{source}");
            let notice = format!(
                "template '<string>', line 1: import of a template with block-holding macros: \
                 '{kid}' defines box, which the imported name does not have in sphinx-ultra"
            );
            assert!(rendered.notices.contains(&notice), "{:?}", rendered.notices);
        }
        // The parent's macro wins in Jinja2, `[base]`. The child is refused.
        for tag in ["from \"over.html\" import box", "import \"over.html\" as k"] {
            let error = render(&format!("{{% {tag} %}}")).unwrap_err();
            assert_eq!(error.kind, TemplateFailure::Rejected, "{tag}");
            assert_eq!(error.construct, BLOCK_MACRO_REDEFINED, "{tag}");
            assert_eq!(error.template, "over.html", "{tag}");
        }
    }

    /// Jinja2 renders the first group, `X` or `[base]`: a tag binds the name
    /// to a value the layer lacks. In the second it fails too, with
    /// `'nope' is undefined`.
    #[test]
    fn a_name_a_tag_binds_is_no_undefined_name() {
        use TemplateFailure::{LayerOnly, Shared};

        let macros = "{% macro box() %}[{% block i %}base{% endblock %}]{% endmacro %}";
        let env = CompatEnv::new(templates(&[("m", macros)]));
        let failure = |source: &str| {
            let error = env.render_string(source, ().into()).unwrap_err();
            (error.kind, error.construct, error.detail)
        };
        for source in [
            "{% with up = \"x\".upper %}{{ up() }}{% endwith %}",
            "{% with a = \"up\", b = \"x\".upper %}{{ b() }}{% endwith %}",
            "{% for f in [\"x\".upper] %}{{ f() }}{% endfor %}",
            "{% for a, f in [(1, \"x\".upper)] %}{{ f() }}{% endfor %}",
            "{% macro m(f) %}{{ f() }}{% endmacro %}{{ m(\"x\".upper) }}",
            "{% macro m(f=\"x\".upper) %}{{ f() }}{% endmacro %}{{ m() }}",
            "{% macro m() %}{{ caller(\"x\".upper) }}{% endmacro %}\
             {% call(f) m() %}{{ f() }}{% endcall %}",
            "{% import \"m\" as m %}{% with b = m.box %}{{ b() }}{% endwith %}",
        ] {
            let detail = "value of type undefined is not callable".to_string();
            let expected = (LayerOnly, PYTHON_METHOD_OR_OPERATOR.to_string(), detail);
            assert_eq!(failure(source), expected, "{source}");
        }
        for source in [
            "{% with a = \"nope\" %}{{ nope() }}{% endwith %}",
            "{% for a in [\"nope\"] %}{{ nope() }}{% endfor %}",
            "{% macro m(a=\"nope\") %}{{ nope.x() }}{% endmacro %}{{ m() }}",
            "{% macro m() %}{{ caller() }}{% endmacro %}{% call m() %}{{ nope() }}{% endcall %}",
        ] {
            let detail = "nope is unknown".to_string();
            let expected = (Shared, UNDEFINED_NAME.to_string(), detail);
            assert_eq!(failure(source), expected, "{source}");
        }
    }

    #[test]
    fn a_failed_render_keeps_its_warnings_and_notices() {
        let env = CompatEnv::new(templates(&[("i", "{% import \"m\" as m %}"), ("m", "")]));
        let source = "{{ warning('seen') }}{% include \"i\" %}{{ nope() }}";
        let notices = || {
            let error = env.render_string(source, ().into()).unwrap_err();
            assert_eq!(error.construct, UNDEFINED_NAME);
            assert_eq!(error.warnings, ["seen"]);
            error.notices
        };
        let first = notices();
        assert_eq!(first.len(), 1);
        assert!(
            first[0].starts_with("template 'i', line 1: "),
            "{}",
            first[0]
        );
        // The included template is loaded once.
        assert_eq!(notices(), [""; 0]);
    }

    #[test]
    fn compat_env_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<CompatEnv>();
    }
}
