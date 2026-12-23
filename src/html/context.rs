//! What a template sees: Sphinx's `builder.globalcontext`
//! (`SP/sphinx/builders/html/__init__.py:425-558`), a document's own names
//! (`:564-642`) and what `handle_page` adds for each page (`:1079-1206`).

use std::collections::BTreeMap;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use minijinja::value::{from_args, Kwargs, ValueKind};
use minijinja::Value;

use super::assets::{add_js_file, css_tag, js_tag, AssetLists, Attributes, JsFile, Priority};
#[cfg(test)]
use super::assets::{asset_lists, CssFile};
use super::builder::dlpath;
#[cfg(test)]
use super::config::{config_inited, correct_copyright_year};
use super::config::{default_of, Copyright, HtmlConfig};
#[cfg(test)]
use super::jinja::capture::{self, CapturedCase};
#[cfg(test)]
use super::jinja::globals::{py_str_value, without_names};
use super::jinja::globals::{to_value, tuple_value};
use super::jinja::{failure, unsupported, warnings_so_far, TemplateFailure, RENDER_FAILURE};
use super::page::{is_utf8_spelling, sidebars, PageCx};
use super::pytext::{py_json_dumps, PyLiteral};
use super::static_files::warning;
#[cfg(test)]
use super::theme::load_theme;
use super::translator::media::NO_IMAGES;
use super::translator::{render_partial, Output, WriteCx};
use super::{uri, HtmlBuild, HtmlError};
use crate::config::BuildConfig;
use crate::diagnostics::{Category, Diagnostic, DiagnosticSink, Location, Severity};
use crate::doctree::{kinds, Doctree, Node, Span};
use crate::env::toctree::{
    document_toc, global_toctree_for_doc, tocdepth, toctree_copies, GlobalToctreeOptions,
    ToctreeLocations,
};
use crate::env::DocPaths;
#[cfg(test)]
use crate::pydate::FixedClock;
use crate::pydate::{format_date, BabelRejects, Clock};
use crate::pyformat;
use crate::read::BuildDate;
use crate::rst::{LogLocation, SphinxCrash};
use crate::utils::py_repr_str;

/// The names a template sees. A Python dict: a key set again keeps its
/// position.
#[derive(Debug, Clone)]
pub(crate) struct Context(Vec<(String, Value)>);

impl Context {
    pub(crate) fn new() -> Context {
        Context(Vec::new())
    }

    pub(crate) fn set(&mut self, key: &str, value: Value) {
        match self.0.iter_mut().find(|(known, _)| known == key) {
            Some((_, known)) => *known = value,
            None => self.0.push((key.to_string(), value)),
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Value> {
        let (_, value) = self.0.iter().find(|(known, _)| known == key)?;
        Some(value)
    }

    pub(crate) fn update(&mut self, other: &Context) {
        for (key, value) in &other.0 {
            self.set(key, value.clone());
        }
    }

    #[cfg(test)]
    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(key, _)| key.as_str())
    }

    /// The context a template is rendered with, in the same order.
    pub(crate) fn to_value(&self) -> Value {
        let items = self.0.iter();
        items
            .map(|(key, value)| (key.as_str(), value.clone()))
            .collect()
    }
}

/// An index of a domain that has content
/// (`SP/sphinx/builders/html/__init__.py:443-468`).
#[derive(Debug, Clone)]
pub(crate) struct DomainIndexLink {
    /// `<domain>-<index>`, the name of its page.
    pub(crate) name: String,
    pub(crate) localname: String,
    /// The text of its link; an index without one has no link.
    pub(crate) shortname: Option<String>,
}

/// What [`global_context`] is made of.
pub(crate) struct GlobalInputs<'a> {
    pub(crate) config: &'a HtmlConfig,
    /// The options of the theme under `html_theme_options`.
    pub(crate) theme_options: &'a [(String, PyLiteral)],
    pub(crate) assets: &'a AssetLists,
    pub(crate) last_updated: Option<String>,
    pub(crate) domain_indices: &'a [DomainIndexLink],
}

/// `builder.globalcontext` (`SP/sphinx/builders/html/__init__.py:518-558`):
/// the builder's 33 names in Sphinx's order, a `theme_<option>` per option
/// of the theme, then `html_context`, which may set any of them again but
/// `css_files` and `script_files` (a documented divergence).
pub(crate) fn global_context(inputs: &GlobalInputs<'_>) -> Context {
    let GlobalInputs {
        config,
        theme_options,
        assets,
        last_updated,
        domain_indices,
    } = inputs;
    let text = |text: &str| Value::from(text);
    let strings = |items: &[String]| -> Vec<Value> { items.iter().map(|i| text(i)).collect() };

    let mut context = Context::new();
    let mut set = |key: &str, value: Value| context.set(key, value);
    set("embedded", false.into());
    set("project", text(&config.project));
    set("release", config.release.replace(['\r', '\n'], "").into());
    set("version", text(&config.version));
    set("last_updated", last_updated.clone().into());
    set(
        "copyright",
        match &config.copyright {
            Copyright::Str(line) => text(line),
            Copyright::Tuple(lines) => tuple_value(strings(lines)),
        },
    );
    set("master_doc", text(&config.root_doc));
    set("root_doc", text(&config.root_doc));
    set("use_opensearch", text(""));
    set("docstitle", to_value(&config.docstitle));
    set("shorttitle", to_value(&config.shorttitle));
    set("show_copyright", config.html_show_copyright.into());
    let show_search_summary = config.html_show_search_summary;
    set("show_search_summary", show_search_summary.into());
    set("show_sphinx", config.html_show_sphinx.into());
    set("has_source", to_value(&config.has_source));
    set("show_source", config.html_show_sourcelink.into());
    set("sourcelink_suffix", text(&config.html_sourcelink_suffix));
    set("file_suffix", text(".html"));
    set("link_suffix", text(".html"));
    let script_files = assets.script_files.iter().cloned();
    set(
        "script_files",
        script_files.map(Value::from_object).collect(),
    );
    // `convert_locale_to_language_tag`.
    set("language", config.language.replace('_', "-").into());
    let css_files = assets.css_files.iter().cloned();
    set("css_files", css_files.map(Value::from_object).collect());
    set("sphinx_version", text("9.1.0"));
    let version = |[major, minor, micro]: [i64; 3]| {
        tuple_value(vec![
            major.into(),
            minor.into(),
            micro.into(),
            text("final"),
            0.into(),
        ])
    };
    set("sphinx_version_tuple", version([9, 1, 0]));
    set("docutils_version_info", version([0, 22, 4]));
    set("styles", strings(&assets.styles).into());
    set("rellinks", rellinks(config, domain_indices).into());
    set("builder", text("html"));
    set("parents", Vec::<Value>::new().into());
    set("logo_url", text(static_name(config.html_logo.as_deref())));
    set("logo_alt", format!("Logo of {}", config.project).into());
    let favicon = static_name(config.html_favicon.as_deref());
    set("favicon_url", text(favicon));
    set("html5_doctype", true.into());

    for (option, value) in *theme_options {
        set(&format!("theme_{option}"), to_value(value));
    }
    for (key, value) in &config.html_context {
        // Not supported: `config::notices` says that they are ignored.
        if !matches!(key.as_str(), "css_files" | "script_files") {
            set(key, to_value(value));
        }
    }
    context
}

/// The links to the indices: page, title, access key and text of each
/// (`SP/sphinx/builders/html/__init__.py:494-505`).
fn rellinks(config: &HtmlConfig, domain_indices: &[DomainIndexLink]) -> Vec<Value> {
    let link = |fields: [&str; 4]| tuple_value(fields.into_iter().map(Value::from).collect());
    let general = config
        .html_use_index
        .then(|| link(["genindex", "General Index", "I", "index"]));
    let of_domains = domain_indices.iter().filter_map(|index| {
        let shortname = index.shortname.as_deref()?;
        Some(link([&index.name, &index.localname, "", shortname]))
    });
    general.into_iter().chain(of_domains).collect()
}

/// The name in `_static` of the logo or the favicon, or its URL
/// (`SP/sphinx/builders/html/__init__.py:482-490`); empty without one.
fn static_name(file: Option<&str>) -> &str {
    let file = file.unwrap_or_default();
    if file.contains("://") {
        return file;
    }
    file.rsplit('/').next().unwrap_or_default()
}

/// What the functions of one page's context share. A template function is
/// `'static`: it holds an `Arc` of this and borrows nothing of the page.
pub(crate) struct PageShared {
    pub(crate) build: Arc<HtmlBuild>,
    pub(crate) paths: Arc<DocPaths>,
    pub(crate) pagename: String,
    raised: Mutex<Option<String>>,
    /// Each with the number of the template's `warning()` calls before it.
    records: Mutex<Vec<(usize, Diagnostic)>>,
}

impl PageShared {
    pub(crate) fn new(cx: &PageCx<'_>) -> PageShared {
        PageShared {
            build: Arc::clone(cx.build),
            paths: Arc::clone(cx.paths),
            pagename: cx.pagename.to_string(),
            raised: Mutex::default(),
            records: Mutex::default(),
        }
    }

    /// Ends the render as an exception raised inside a function of the
    /// context ends Sphinx's: `reason` is the `repr` of the exception. The
    /// first one is kept; the error returned stops the template.
    pub(crate) fn raise(&self, reason: String) -> minijinja::Error {
        let error = failure(TemplateFailure::Shared, RENDER_FAILURE, reason.as_str());
        let mut raised = self.raised.lock().unwrap_or_else(PoisonError::into_inner);
        raised.get_or_insert(reason);
        error
    }

    /// A record a function logs while the template runs. It reaches the sink
    /// of the page after the `warning()` calls the template made before.
    pub(crate) fn record(&self, record: Diagnostic) {
        let mut records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        records.push((warnings_so_far(), record));
    }

    /// What [`Self::raise`] kept.
    pub(crate) fn take_raised(&self) -> Option<String> {
        let mut raised = self.raised.lock().unwrap_or_else(PoisonError::into_inner);
        raised.take()
    }

    /// What [`Self::record`] kept, each with the number of `warning()` calls
    /// before it.
    pub(crate) fn take_records(&self) -> Vec<(usize, Diagnostic)> {
        let mut records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut records)
    }

    fn pathto(&self, otheruri: &str, resource: bool) -> String {
        self.build.uris.pathto(&self.pagename, otheruri, resource)
    }
}

/// The context of a page (`handle_page`,
/// `SP/sphinx/builders/html/__init__.py:1079-1206`): the global one, the
/// names every page has, those of `addctx`, then what the listeners of
/// `html-page-context` change.
///
/// Under the fallback theme a sidebar no template directory has can be one of
/// the project's own theme: it is left out, and `notice` is told.
pub(super) fn page_context_with(
    cx: &PageCx<'_>,
    shared: &Arc<PageShared>,
    addctx: &Context,
    sink: &mut DiagnosticSink,
    notice: &dyn Fn(&str),
) -> Result<Context, HtmlError> {
    let build = cx.build;
    let config = &build.config;
    let mut context = build.global.clone();
    context.set("pagename", cx.pagename.into());
    context.set("current_page_name", cx.pagename.into());
    let encoding = config.html_output_encoding.as_str();
    let is_utf8 = is_utf8_spelling(encoding);
    context.set("encoding", if is_utf8 { encoding } else { "utf-8" }.into());
    context.set("pageurl", page_url(cx).into());
    context.set("pathto", page_function(shared, "pathto", call_pathto));
    context.set("hasdoc", page_function(shared, "hasdoc", call_hasdoc));
    context.set("toctree", page_function(shared, "toctree", call_toctree));
    let default = &build.theme.sidebar_templates;
    let (mut sidebars, messages) = sidebars(default, &config.html_sidebars, cx.pagename);
    for message in messages {
        sink.push_next(warning(message));
    }
    if let Some(theme) = &build.unbuilt_theme {
        sidebars.retain(|name| {
            let known = build.templates.has_template(name);
            if !known {
                let text = format!(
                    "html_sidebars names the template {}, which sphinx-ultra does not have: \
                     html_theme {} is not built in and the build uses alabaster; the sidebar is \
                     left out",
                    py_repr_str(name),
                    py_repr_str(theme)
                );
                build.notice_once(text, notice);
            }
            known
        });
    }
    context.set("sidebars", sidebars.into());
    context.update(addctx);
    let content_root = build.uris.content_root(cx.pagename);
    context.set("content_root", content_root.into());
    context.set("css_tag", page_function(shared, "css_tag", call_css_tag));
    context.set("js_tag", page_function(shared, "js_tag", call_js_tag));

    set_resource_paths(&mut context, shared).map_err(|crash| cx.crash(crash))?;
    let mut script_files = build.assets.script_files.clone();
    let has_maths = context.get("has_maths_elements");
    let has_maths = has_maths.is_some_and(Value::is_true);
    mathjax_scripts(build, has_maths, &mut script_files, sink).map_err(|error| match error {
        HtmlError::Crash(crash) => cx.crash(crash),
        error => error,
    })?;
    alabaster_context(&mut context, config);

    let mut css_files = build.assets.css_files.clone();
    script_files.sort_by_key(|file| file.priority.clone());
    css_files.sort_by_key(|file| file.priority.clone());
    let script_files = script_files.into_iter().map(Value::from_object);
    context.set("script_files", script_files.collect());
    let css_files = css_files.into_iter().map(Value::from_object);
    context.set("css_files", css_files.collect());
    Ok(context)
}

/// [`page_context_with`], its NOTICEs on stderr.
#[cfg(test)]
pub(crate) fn page_context(
    cx: &PageCx<'_>,
    shared: &Arc<PageShared>,
    addctx: &Context,
    sink: &mut DiagnosticSink,
) -> Result<Context, HtmlError> {
    page_context_with(cx, shared, addctx, sink, &super::notice)
}

/// `pageurl` (`:1087-1092`): `posixpath.join(html_baseurl, target_uri)`,
/// `None` without a base.
fn page_url(cx: &PageCx<'_>) -> Option<String> {
    let base = &cx.build.config.html_baseurl;
    let slash = if base.ends_with('/') { "" } else { "/" };
    let uri = cx.build.uris.target_uri(cx.pagename);
    (!base.is_empty()).then(|| format!("{base}{slash}{uri}"))
}

/// A function of the context: the positional and the keyword arguments of
/// the call, in order. `None` for a call this crate does not model.
type PageFunction =
    fn(&PageShared, &[Value], &[(String, Value)]) -> Option<Result<Value, minijinja::Error>>;

fn page_function(shared: &Arc<PageShared>, name: &'static str, function: PageFunction) -> Value {
    let shared = Arc::clone(shared);
    Value::from_function(move |args: &[Value]| -> Result<Value, minijinja::Error> {
        let (positional, keywords): (&[Value], Kwargs) = from_args(args)?;
        let keywords = keywords
            .args()
            .map(|key| Ok((key.to_string(), keywords.get(key)?)))
            .collect::<Result<Vec<(String, Value)>, minijinja::Error>>()?;
        function(&shared, positional, &keywords).unwrap_or_else(|| {
            Err(unsupported(format!(
                "{name}() called with arguments sphinx-ultra does not model"
            )))
        })
    })
}

/// `pathto(otheruri, resource=False)` (`:1094-1108`).
fn call_pathto(
    page: &PageShared,
    args: &[Value],
    kwargs: &[(String, Value)],
) -> Option<Result<Value, minijinja::Error>> {
    let (otheruri, resource) = match (args, kwargs) {
        ([otheruri], []) => (otheruri, false),
        ([otheruri, resource], []) => (otheruri, resource.is_true()),
        ([otheruri], [(key, resource)]) if key == "resource" => (otheruri, resource.is_true()),
        _ => return None,
    };
    let uri = page.pathto(otheruri.as_str()?, resource);
    Some(Ok(uri.into()))
}

/// `hasdoc(name)` (`:1112-1117`). A domain index is no document.
fn call_hasdoc(
    page: &PageShared,
    args: &[Value],
    kwargs: &[(String, Value)],
) -> Option<Result<Value, minijinja::Error>> {
    let ([name], []) = (args, kwargs) else {
        return None;
    };
    let name = name.as_str()?;
    let build = &page.build;
    let has = build.toc_env.all_docs.contains_key(name)
        || name == "search"
        || (name == "genindex" && build.config.html_use_index);
    Some(Ok(has.into()))
}

/// `toctree(**kwargs)` (`:1121`).
fn call_toctree(
    page: &PageShared,
    args: &[Value],
    kwargs: &[(String, Value)],
) -> Option<Result<Value, minijinja::Error>> {
    let toctree = args.is_empty().then(|| sidebar_toctree(page, kwargs))?;
    Some(toctree.map(Value::from).map_err(|e| page.raise(e)))
}

/// `css_tag(css)` (`:1130-1145`).
fn call_css_tag(
    page: &PageShared,
    args: &[Value],
    kwargs: &[(String, Value)],
) -> Option<Result<Value, minijinja::Error>> {
    let ([css], []) = (args, kwargs) else {
        return None;
    };
    let pathto = |uri: &str, resource: bool| page.pathto(uri, resource);
    let tag = css_tag(css.downcast_object_ref()?, &pathto, &page.build.checksums);
    Some(tag.map(Value::from).map_err(|e| page.raise(tag_reason(e))))
}

/// `js_tag(js)` (`:1149-1178`): of a script, or of the path of one.
fn call_js_tag(
    page: &PageShared,
    args: &[Value],
    kwargs: &[(String, Value)],
) -> Option<Result<Value, minijinja::Error>> {
    let ([js], []) = (args, kwargs) else {
        return None;
    };
    let pathto = |uri: &str, resource: bool| page.pathto(uri, resource);
    if let Some(path) = js.as_str() {
        let tag = format!("<script src=\"{}\"></script>", pathto(path, true));
        return Some(Ok(tag.into()));
    }
    let tag = js_tag(js.downcast_object_ref()?, &pathto, &page.build.checksums);
    Some(tag.map(Value::from).map_err(|e| page.raise(tag_reason(e))))
}

/// The `repr` of the exception behind an error of `Checksums::of`, which
/// gives that of an `OSError` and the message of its `ThemeError`.
fn tag_reason(text: String) -> String {
    if text.starts_with("Local asset file paths must not contain query strings: ") {
        return format!("ThemeError({})", py_repr_str(&text));
    }
    text
}

/// The value `html_context` sets for `key`.
fn html_context_value<'c>(config: &'c HtmlConfig, key: &str) -> Option<&'c PyLiteral> {
    let mut entries = config.html_context.iter();
    let (_, value) = entries.find(|(name, _)| name == key)?;
    Some(value)
}

/// `setup_resource_paths` (`:1329-1347`). It fails on a true value that is
/// no `str`, which only `html_context` can give.
fn set_resource_paths(context: &mut Context, page: &PageShared) -> Result<(), SphinxCrash> {
    for key in ["favicon_url", "logo_url"] {
        let value = html_context_value(&page.build.config, key);
        if let Some(value) = value.filter(|value| value.is_truthy()) {
            check_path(value).map_err(|cause| {
                let (category, handler) = (
                    "Extension error (sphinx.builders.html)",
                    "setup_resource_paths",
                );
                SphinxCrash::extension_error(category, handler, "html-page-context", &cause)
            })?;
        }
        let file = context.get(key).and_then(Value::as_str);
        if let Some(file) = file.filter(|file| !file.is_empty() && !file.contains("://")) {
            let url = page.pathto(&format!("_static/{file}"), true);
            context.set(key, url.into());
        }
    }
    Ok(())
}

/// Whether the hook can read a true `value`. `Err` is the message of the
/// `TypeError` of `'://' in value` or, where that is false, of
/// `'_static/' + value`.
fn check_path(value: &PyLiteral) -> Result<(), String> {
    let is_url = match value {
        PyLiteral::Str(_) => return Ok(()),
        PyLiteral::List(items) | PyLiteral::Tuple(items) => {
            (items.iter()).any(|item| matches!(item, PyLiteral::Str(text) if text == "://"))
        }
        PyLiteral::Dict(_) => value.get("://").is_some(),
        _ => {
            let type_name = value.type_name();
            return Err(format!("argument of type '{type_name}' is not iterable"));
        }
    };
    if is_url {
        return Ok(());
    }
    let type_name = value.type_name();
    Err(format!(
        "can only concatenate str (not \"{type_name}\") to str"
    ))
}

/// `update_context` of alabaster (`SP/alabaster/__init__.py:15-27`), which
/// listens under every theme.
fn alabaster_context(context: &mut Context, config: &HtmlConfig) {
    context.set("alabaster_version", "1.0.0".into());
    let info = tuple_value(vec![1.into(), 0.into(), 0.into()]);
    context.set("alabaster_version_info", info);
    let mut options = config.html_theme_options.iter();
    if let Some((_, shown)) = options.find(|(name, _)| name == "show_powered_by") {
        let shown = match shown {
            PyLiteral::Str(text) => text.to_lowercase() == "true",
            value => value.is_truthy(),
        };
        context.set("show_sphinx", shown.into());
    }
}

/// The default priority of a script
/// (`SP/sphinx/builders/html/_assets.py:73`).
const SCRIPT_PRIORITY: i64 = 500;

/// `install_mathjax` (`SP/sphinx/ext/mathjax.py:81-139`): the scripts a page
/// adds to those of every page. Called for every page.
///
/// The values for MathJax 2 and `mathjax_config_path` are not supported
/// (`config::notices` says so): they add no script, and the loader is
/// deferred whatever they are.
fn mathjax_scripts(
    build: &HtmlBuild,
    has_maths: bool,
    script_files: &mut Vec<JsFile>,
    _sink: &mut DiagnosticSink,
) -> Result<(), HtmlError> {
    let config = &build.config;
    if !config.mathjax_path.is_truthy() {
        // Sphinx's hook does nothing under another renderer.
        if build.other_math_renderer {
            return Ok(());
        }
        let message = "mathjax_path config value must be set for the mathjax extension to work";
        return Err(HtmlError::Crash(SphinxCrash {
            category: Some("Extension error"),
            deliberate: true,
            ..SphinxCrash::python(
                "sphinx.errors.ExtensionError",
                message.to_string(),
                LogLocation::None,
            )
        }));
    }
    if !has_maths {
        return Ok(());
    }
    let configs = [&config.mathjax3_config, &config.mathjax4_config];
    for value in configs.into_iter().flatten().filter(|v| v.is_truthy()) {
        let body = PyLiteral::Str(format!("window.MathJax = {}", py_json_dumps(value)));
        let attributes = vec![("body".to_string(), body)];
        add_js_file(script_files, "", SCRIPT_PRIORITY.into(), attributes);
    }
    let (mut path, priority, attributes) = loader(&config.mathjax_path, &config.mathjax_options)?;
    let default = default_of("mathjax_path");
    if let (true, Some(PyLiteral::Str(default))) = (build.other_math_renderer, &default) {
        // The options can be printed (`default_failing_mathjax_values`), so
        // only the checksum of the file can fail the tag.
        let mut loaders = Vec::new();
        add_js_file(&mut loaders, path, priority.clone(), attributes.clone());
        let pathto = |uri: &str, _| uri.to_string();
        let fails = |file| js_tag(file, &pathto, &build.checksums).is_err();
        if loaders.iter().any(fails) {
            path = default;
        }
    }
    add_js_file(script_files, path, priority, attributes);
    Ok(())
}

/// Puts the default in the place of each value of MathJax that would end the
/// build of a page with mathematics. For a build whose math renderer in
/// Sphinx is another one: Sphinx does not read these values then, and builds.
/// A path whose file cannot be linked is left to [`mathjax_scripts`], which
/// runs when the files are written. The configuration scripts cannot fail.
pub(super) fn default_failing_mathjax_values(config: &mut HtmlConfig) {
    let defaults = HtmlConfig::new(&BuildConfig::default(), Path::new(""));
    // A false path adds no script.
    if config.mathjax_path.is_truthy() && !matches!(config.mathjax_path, PyLiteral::Str(_)) {
        config.mathjax_path = defaults.mathjax_path;
    }
    let printable = |(name, value): &(String, PyLiteral)| {
        name == "body" || matches!(value, PyLiteral::None | PyLiteral::Str(_))
    };
    let path = PyLiteral::Str(String::new());
    let options = loader(&path, &config.mathjax_options);
    if !options.is_ok_and(|(_, _, attributes)| attributes.iter().all(printable)) {
        config.mathjax_options = defaults.mathjax_options;
    }
    if config.mathjax_inline.len() < 2 {
        config.mathjax_inline = defaults.mathjax_inline;
    }
    if config.mathjax_display.len() < 2 {
        config.mathjax_display = defaults.mathjax_display;
    }
}

/// The path, the priority and the attributes of the script that loads
/// MathJax, or the end of Sphinx's build.
fn loader<'c>(
    path: &'c PyLiteral,
    options: &PyLiteral,
) -> Result<(&'c str, Priority, Attributes), SphinxCrash> {
    let (path, options) = loader_arguments(path, options).map_err(|cause| {
        let category = "Extension error (sphinx.ext.mathjax)";
        SphinxCrash::extension_error(category, "install_mathjax", "html-page-context", &cause)
    })?;
    let mut priority = Priority::from(SCRIPT_PRIORITY);
    let mut attributes = Vec::new();
    for (name, value) in options {
        if name != "priority" {
            attributes.push((name, value));
            continue;
        }
        // Raised by the sort of the scripts, which follows the hook. The
        // priority it is compared with is taken to be an `int`: it is one
        // unless an entry of `html_js_files` has another.
        let message = format!(
            "'<' not supported between instances of '{}' and 'int'",
            value.type_name()
        );
        priority = Priority::of(value)
            .ok_or_else(|| SphinxCrash::python("TypeError", message, LogLocation::None))?;
    }
    Ok((path, priority, attributes))
}

/// The arguments of `add_js_file(mathjax_path, **options)`, `defer` among
/// the options unless they say how the script loads. `Err` is the message of
/// the exception the call raises.
fn loader_arguments<'c>(
    path: &'c PyLiteral,
    options: &PyLiteral,
) -> Result<(&'c str, Attributes), String> {
    let mut options = dict_of(options)?;
    let mut names = options.iter().map(|(name, _)| name.as_str());
    if !names.any(|name| matches!(name, "async" | "defer")) {
        let defer = PyLiteral::Str("defer".to_string());
        options.push(("defer".to_string(), defer));
    }
    let mut names = options.iter().map(|(name, _)| name.as_str());
    if let Some(name) = names.find(|name| matches!(*name, "self" | "filename")) {
        return Err(format!(
            "StandaloneHTMLBuilder.add_js_file() got multiple values for argument '{name}'"
        ));
    }
    match path {
        PyLiteral::Str(path) => Ok((path, options)),
        // `'://' not in filename`, then `posixpath.join('_static', filename)`.
        // One that holds the item `'://'` fails later, in the page's render.
        PyLiteral::List(_) | PyLiteral::Tuple(_) | PyLiteral::Dict(_) => Err(format!(
            "join() argument must be str, bytes, or os.PathLike object, not '{}'",
            path.type_name()
        )),
        path => Err(format!(
            "argument of type '{}' is not iterable",
            path.type_name()
        )),
    }
}

/// `dict(value)` of a true value, an empty dict for any other, as the
/// keywords of a call. `Err` is the message of the exception Python raises,
/// but for a key without a hash, which has the message of any key that is no
/// `str`.
fn dict_of(value: &PyLiteral) -> Result<Attributes, String> {
    let chars = |text: &str| -> Vec<PyLiteral> {
        let chars = text.chars();
        chars.map(|c| PyLiteral::Str(c.to_string())).collect()
    };
    let elements = match value {
        value if !value.is_truthy() => return Ok(Vec::new()),
        PyLiteral::Dict(items) => return Ok(items.clone()),
        PyLiteral::List(items) | PyLiteral::Tuple(items) => items.clone(),
        PyLiteral::Str(text) => chars(text),
        value => return Err(format!("'{}' object is not iterable", value.type_name())),
    };
    let mut items: Attributes = Vec::new();
    let mut only_strings = true;
    for (at, element) in elements.into_iter().enumerate() {
        let pair = match element {
            PyLiteral::List(pair) | PyLiteral::Tuple(pair) => pair,
            PyLiteral::Str(text) => chars(&text),
            PyLiteral::Dict(pair) => {
                let names = pair.into_iter().map(|(name, _)| PyLiteral::Str(name));
                names.collect()
            }
            _ => {
                return Err(format!(
                    "cannot convert dictionary update sequence element #{at} to a sequence"
                ))
            }
        };
        let [name, value]: [PyLiteral; 2] = pair.try_into().map_err(|pair: Vec<_>| {
            format!(
                "dictionary update sequence element #{at} has length {}; 2 is required",
                pair.len()
            )
        })?;
        let PyLiteral::Str(name) = name else {
            only_strings = false;
            continue;
        };
        match items.iter_mut().find(|(known, _)| *known == name) {
            Some((_, known)) => *known = value,
            None => items.push((name, value)),
        }
    }
    if !only_strings {
        return Err("keywords must be strings".to_string());
    }
    Ok(items)
}

/// `_get_local_toctree` (`:1022-1032`): the result of a template's
/// `toctree(**kwargs)` on a document's page or an index page, or the `repr`
/// of the exception it raises. Each call resolves the toctrees again and
/// logs their records again, as Sphinx does. Where Sphinx stops at the
/// toctree that raises, the records of the later ones are logged too.
fn sidebar_toctree(page: &PageShared, kwargs: &[(String, Value)]) -> Result<String, String> {
    let (build, paths, pagename) = (&page.build, &page.paths, page.pagename.as_str());
    let env = &build.toc_env;
    // `int(maxdepth)` runs for each toctree of the root document: without one
    // no value of it fails.
    let root_toc = env.tocs.get(&env.root_doc);
    if root_toc.is_none_or(|toc| toctree_copies(toc).is_empty()) {
        check_toctree_names(kwargs)?;
        return Ok(String::new());
    }
    let opts = toctree_options(kwargs)?;
    let locations = ToctreeLocations {
        source_dir: paths.source_dir(),
        doc2path: &|docname| paths.doc2path(docname),
        sources: &|docname| paths.sources(docname),
        include_patterns: &build.include_patterns,
        exclude_patterns: &build.config.exclude_patterns,
    };
    let relative_uri = |from: &str, to: &str| build.uris.relative_uri(from, to);
    let mut sink = DiagnosticSink::default();
    let toctree = global_toctree_for_doc(
        env,
        pagename,
        &opts,
        &relative_uri,
        &build.tags,
        &locations,
        &mut sink,
    );
    for record in sink.into_ordered() {
        page.record(record);
    }
    let Some(toctree) = toctree else {
        return Ok(String::new());
    };
    if holds_download_without_uri(&toctree) {
        // `refnode['refuri']` of every `reference` of a resolved toctree
        // (`SP/sphinx/environment/adapters/toctree.py:216`).
        return Err("KeyError('refuri')".to_string());
    }

    let source_path = paths.doc2path(pagename);
    let document = Doctree {
        root: Node::elem(kinds::DOCUMENT, Span::ZERO),
        sources: vec![source_path.display().to_string()],
    };
    let page_uri = build.uris.target_uri(pagename);
    let write = WriteCx {
        config: &build.writer,
        docname: pagename,
        doctree: &document,
        source_path: &source_path,
        srcdir: &build.srcdir,
        env,
        uris: build.uris,
        imgpath: &uri::relative_uri(&page_uri, "_images"),
        images: &NO_IMAGES,
        dlpath: &dlpath(build.uris, pagename),
    };
    let mut sink = DiagnosticSink::default();
    let text = render_partial(&write, &toctree, &mut sink);
    for record in sink.into_ordered() {
        page.record(record);
    }
    text.map_err(|crash| exception_repr(&crash))
}

/// The keyword arguments of `toctree()` as Python reads them. `Err` is the
/// `repr` of the exception a call with them raises.
pub(crate) fn toctree_options(kwargs: &[(String, Value)]) -> Result<GlobalToctreeOptions, String> {
    check_toctree_names(kwargs)?;
    let mut opts = GlobalToctreeOptions {
        collapse: true,
        includehidden: false,
        ..GlobalToctreeOptions::PYTHON_DEFAULTS
    };
    for (name, value) in kwargs {
        match name.as_str() {
            "collapse" => opts.collapse = value.is_true(),
            "includehidden" => opts.includehidden = value.is_true(),
            "titles_only" => opts.titles_only = value.is_true(),
            _ => opts.maxdepth = maxdepth_of(value)?,
        }
    }
    Ok(opts)
}

/// Python refuses the names of a call before it reads a value: first `tags`,
/// which Sphinx passes itself, then a name no parameter has.
fn check_toctree_names(kwargs: &[(String, Value)]) -> Result<(), String> {
    let message = if kwargs.iter().any(|(name, _)| name == "tags") {
        "sphinx.environment.adapters.toctree.global_toctree_for_doc() got multiple values for \
         keyword argument 'tags'"
            .to_string()
    } else {
        let known = ["collapse", "includehidden", "maxdepth", "titles_only"];
        let mut names = kwargs.iter().map(|(name, _)| name.as_str());
        let Some(name) = names.find(|name| !known.contains(name)) else {
            return Ok(());
        };
        format!("global_toctree_for_doc() got an unexpected keyword argument '{name}'")
    };
    Err(python_repr("TypeError", &message))
}

/// `int(maxdepth)`, of which `''` is 0. A number beyond `i64` is held as the
/// nearest `i64`. An undefined value does not know the name the template
/// gives it: the message has the argument's.
fn maxdepth_of(value: &Value) -> Result<i64, String> {
    let type_name = match value.kind() {
        ValueKind::Undefined => {
            return Err(python_repr("UndefinedError", "maxdepth is undefined"));
        }
        ValueKind::Bool => return Ok(value.is_true().into()),
        ValueKind::Number => {
            let limits = (i128::from(i64::MIN), i128::from(i64::MAX));
            let integer = i128::try_from(value.clone());
            return Ok(match integer {
                Ok(integer) => integer.clamp(limits.0, limits.1) as i64,
                // `as` cuts at the point and at the ends of `i64`.
                Err(_) => f64::try_from(value.clone()).map_or(i64::MAX, |float| float as i64),
            });
        }
        ValueKind::String => {
            let text = value.as_str().unwrap_or_default();
            if text.is_empty() {
                return Ok(0);
            }
            let (negative, digits) =
                pyformat::int(text).map_err(|message| python_repr("ValueError", &message))?;
            return Ok(if negative {
                format!("-{digits}").parse().unwrap_or(i64::MIN)
            } else {
                digits.parse().unwrap_or(i64::MAX)
            });
        }
        ValueKind::None => "NoneType",
        ValueKind::Seq | ValueKind::Iterable => "list",
        _ => "dict",
    };
    Err(python_repr(
        "TypeError",
        &format!(
            "int() argument must be a string, a bytes-like object or a real number, not \
             '{type_name}'"
        ),
    ))
}

/// Python's `repr` of an exception this crate holds as a crash.
pub(crate) fn exception_repr(crash: &SphinxCrash) -> String {
    python_repr(crash.exception, &crash.message)
}

fn python_repr(exception: &str, message: &str) -> String {
    if message.is_empty() {
        return format!("{exception}()");
    }
    format!("{exception}({})", py_repr_str(message))
}

/// The context of a document's page: `get_doc_context` and the
/// `has_maths_elements` of `write_doc`
/// (`SP/sphinx/builders/html/__init__.py:564-642`, `:664`).
pub(crate) fn document_context(
    cx: &PageCx<'_>,
    write: &WriteCx<'_>,
    output: &Output,
    sink: &mut DiagnosticSink,
) -> Result<Context, HtmlError> {
    let docname = write.docname;
    let config = &cx.build.config;
    check_rellinks(config).map_err(|crash| cx.crash(crash))?;
    let relations = relations(cx, write, sink)?;
    let link = |(link, title): (String, String)| -> Value {
        [("link", link), ("title", title)].into_iter().collect()
    };
    // The numbering stamps `titles` only. The two are one node in Sphinx
    // unless the document has a `title` directive.
    let titles = match write.doctree.root.get("title") {
        None => &write.env.titles,
        Some(_) => &write.env.longtitles,
    };
    let title = match titles.get(docname) {
        Some(title) => render_partial(write, title, sink)?,
        None => String::new(),
    };
    // A value of `html_context` keeps its type; `relations` lets rows through
    // for a list only.
    let mut rellinks = cx.build.global.get("rellinks").cloned();
    if !relations.rellinks.is_empty() {
        let global = rellinks.iter().flat_map(Value::try_iter).flatten();
        rellinks = Some(global.chain(relations.rellinks).collect());
    }

    let file = cx.paths.relative_of(write.source_path);
    let suffix: String = file.chars().skip(docname.chars().count()).collect();
    let sourcename = if config.html_copy_source {
        let link_suffix = match &config.html_sourcelink_suffix {
            link_suffix if *link_suffix == suffix => "",
            link_suffix => link_suffix,
        };
        format!("{docname}{suffix}{link_suffix}")
    } else {
        String::new()
    };
    let meta = metadata(cx, write);
    let (toc, display_toc) = local_toc(cx, write, sink)?;

    let mut context = Context::new();
    let parents = relations.parents.into_iter().map(link);
    context.set("parents", parents.collect());
    context.set("prev", relations.prev.map(link).into());
    context.set("next", relations.next.map(link).into());
    context.set("title", title.into());
    context.set("meta", meta);
    context.set("body", output.body.as_str().into());
    context.set("metatags", output.metatags.as_str().into());
    context.set("rellinks", rellinks.into());
    context.set("sourcename", sourcename.into());
    context.set("toc", toc.into());
    context.set("display_toc", display_toc.into());
    context.set("page_source_suffix", suffix.into());
    context.set("has_maths_elements", output.has_maths.into());
    Ok(context)
}

/// `self.globalcontext['rellinks'][:]` (`:569`), which only a value of
/// `html_context` can fail.
fn check_rellinks(config: &HtmlConfig) -> Result<(), SphinxCrash> {
    let (exception, message) = match html_context_value(config, "rellinks") {
        None | Some(PyLiteral::Str(_) | PyLiteral::List(_) | PyLiteral::Tuple(_)) => return Ok(()),
        // Python 3.12 hashes a slice.
        Some(PyLiteral::Dict(_)) => ("KeyError", "slice(None, None, None)".to_string()),
        Some(value) => {
            let type_name = value.type_name();
            let message = format!("'{type_name}' object is not subscriptable");
            ("TypeError", message)
        }
    };
    Err(SphinxCrash::python(exception, message, LogLocation::None))
}

/// `env.metadata.get(docname)`. Whether a document without fields has `None`
/// or `{}` in Sphinx depends on the toctrees it has resolved before: here
/// the root document has `None`, any other `{}`.
fn metadata(cx: &PageCx<'_>, write: &WriteCx<'_>) -> Value {
    let (env, docname) = (write.env, write.docname);
    let fields = env.metadata.get(docname);
    if fields.is_none_or(BTreeMap::is_empty) && docname == cx.build.config.root_doc {
        return ().into();
    }
    let fields = fields.into_iter().flatten();
    fields
        .map(|(name, text)| match name.as_str() {
            "tocdepth" => ("tocdepth", tocdepth(env, docname).into()),
            name => (name, Value::from(text.as_str())),
        })
        .collect()
}

/// The local table of contents (`:621-638`): `toc` and `display_toc`. A
/// crash here is outside the template: Sphinx reports the bare exception.
fn local_toc(
    cx: &PageCx<'_>,
    write: &WriteCx<'_>,
    sink: &mut DiagnosticSink,
) -> Result<(String, bool), HtmlError> {
    let (env, docname) = (write.env, write.docname);
    let toc = document_toc(env, docname, &cx.build.tags, sink);
    if holds_download(&toc) {
        // `node['anchorname']` of every `reference` of the toc
        // (`SP/sphinx/environment/adapters/toctree.py:65-66`): a
        // `download_reference` is one, and has no such attribute.
        let message = "'anchorname'".to_string();
        let crash = SphinxCrash::python("KeyError", message, LogLocation::None);
        return Err(cx.crash(crash));
    }
    // The links of a toc have no place in the source: a crash names the
    // document.
    let text = render_partial(write, &toc, sink).map_err(|crash| cx.crash(crash))?;
    // Counted before the cut at `:tocdepth:`.
    let entries = env.toc_num_entries.get(docname);
    Ok((text, entries.is_some_and(|entries| *entries > 1)))
}

/// Whether `node` or a node below it is a `download_reference`.
fn holds_download(node: &Node) -> bool {
    node.kind == kinds::DOWNLOAD_REFERENCE || node.children.iter().any(holds_download)
}

/// Whether `node` or a node below it is a `download_reference` of a file: one
/// of a URL has a `refuri`.
fn holds_download_without_uri(node: &Node) -> bool {
    (node.kind == kinds::DOWNLOAD_REFERENCE && node.get("refuri").is_none())
        || node.children.iter().any(holds_download_without_uri)
}

/// What a document's page links to around it, each a link and a title.
#[derive(Default)]
struct Relations {
    prev: Option<(String, String)>,
    next: Option<(String, String)>,
    parents: Vec<(String, String)>,
    /// The rows after the global `rellinks`: of the next page, then of the
    /// previous one.
    rellinks: Vec<Value>,
}

/// `:566-606`. A document without a title in the environment (`genindex` in a
/// toctree) is left out. A crash is outside the template, and names the
/// document of the page: the title can be another document's.
fn relations(
    cx: &PageCx<'_>,
    write: &WriteCx<'_>,
    sink: &mut DiagnosticSink,
) -> Result<Relations, HtmlError> {
    let mut found = Relations::default();
    let related = cx.build.relations.get(write.docname);
    let Some((mut parent, previous, next)) = related.map(|(p, q, n)| (p.as_ref(), q, n)) else {
        return Ok(found);
    };
    let mut link_to = |docname: &str| -> Result<Option<(String, String)>, HtmlError> {
        let Some(title) = write.env.titles.get(docname) else {
            return Ok(None);
        };
        let title = render_partial(write, title, sink).map_err(|crash| cx.crash(crash))?;
        let link = cx.build.uris.relative_uri(write.docname, docname);
        Ok(Some((link, title)))
    };

    let rows = [
        (next, &mut found.next, "N", "next"),
        (previous, &mut found.prev, "P", "previous"),
    ];
    for (docname, slot, key, text) in rows {
        let Some(docname) = docname else {
            continue;
        };
        let Some((link, title)) = link_to(docname)? else {
            continue;
        };
        check_append(&cx.build.config).map_err(|crash| cx.crash(crash))?;
        let row = [docname, title.as_str(), key, text];
        let row = tuple_value(row.map(Value::from).to_vec());
        found.rellinks.push(row);
        *slot = Some((link, title));
    }
    while let Some(docname) = parent {
        found.parents.extend(link_to(docname)?);
        let related = cx.build.relations.get(docname);
        parent = related.and_then(|(parent, ..)| parent.as_ref());
    }
    // The last is the root document, which every page links to.
    found.parents.pop();
    found.parents.reverse();
    Ok(found)
}

/// `rellinks.append(…)`, which only a value of `html_context` can fail.
fn check_append(config: &HtmlConfig) -> Result<(), SphinxCrash> {
    match html_context_value(config, "rellinks") {
        Some(value @ (PyLiteral::Str(_) | PyLiteral::Tuple(_))) => {
            let type_name = value.type_name();
            let message = format!("'{type_name}' object has no attribute 'append'");
            Err(SphinxCrash::python(
                "AttributeError",
                message,
                LogLocation::None,
            ))
        }
        _ => Ok(()),
    }
}

/// What `format_date` crashes Sphinx with, and the record it logs before.
#[derive(Debug)]
pub(crate) struct DateCrash {
    pub(crate) record: Option<Diagnostic>,
    pub(crate) crash: SphinxCrash,
}

/// The date of `last_updated` (`SP/sphinx/builders/html/__init__.py:470-480`)
/// as `format_date` prints it (`SP/sphinx/util/i18n.py:263-286`); `None`
/// when `html_last_updated_fmt` is not set. `epoch` is `SOURCE_DATE_EPOCH`
/// where that is set: it is a UTC date, whatever
/// `html_last_updated_use_utc` says. The crashes are those of `|today|`.
#[allow(clippy::result_large_err)] // one call per build
pub(crate) fn last_updated(
    config: &HtmlConfig,
    epoch: Option<BuildDate>,
    clock: &dyn Clock,
) -> Result<Option<String>, DateCrash> {
    let Some(format) = &config.html_last_updated_fmt else {
        return Ok(None);
    };
    let format = match format.as_str() {
        "" => "%b %d, %Y",
        format => format,
    };
    let value_error = |message| SphinxCrash::python("ValueError", message, LogLocation::None);
    let date = match epoch {
        Some(BuildDate::Date(date)) => date.fixed_offset(),
        // Raised before the format is read.
        Some(BuildDate::OutOfRange(year)) => {
            return Err(DateCrash {
                record: None,
                crash: value_error(format!("year {year} is out of range")),
            });
        }
        None if config.html_last_updated_use_utc => clock.now().to_utc().fixed_offset(),
        None => clock.now(),
    };
    match format_date(format, date) {
        Ok(text) => Ok(Some(text)),
        Err(BabelRejects) => Err(DateCrash {
            record: Some(Diagnostic {
                location: Location::None,
                severity: Severity::Warning,
                message: format!("Invalid Babel locale: {}.", py_repr_str(&config.language)),
                category: Category::from_parts(Some("i18n"), Some("babel")),
            }),
            crash: value_error("Invalid length for field: 'WW'".to_string()),
        }),
    }
}

/// The configuration of `dir`, whose `conf.py` it reads, after the steps of
/// `configure` that rewrite HTML values: in 2030, under the
/// `SOURCE_DATE_EPOCH` of the captured builds.
#[cfg(test)]
fn configured(dir: &Path) -> BuildConfig {
    let now = "2030-06-01T12:00:00+00:00";
    let clock = FixedClock(chrono::DateTime::parse_from_rfc3339(now).unwrap());
    let mut config = BuildConfig::from_conf_py(dir.join("conf.py")).unwrap();
    let end = config_inited(&mut config, dir, &dir.join("_out"), &clock);
    if let Some(error) = end.error {
        panic!("{}: {error}", dir.display());
    }
    if let Some(crash) = end.crash {
        panic!("{}: {}", dir.display(), crash.message);
    }
    correct_copyright_year(&mut config, Some("1700000000"), &clock);
    config
}

/// The configuration of a directory with this `conf.py` and these files,
/// each at a path written with `/`.
#[cfg(test)]
pub(crate) fn test_config(
    conf_py: &str,
    files: &[(&str, &[u8])],
) -> (tempfile::TempDir, BuildConfig) {
    let dir = tempfile::tempdir().unwrap();
    for (path, content) in files.iter().chain([&("conf.py", conf_py.as_bytes())]) {
        let path = dir.path().join(path.split('/').collect::<PathBuf>());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    let config = configured(dir.path());
    (dir, config)
}

/// The configuration of a captured case, and its source directory.
#[cfg(test)]
pub(crate) fn captured_case_config(case: &str) -> (BuildConfig, PathBuf) {
    let dir = capture::source_dir(case);
    (configured(&dir), dir)
}

/// The global context of a captured case. The indices of its domains are
/// the captured ones.
#[cfg(test)]
pub(crate) fn captured_global_context(case: &CapturedCase) -> Context {
    let (config, dir) = captured_case_config(&case.case);
    let config = HtmlConfig::new(&config, &dir);
    let Some(theme) = load_theme(&config.html_theme) else {
        panic!("{}: no theme {}", case.case, config.html_theme);
    };
    let epoch = chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap();
    let clock = FixedClock(epoch.fixed_offset());
    let mut captured = case.global["items"].as_array().unwrap().iter();
    let rellinks = captured.find(|item| item[0] == "rellinks").unwrap();
    let rellinks = rellinks[1].as_array().unwrap().iter();
    let domain_indices: Vec<DomainIndexLink> = rellinks
        .map(|link| [0, 1, 3].map(|field| link["items"][field].as_str().unwrap().to_string()))
        .filter(|[name, ..]| name != "genindex")
        .map(|[name, localname, shortname]| DomainIndexLink {
            name,
            localname,
            shortname: Some(shortname),
        })
        .collect();
    global_context(&GlobalInputs {
        config: &config,
        theme_options: &theme.get_options(&config.html_theme_options).0,
        assets: &asset_lists(&config, &theme),
        last_updated: last_updated(&config, Some(BuildDate::Date(epoch)), &clock).unwrap(),
        domain_indices: &domain_indices,
    })
}

/// Where a context differs from a captured global one: the keys and their
/// order, the type and the text of each value, the fields of each asset.
#[cfg(test)]
pub(crate) fn context_mismatches(actual: &Context, expected: &serde_json::Value) -> Vec<String> {
    mismatches_where(actual, expected, &|_, _, _| true)
}

/// [`context_mismatches`] with the values left out for which `compared`,
/// given the key, the value and the captured one, is false. The capture has
/// the rows of `content`, which are named tuples, as plain ones.
#[cfg(test)]
pub(crate) fn mismatches_where(
    actual: &Context,
    expected: &serde_json::Value,
    compared: &dyn Fn(&str, &Value, &serde_json::Value) -> bool,
) -> Vec<String> {
    let decode = |value: &serde_json::Value| {
        capture::decode(value, &|name| panic!("a callable is compared: {name}"))
    };
    let differs = |actual: &Value, expected: &Value| {
        actual.kind() != expected.kind() || py_str_value(actual) != py_str_value(expected)
    };
    let mut mismatches = Vec::new();
    let mut check = |key: &str, actual: &Value, expected: &Value| {
        if differs(actual, expected) {
            mismatches.push(format!(
                "{key}: {} {}, Sphinx: {} {}",
                actual.kind(),
                py_str_value(actual),
                expected.kind(),
                py_str_value(expected)
            ));
        }
    };

    let items = expected["items"].as_array().unwrap();
    let keys: Value = actual.keys().collect();
    let expected_keys: Value = items.iter().map(|item| item[0].as_str()).collect();
    check("the keys", &keys, &expected_keys);
    for item in items {
        let key = item[0].as_str().unwrap();
        let Some(actual) = actual.get(key) else {
            continue; // the keys differ
        };
        if !compared(key, actual, &item[1]) {
            continue;
        }
        if !["css_files", "script_files"].contains(&key) {
            let plain = (key == "content").then(|| without_names(actual));
            check(key, plain.as_ref().unwrap_or(actual), &decode(&item[1]));
            continue;
        }
        let actual: Vec<Value> = actual.try_iter().unwrap().collect();
        let expected = item[1].as_array().unwrap();
        check(
            &format!("the number of {key}"),
            &actual.len().into(),
            &expected.len().into(),
        );
        for (at, (actual, expected)) in actual.iter().zip(expected).enumerate() {
            let kind = if actual.downcast_object_ref::<CssFile>().is_some() {
                "css"
            } else if actual.downcast_object_ref::<JsFile>().is_some() {
                "js"
            } else {
                "no asset"
            };
            let expected_kind = expected["__py__"].as_str().unwrap();
            check(&format!("{key}[{at}]"), &kind.into(), &expected_kind.into());
            for field in ["filename", "priority", "attributes"] {
                let expected = match &expected[field] {
                    // A script without a file has the empty name here.
                    name if field == "filename" && name.is_null() => "".into(),
                    value => decode(value),
                };
                let actual = actual.get_attr(field).unwrap();
                check(&format!("{key}[{at}].{field}"), &actual, &expected);
            }
        }
    }
    mismatches
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::builder::BuilderKind;
    use crate::config::test_literals::{i, s};
    use crate::html::assets::crc32_hex;
    use crate::html::builder::{prepared, BuildDirs};
    use crate::html::jinja::globals::{named_tuple_value, NamedTuple};
    use crate::html::jinja::loader::SphinxLoader;
    use crate::html::jinja::CompatEnv;
    use crate::html::page::page_text;
    use crate::html::page::testing::{project_build, ProjectBuild};
    use crate::html::theme::Theme;
    use crate::html::translator::golden::resolved_document;
    use crate::html::uri::UriPolicy;
    use crate::vendored;

    /// 2023-11-14 22:13:20 UTC.
    fn epoch() -> BuildDate {
        BuildDate::Date(chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap())
    }

    // oracle: `S5b/plan5b1/probes/ws_localtime_probe.out`; the crashes,
    // `S5b/design/revision_probe2.out` (the year) and
    // `S5b/t12a/context_values.out` (`%U`, `%W`).
    #[test]
    fn last_updated_follows_sphinx() {
        let now = "2023-11-15T07:13:20+09:00";
        let clock = FixedClock(chrono::DateTime::parse_from_rfc3339(now).unwrap());
        let utc = || Some(epoch());
        let out_of_range = |year| Some(BuildDate::OutOfRange(year));

        for (conf_py, epoch, expected) in [
            ("", utc(), None),
            ("", out_of_range(10000), None),
            ("html_last_updated_fmt = ''\n", utc(), Some("Nov 14, 2023")),
            (
                "html_last_updated_fmt = '%Y-%m-%d %H:%M'\n",
                utc(),
                Some("2023-11-14 22:13"),
            ),
            (
                "html_last_updated_fmt = '%Y-%m-%d %H:%M %Z %z'\n",
                utc(),
                Some("2023-11-14 22:13 UTC +0000"),
            ),
            (
                "html_last_updated_fmt = '%Y-%m-%d %H:%M %Z %z'\n\
                 html_last_updated_use_utc = True\n",
                utc(),
                Some("2023-11-14 22:13 UTC +0000"),
            ),
            (
                "html_last_updated_fmt = '%Y-%m-%d %H:%M %Z'\n",
                None,
                Some("2023-11-15 07:13 +0900"),
            ),
            (
                "html_last_updated_fmt = '%Y-%m-%d %H:%M %Z'\n\
                 html_last_updated_use_utc = True\n",
                None,
                Some("2023-11-14 22:13 UTC"),
            ),
            ("html_last_updated_fmt = ''\n", None, Some("Nov 15, 2023")),
        ] {
            let (dir, config) = test_config(conf_py, &[]);
            let config = HtmlConfig::new(&config, dir.path());
            let text = last_updated(&config, epoch, &clock).unwrap();
            assert_eq!(text.as_deref(), expected, "{conf_py} {epoch:?}");
        }

        let no_locale = |locale: &str| Diagnostic {
            location: Location::None,
            severity: Severity::Warning,
            message: format!("Invalid Babel locale: '{locale}'."),
            category: Category::from_parts(Some("i18n"), Some("babel")),
        };
        for (conf_py, epoch, record, message) in [
            (
                "html_last_updated_fmt = 'fixed text'\n",
                out_of_range(10000),
                None,
                "year 10000 is out of range",
            ),
            (
                "html_last_updated_fmt = ''\n",
                out_of_range(0),
                None,
                "year 0 is out of range",
            ),
            (
                "html_last_updated_fmt = '%W'\n",
                out_of_range(10000),
                None,
                "year 10000 is out of range",
            ),
            (
                "html_last_updated_fmt = '%Y week %W'\n",
                utc(),
                Some(no_locale("en")),
                "Invalid length for field: 'WW'",
            ),
            (
                "language = 'de'\nhtml_last_updated_fmt = '%U'\n",
                None,
                Some(no_locale("de")),
                "Invalid length for field: 'WW'",
            ),
        ] {
            let (dir, config) = test_config(conf_py, &[]);
            let config = HtmlConfig::new(&config, dir.path());
            let end = last_updated(&config, epoch, &clock).unwrap_err();
            assert_eq!(end.record, record, "{conf_py}");
            assert_eq!(end.crash.exception, "ValueError", "{conf_py}");
            assert_eq!(end.crash.message, message, "{conf_py}");
            assert_eq!(end.crash.category, None, "{conf_py}");
            assert!(!end.crash.deliberate, "{conf_py}");
            assert_eq!(end.crash.rendered_location, None, "{conf_py}");
        }
    }

    fn theme(name: &str) -> Theme {
        load_theme(name).unwrap_or_else(|| panic!("{name}"))
    }

    fn context_of(config: &BuildConfig, dir: &Path, indices: &[DomainIndexLink]) -> Context {
        let config = HtmlConfig::new(config, dir);
        let theme = theme(&config.html_theme);
        global_context(&GlobalInputs {
            config: &config,
            theme_options: &theme.get_options(&config.html_theme_options).0,
            assets: &asset_lists(&config, &theme),
            last_updated: None,
            domain_indices: indices,
        })
    }

    fn global(conf_py: &str) -> Context {
        let (dir, config) = test_config(conf_py, &[]);
        context_of(&config, dir.path(), &[])
    }

    /// The text `{{ key }}` prints.
    fn printed(context: &Context, key: &str) -> String {
        py_str_value(context.get(key).unwrap_or_else(|| panic!("no {key}")))
    }

    fn position(context: &Context, key: &str) -> Option<usize> {
        context.keys().position(|known| known == key)
    }

    #[test]
    fn context_set_keeps_the_position_of_a_key() {
        let mut context = Context::new();
        context.set("a", 1.into());
        context.set("b", 2.into());
        context.set("a", 3.into());
        assert_eq!(context.keys().collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(context.get("a"), Some(&3.into()));

        let mut other = Context::new();
        other.set("b", 9.into());
        other.set("c", 4.into());
        context.update(&other);
        assert_eq!(context.keys().collect::<Vec<_>>(), ["a", "b", "c"]);
        assert_eq!(context.get("b"), Some(&9.into()));
        assert_eq!(context.get("d"), None);
        let keys: Vec<Value> = context.to_value().try_iter().unwrap().collect();
        assert_eq!(keys, ["a", "b", "c"].map(Value::from));
    }

    /// The names the builder sets, in Sphinx's order, with the texts they
    /// print by default; `None` for the lists of assets.
    //
    // oracle: `S5b/plan5b1/probes/review_steps_probe.out` (the names) and
    // `S5b/t12a/context_values.out` (the texts).
    const DEFAULTS: [(&str, Option<&str>); 33] = [
        ("embedded", Some("False")),
        ("project", Some("Project name not set")),
        ("release", Some("")),
        ("version", Some("")),
        ("last_updated", Some("None")),
        ("copyright", Some("")),
        ("master_doc", Some("index")),
        ("root_doc", Some("index")),
        ("use_opensearch", Some("")),
        ("docstitle", Some("Project name not set  documentation")),
        ("shorttitle", Some("Project name not set  documentation")),
        ("show_copyright", Some("True")),
        ("show_search_summary", Some("True")),
        ("show_sphinx", Some("True")),
        ("has_source", Some("True")),
        ("show_source", Some("True")),
        ("sourcelink_suffix", Some(".txt")),
        ("file_suffix", Some(".html")),
        ("link_suffix", Some(".html")),
        ("script_files", None),
        ("language", Some("en")),
        ("css_files", None),
        ("sphinx_version", Some("9.1.0")),
        ("sphinx_version_tuple", Some("(9, 1, 0, 'final', 0)")),
        ("docutils_version_info", Some("(0, 22, 4, 'final', 0)")),
        ("styles", Some("['basic.css', 'alabaster.css']")),
        (
            "rellinks",
            Some("[('genindex', 'General Index', 'I', 'index')]"),
        ),
        ("builder", Some("html")),
        ("parents", Some("[]")),
        ("logo_url", Some("")),
        ("logo_alt", Some("Logo of Project name not set")),
        ("favicon_url", Some("")),
        ("html5_doctype", Some("True")),
    ];

    // oracle: `ws_docopts_probe.out` (the release), `write_step_probe.out`
    // (`-A` and `-D`), both in `S5b/plan5b1/probes/`, and
    // `S5b/t12a/context_values.out` (the ints outside `i64`).
    #[test]
    fn global_context_named_rows() {
        let context = global("");
        let keys: Vec<&str> = context.keys().collect();
        let (builder, options) = keys.split_at(DEFAULTS.len());
        assert_eq!(builder, DEFAULTS.map(|(key, _)| key));
        assert_eq!(options.len(), 120);
        assert!(options.iter().all(|key| key.starts_with("theme_")));
        for (key, text) in DEFAULTS {
            if let Some(text) = text {
                assert_eq!(printed(&context, key), text, "{key}");
            }
        }
        assert!(context.get("last_updated").unwrap().is_none());
        for (key, count) in [("script_files", 3), ("css_files", 3)] {
            assert_eq!(context.get(key).unwrap().len(), Some(count), "{key}");
        }

        for (conf_py, key, text) in [
            ("release = '1.0\\r\\n-rc'\n", "release", "1.0-rc"),
            ("language = 'pt_BR'\n", "language", "pt-BR"),
            ("root_doc = 'contents'\n", "master_doc", "contents"),
            ("root_doc = 'contents'\n", "root_doc", "contents"),
            ("master_doc = 'm'\n", "master_doc", "m"),
            ("master_doc = 'm'\n", "root_doc", "m"),
            (
                "copyright = ('2019, First Author', '2020-2021, Second Author')\n",
                "copyright",
                "('2019, First Author', '2020-2021, Second Author')",
            ),
            (
                "html_context = {'big': 99999999999999999999}\n",
                "big",
                "99999999999999999999",
            ),
            (
                "html_context = {'bigs': [99999999999999999999, (-99999999999999999999,)]}\n",
                "bigs",
                "[99999999999999999999, (-99999999999999999999,)]",
            ),
        ] {
            assert_eq!(printed(&global(conf_py), key), text, "{conf_py} {key}");
        }

        let option = position(&context, "theme_description");
        let context = global(
            "html_context = {'theme_description': 'from context', 'project': 'P2', 'extra': 1}\n",
        );
        assert_eq!(printed(&context, "theme_description"), "from context");
        assert_eq!(position(&context, "theme_description"), option);
        assert_eq!(printed(&context, "project"), "P2");
        assert_eq!(position(&context, "project"), Some(1));
        assert_eq!(context.keys().last(), Some("extra"));

        let (dir, config) = test_config(
            "html_logo = 'img/logo.png'\nhtml_favicon = 'https://example.org/f.ico'\n",
            &[("img/logo.png", b"")],
        );
        let context = context_of(&config, dir.path(), &[]);
        assert_eq!(printed(&context, "logo_url"), "logo.png");
        assert_eq!(
            printed(&context, "favicon_url"),
            "https://example.org/f.ico"
        );

        let (dir, config) = test_config("html_use_index = False\n", &[]);
        let index = |name: &str, localname: &str, shortname: Option<&str>| DomainIndexLink {
            name: name.to_string(),
            localname: localname.to_string(),
            shortname: shortname.map(str::to_string),
        };
        let indices = [
            index("py-modindex", "Python Module Index", Some("modules")),
            index("x-index", "Index Without a Link", None),
        ];
        let context = context_of(&config, dir.path(), &indices);
        assert_eq!(
            printed(&context, "rellinks"),
            "[('py-modindex', 'Python Module Index', '', 'modules')]"
        );

        let context = global("html_theme = 'basic'\n");
        let options: Vec<&str> = context.keys().skip(DEFAULTS.len()).collect();
        assert_eq!(options.len(), 9);
        assert!(options.iter().all(|key| key.starts_with("theme_")));
        assert_eq!(options[0], "theme_nosidebar");

        let (dir, mut config) = test_config("", &[]);
        config.apply_override("html_context.flag", "1").unwrap();
        config.define_html_context("n", "007");
        let context = context_of(&config, dir.path(), &[]);
        let keys: Vec<&str> = context.keys().collect();
        assert_eq!(keys[keys.len() - 2..], ["flag", "n"]);
        assert_eq!(context.get("flag").unwrap().kind(), ValueKind::String);
        assert_eq!(printed(&context, "flag"), "1");
        assert_eq!(context.get("n").unwrap().kind(), ValueKind::Number);
        assert_eq!(printed(&context, "n"), "7");
    }

    /// `css_files` and `script_files` of `html_context` never replace the
    /// lists of assets, wherever they come from: a documented divergence.
    //
    // Sphinx's pages: `S5b/t12a/fix1/probe_keys.out`.
    #[test]
    fn html_context_does_not_replace_the_asset_lists() {
        let assets = |context: &Context| {
            let items = |key: &str| context.get(key).unwrap().try_iter().unwrap();
            let styles: Vec<String> = items("css_files")
                .map(|file| format!("{:?}", file.downcast_object_ref::<CssFile>()))
                .collect();
            let scripts: Vec<String> = items("script_files")
                .map(|file| format!("{:?}", file.downcast_object_ref::<JsFile>()))
                .collect();
            (styles, scripts)
        };
        let default = global("");
        let mut keys: Vec<&str> = default.keys().collect();
        keys.push("extra");

        let conf_py = "html_context = {'css_files': ['_static/theme_overrides.css'], \
                       'script_files': ['x.js'], 'extra': 1}\n";
        let (dir, from_conf_py) = test_config(conf_py, &[]);
        let (_, mut from_d) = test_config("", &[]);
        for name in ["css_files", "script_files", "extra"] {
            let key = format!("html_context.{name}");
            from_d.apply_override(&key, "1").unwrap();
        }
        let (_, mut from_a) = test_config("", &[]);
        for name in ["css_files", "script_files", "extra"] {
            from_a.define_html_context(name, "1");
        }
        for (route, config) in [("conf.py", from_conf_py), ("-D", from_d), ("-A", from_a)] {
            let context = context_of(&config, dir.path(), &[]);
            assert_eq!(assets(&context), assets(&default), "{route}");
            assert_eq!(context.keys().collect::<Vec<_>>(), keys, "{route}");
            assert_eq!(printed(&context, "extra"), "1", "{route}");
        }
    }

    fn templates(theme: &Theme) -> CompatEnv {
        CompatEnv::new(Arc::new(SphinxLoader::new(vec![], theme.dirs.clone())))
    }

    #[test]
    fn root_doc_links_follow_the_context_in_both_themes() {
        let mut context = global("root_doc = 'contents'\n");
        context.set("pagename", "sub/page".into());
        context.set("display_toc", true.into());
        context.set("toc", "".into());
        let pathto = |uri: &str, resource: Option<bool>| {
            let uris = UriPolicy::new(BuilderKind::Html);
            uris.pathto("sub/page", uri, resource.unwrap_or(false))
        };
        context.set("pathto", Value::from_function(pathto));
        for (name, template, link) in [
            (
                "alabaster",
                "relations.html",
                "<a href=\"../contents.html\">Documentation overview</a>",
            ),
            (
                "basic",
                "localtoc.html",
                "<h3><a href=\"../contents.html\">Table of Contents</a></h3>",
            ),
        ] {
            let env = templates(&theme(name));
            let text = env.render(template, context.to_value()).unwrap().text;
            assert!(text.contains(link), "{name}: {text}");
        }
    }

    // oracle: `S5b/plan5b1/probes/ws_docopts_probe.out`.
    #[test]
    fn show_search_summary_changes_the_documentation_options_checksum() {
        let path = "sphinx-9.1.0/themes/basic/static/documentation_options.js.jinja";
        let source = vendored::text(path).unwrap();
        let env = templates(&theme("alabaster"));
        let options = |conf_py: &str| {
            let context = global(conf_py).to_value();
            env.render_string(source, context).unwrap().text
        };
        let defaults = options("");
        assert_eq!(crc32_hex(defaults.as_bytes()), "5929fcd5");
        assert_eq!(defaults.len(), 323);
        let without = options("html_show_search_summary = False\n");
        assert_eq!(crc32_hex(without.as_bytes()), "748769dd");
        assert!(options("language = 'de'\n").contains("    LANGUAGE: 'de',"));
    }

    // oracle: `S5b/plan5b2/probes/p01_view_values.out`.
    #[test]
    fn the_global_context_holds_values_of_another_type() {
        let context = global("html_title = 5\nhtml_copy_source = 1\n");
        for (key, text) in [("docstitle", "5"), ("shorttitle", "5"), ("has_source", "1")] {
            assert_eq!(printed(&context, key), text, "{key}");
            assert_eq!(context.get(key).unwrap().kind(), ValueKind::Number, "{key}");
        }

        let env = templates(&theme("alabaster"));
        let title = "{% if docstitle %}{{ docstitle|e }}{% endif %}|{{ shorttitle|e }}";
        for (value, text) in [
            ("5", "5|5"),
            ("None", "|None"),
            ("()", "|()"),
            ("[1, 'a']", "[1, &#39;a&#39;]|[1, &#39;a&#39;]"),
        ] {
            let context = global(&format!("html_title = {value}\n")).to_value();
            let titles = env.render_string(title, context).unwrap().text;
            assert_eq!(titles, text, "{value}");
        }

        let path = "sphinx-9.1.0/themes/basic/static/documentation_options.js.jinja";
        let source = vendored::text(path).unwrap();
        for (value, text) in [
            ("1", "1"),
            ("5", "5"),
            ("0", "0"),
            ("None", "none"),
            ("'x'", "x"),
            ("''", ""),
            ("[]", "[]"),
            ("[1]", "[1]"),
            ("1.5", "1.5"),
        ] {
            let context = global(&format!("html_copy_source = {value}\n")).to_value();
            let options = env.render_string(source, context).unwrap().text;
            assert!(
                options.contains(&format!("    HAS_SOURCE: {text},\n")),
                "{options}"
            );
        }
    }

    #[test]
    fn global_context_matches_captured() {
        let cases = &capture::capture().cases;
        let oracle = cases.iter().filter(|case| case.case.starts_with("core/"));
        assert_eq!((oracle.count(), cases.len()), (16, 17));
        let mut mismatches = Vec::new();
        for case in cases {
            let context = captured_global_context(case);
            let found = context_mismatches(&context, &case.global).into_iter();
            mismatches.extend(found.map(|found| format!("{}: {found}", case.case)));
            if case.case == "core/html_projects/html_last_updated" {
                assert_eq!(printed(&context, "last_updated"), "2023-11-14 22:13");
            }
        }
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    #[test]
    fn context_mismatches_names_each_difference() {
        let script = JsFile {
            filename: String::new(),
            priority: 800.into(),
            attributes: vec![("body".to_string(), PyLiteral::Str("1".to_string()))],
        };
        let mut context = Context::new();
        context.set("a", 1.into());
        context.set("b", vec![Value::from("x")].into());
        context.set("script_files", vec![Value::from_object(script)].into());
        let dict = |a: &str, b: &str, asset: &str, last: &str| {
            let text = format!(
                r#"{{"__py__": "dict", "items": [["a", {a}], ["b", {b}], ["script_files", [
                    {{"__py__": "{asset}", "filename": null, "priority": 800,
                     "attributes": {{"__py__": "dict", "items": [["body", "{last}"]]}}}}]]]}}"#
            );
            serde_json::from_str(&text).unwrap()
        };
        let same: serde_json::Value = dict("1", r#"["x"]"#, "js", "1");
        assert_eq!(context_mismatches(&context, &same), [""; 0]);
        let other = dict(
            r#""1""#,
            r#"{"__py__": "tuple", "items": ["x"]}"#,
            "css",
            "2",
        );
        assert_eq!(
            context_mismatches(&context, &other),
            [
                "a: number 1, Sphinx: string 1",
                "b: sequence ['x'], Sphinx: sequence ('x',)",
                "script_files[0]: string js, Sphinx: string css",
                "script_files[0].attributes: map {'body': '1'}, Sphinx: map {'body': '2'}",
            ]
        );
        context.set("c", 1.into());
        assert_eq!(
            context_mismatches(&context, &same),
            ["the keys: sequence ['a', 'b', 'script_files', 'c'], \
              Sphinx: sequence ['a', 'b', 'script_files']"]
        );

        // The rows of a domain index: the class is not compared, the type of
        // a row and of its fields is.
        static ROW: NamedTuple = NamedTuple {
            name: "IndexEntry",
            fields: &["name", "subtype"],
        };
        let row = |subtype: Value| named_tuple_value(&ROW, vec!["m".into(), subtype]);
        let captured = r#"{"items": [["content", [{"__py__": "tuple", "items": ["m", [
            {"__py__": "tuple", "items": ["m", 0]}]]}]]]}"#;
        let captured = serde_json::from_str(captured).unwrap();
        let sphinx = "Sphinx: sequence [('m', [('m', 0)])]";
        for (row, printed) in [
            (row(0.into()), None),
            (row(false.into()), Some("('m', False)")),
            (row(0.0.into()), Some("('m', 0.0)")),
            (vec![Value::from("m"), 0.into()].into(), Some("['m', 0]")),
        ] {
            let group = tuple_value(vec!["m".into(), vec![row].into()]);
            let mut context = Context::new();
            context.set("content", vec![group].into());
            let expected =
                printed.map(|row| format!("content: sequence [('m', [{row}])], {sphinx}"));
            let expected: Vec<String> = expected.into_iter().collect();
            assert_eq!(context_mismatches(&context, &captured), expected);
        }
    }

    /// The context of a document as [`document_context`] makes it, without a
    /// translation.
    fn document(build: &ProjectBuild, docname: &str) -> Context {
        document_of(build, &build.write(docname))
    }

    fn document_of(build: &ProjectBuild, write: &WriteCx<'_>) -> Context {
        let output = Output {
            body: String::new(),
            metatags: String::new(),
            has_maths: false,
            notices: Vec::new(),
        };
        let mut sink = DiagnosticSink::default();
        let context = document_context(&build.cx(write.docname), write, &output, &mut sink);
        assert_eq!(sink.into_ordered(), []);
        context.unwrap()
    }

    // oracle: `S5b/plan5b2/probes/p03_title_partial.out` and
    // `S5b/plan5b2/probes/p03_escaping.out`, section 1.
    #[test]
    fn titles_are_partial_renders() {
        let project = "project = 'P <i>&</i> \"Q\"'\nrelease = '1.0 <&>'\n\
                       html_baseurl = 'https://e.org/a?x=1&y=2'\n";
        let mut last_page = String::new();
        for (conf_py, source, title, line) in [
            (
                "",
                "Mail a@b.c & *em* **st** ``lit`` H\\ :sub:`2`\\ O\n\
                 ============================================\n",
                "Mail a&#64;b.c &amp; <em>em</em> <strong>st</strong> \
                 <code class=\"docutils literal notranslate\"><span class=\"pre\">lit</span>\
                 </code> H<sub>2</sub>O",
                "Mail a@b.c &amp; em st lit H2O &#8212; Project name not set  documentation",
            ),
            (
                "",
                ".. title:: Long <Title> & \"more\"\n\nShort\n=====\n",
                "Long &lt;Title&gt; &amp; &quot;more&quot;",
                "Long &lt;Title&gt; &amp; &#34;more&#34; &#8212; Project name not set  \
                 documentation",
            ),
            (
                "",
                "",
                "&lt;no title&gt;",
                "&lt;no title&gt; &#8212; Project name not set  documentation",
            ),
            (
                project,
                "A <b> & \"q\" ``x<y`` *em* T's\n==============================\n",
                "A &lt;b&gt; &amp; “q” <code class=\"docutils literal notranslate\">\
                 <span class=\"pre\">x&lt;y</span></code> <em>em</em> T’s",
                "A &lt;b&gt; &amp; “q” x&lt;y em T’s &#8212; P &lt;i&gt;&amp;&lt;/i&gt; \
                 &#34;Q&#34; 1.0 &lt;&amp;&gt; documentation",
            ),
        ] {
            let build = project_build(conf_py, &[], &[("index", source)]);
            let context = document(&build, "index");
            assert_eq!(printed(&context, "title"), title);
            let mut sink = DiagnosticSink::default();
            last_page = page_text(&build.cx("index"), "page.html", &context, &mut sink).unwrap();
            let line = format!("    <title>{line}</title>");
            assert!(last_page.lines().any(|l| l == line), "{line}\n{last_page}");
        }
        for text in [
            "    <link rel=\"canonical\" href=\"https://e.org/a?x=1&amp;y=2/index.html\" />\n",
            "<h1 class=\"logo\"><a href=\"#\">P <i>&</i> \"Q\"</a></h1>",
        ] {
            assert!(last_page.contains(text), "{text}\n{last_page}");
        }
    }

    // oracle: `S5b/plan5b2/probes/p08_localtoc.out`, D.
    #[test]
    fn a_title_directive_keeps_the_page_title_unnumbered() {
        let index = "Index\n=====\n\n.. toctree::\n   :numbered:\n\n   y\n   z\n";
        let documents = [
            ("index", index),
            ("y", "Why\n===\n"),
            ("z", ".. title:: Long\n\nZed\n===\n"),
        ];
        let build = project_build("", &[], &documents);
        for (docname, title) in [
            ("index", "Index"),
            ("y", "<span class=\"section-number\">1. </span>Why"),
            ("z", "Long"),
        ] {
            let context = document(&build, docname);
            assert_eq!(printed(&context, "title"), title, "{docname}");
        }
    }

    /// The local toc of the document `docname`.
    fn toc_of(
        build: &ProjectBuild,
        docname: &str,
        sink: &mut DiagnosticSink,
    ) -> Result<(String, bool), HtmlError> {
        local_toc(&build.cx(docname), &build.write(docname), sink)
    }

    /// `tests/fixtures/toctree_adapters.json`, the rows of `document_toc` and
    /// `global_toctree`: what Sphinx 9.1.0 renders each to
    /// (`tools/gen_toctree_adapter_fixture.py`).
    #[derive(serde::Deserialize)]
    struct AdapterFixture {
        projects: Vec<AdapterProject>,
    }

    #[derive(serde::Deserialize)]
    struct AdapterProject {
        name: String,
        documents: Vec<(String, String)>,
        document_toc: Vec<LocalTocRow>,
        global_toctree: Vec<SidebarRow>,
    }

    impl AdapterProject {
        fn build(&self) -> ProjectBuild {
            let documents = self.documents.iter();
            let documents: Vec<(&str, &str)> = documents
                .map(|(docname, source)| (docname.as_str(), source.as_str()))
                .collect();
            project_build("", &[], &documents)
        }
    }

    fn adapter_projects() -> Vec<AdapterProject> {
        let fixture = include_str!("../../tests/fixtures/toctree_adapters.json");
        serde_json::from_str::<AdapterFixture>(fixture)
            .unwrap()
            .projects
    }

    /// The lines the records print.
    fn printed_lines(records: impl IntoIterator<Item = Diagnostic>) -> Vec<String> {
        let texts = records.into_iter().map(|record| record.render(true));
        let texts: Vec<String> = texts.collect();
        let lines = texts.iter().flat_map(|text| text.split('\n'));
        lines.map(str::to_string).collect()
    }

    #[derive(serde::Deserialize)]
    struct LocalTocRow {
        docname: String,
        warnings: Vec<String>,
        html: String,
        /// `None` for a docname without a toc.
        toc_num_entries: Option<u32>,
    }

    #[derive(serde::Deserialize)]
    struct SidebarRow {
        docname: String,
        collapse: bool,
        includehidden: bool,
        maxdepth: i64,
        titles_only: bool,
        warnings: Vec<String>,
        html: String,
    }

    #[test]
    fn local_tocs_follow_sphinx() {
        const F: &str = "<a class=\"reference internal\" href=\"#mymod.f\">\
                         <code class=\"docutils literal notranslate\">\
                         <span class=\"pre\">f()</span></code></a>";
        let projects = adapter_projects();
        let mut rows = 0;
        let mut named = Vec::new();
        for project in &projects {
            let build = project.build();
            for row in &project.document_toc {
                rows += 1;
                let docname = row.docname.as_str();
                let mut sink = DiagnosticSink::default();
                match row.toc_num_entries {
                    Some(entries) => {
                        let toc = toc_of(&build, docname, &mut sink).unwrap();
                        let expected = (row.html.clone(), entries > 1);
                        assert_eq!(toc, expected, "{}, {docname}", project.name);
                    }
                    None => {
                        let write = build.write("index");
                        let tags = &build.step.build().tags;
                        let toc = document_toc(write.env, docname, tags, &mut sink);
                        let html = render_partial(&write, &toc, &mut sink).unwrap();
                        assert_eq!(html, row.html, "{}, {docname}", project.name);
                    }
                }
                let lines = printed_lines(sink.into_ordered());
                assert_eq!(lines, row.warnings, "{}, {docname}", project.name);

                let html = row.html.as_str();
                match (project.name.as_str(), docname) {
                    ("edgeprobe", "notitle") => {
                        assert_eq!(html, "<ul class=\"simple\">\n</ul>\n");
                    }
                    ("tocprobe", "index") => assert_eq!(
                        html,
                        "<ul>\n<li><a class=\"reference internal\" href=\"#\">Probe Root</a>\
                         <ul>\n</ul>\n</li>\n</ul>\n"
                    ),
                    ("tocprobe", "ghost") => assert_eq!(html, "<p></p>\n"),
                    ("p2", "index") => assert!(html.contains(F), "{html}"),
                    ("only", "index") => assert_eq!(
                        lines,
                        [
                            "WARNING: exception while evaluating only directive expression: \
                             unexpected token 'end of template'",
                            "  line 1"
                        ]
                    ),
                    _ => continue,
                }
                named.push((project.name.as_str(), docname));
            }
        }
        assert_eq!(rows, 13);
        assert_eq!(named.len(), 5, "{named:?}");
    }

    // oracle: `S5b/plan5b2/probes/p08_localtoc.out`, A and D; `S5b/t27/smart.out`
    // for `mark` (the harness educates quotes, which project B of the former
    // turns off).
    #[test]
    fn local_toc_named_rows() {
        let check = |build: &ProjectBuild, docname: &str, html: &str, display: bool| {
            let mut sink = DiagnosticSink::default();
            let toc = toc_of(build, docname, &mut sink).unwrap();
            assert_eq!(toc, (html.to_string(), display), "{docname}");
            assert_eq!(sink.into_ordered(), [], "{docname}");
        };

        let documents = [
            (
                "index",
                "Index\n=====\n\n.. toctree::\n   :numbered:\n\n   one\n   many\n   depth\n   none\n",
            ),
            ("one", "One\n===\n\ntext\n"),
            (
                "many",
                "Many\n====\n\nFirst\n-----\n\nDeep\n~~~~\n\nSecond\n------\n",
            ),
            ("depth", ":tocdepth: 1\n\nDepth\n=====\n\nCut\n---\n"),
            ("none", "no title here\n"),
        ];
        let numbered = project_build("", &[], &documents);
        for (docname, html, display) in [
            (
                "one",
                "<ul>\n<li><a class=\"reference internal\" href=\"#\">1. One</a></li>\n</ul>\n",
                false,
            ),
            (
                "many",
                "<ul>\n<li><a class=\"reference internal\" href=\"#\">2. Many</a><ul>\n\
                 <li><a class=\"reference internal\" href=\"#first\">2.1. First</a><ul>\n\
                 <li><a class=\"reference internal\" href=\"#deep\">2.1.1. Deep</a></li>\n\
                 </ul>\n</li>\n\
                 <li><a class=\"reference internal\" href=\"#second\">2.2. Second</a></li>\n\
                 </ul>\n</li>\n</ul>\n",
                true,
            ),
            // The entries are counted before the cut.
            (
                "depth",
                "<ul>\n<li><a class=\"reference internal\" href=\"#\">3. Depth</a></li>\n</ul>\n",
                true,
            ),
            ("none", "<ul class=\"simple\">\n</ul>\n", false),
            (
                "index",
                "<ul>\n<li><a class=\"reference internal\" href=\"#\">Index</a></li>\n</ul>\n",
                false,
            ),
        ] {
            check(&numbered, docname, html, display);
        }
        let build = project_build("html_compact_lists = False\n", &[], &documents);
        check(&build, "none", "<ul class=\"simple\">\n</ul>\n", false);

        let mark = format!(
            "Contact `me <mailto:joe@example.org>`_ ``lit`` *oops and joe@example.org <b> & \"q\"\n\
             {}\n\nSub ``x<y`` & :sub:`2`\n----------------------\n\ntext\n",
            "=".repeat(83)
        );
        let build = project_build(
            "",
            &[],
            &[
                ("index", "Index\n=====\n\n.. toctree::\n\n   mark\n   z\n"),
                ("mark", &mark),
                ("z", "Zed\n===\n"),
            ],
        );
        let title = "Contact me <code class=\"docutils literal notranslate\">\
                     <span class=\"pre\">lit</span></code> *oops and joe&#64;example.org \
                     &lt;b&gt; &amp; “q”";
        let html = format!(
            "<ul>\n<li><a class=\"reference internal\" href=\"#\">{title}</a><ul>\n\
             <li><a class=\"reference internal\" href=\"#sub-x-y-2\">Sub \
             <code class=\"docutils literal notranslate\"><span class=\"pre\">x&lt;y</span></code> \
             &amp; <sub>2</sub></a></li>\n</ul>\n</li>\n</ul>\n"
        );
        check(&build, "mark", &html, true);
        let context = document(&build, "mark");
        assert_eq!(printed(&context, "title"), title);
        assert_eq!(printed(&context, "toc"), html);
        assert_eq!(printed(&context, "display_toc"), "True");

        // A `title` directive changes the page's title, not the entry.
        let build = project_build(
            "",
            &[],
            &[
                (
                    "index",
                    "Index\n=====\n\n.. toctree::\n   :numbered:\n\n   y\n   z\n",
                ),
                ("y", "Why\n===\n"),
                ("z", ".. title:: Long\n\nZed\n===\n"),
            ],
        );
        let html = "<ul>\n<li><a class=\"reference internal\" href=\"#\">2. Zed</a></li>\n</ul>\n";
        check(&build, "z", html, false);
    }

    // oracle: `S5b/t28/smart_off.out`. The harness of the projects educates
    // quotes whatever the `conf.py` says: this document is read on its own.
    #[test]
    fn a_local_toc_keeps_a_straight_quote_without_smartquotes() {
        let source = "Say \"q\"\n=======\n";
        let conf_py = "smartquotes = False\n";
        let build = project_build(conf_py, &[], &[("index", source)]);
        let (_dir, config) = test_config(conf_py, &[]);
        let read = resolved_document(source, "<SRCDIR>/index.rst", "index", &config, None);
        let (_, resolved) = read.unwrap();
        let write = WriteCx {
            env: &resolved.env,
            ..build.write("index")
        };
        let mut sink = DiagnosticSink::default();
        let toc = local_toc(&build.cx("index"), &write, &mut sink).unwrap();
        let html = "<ul>\n<li><a class=\"reference internal\" href=\"#\">\
                    Say &quot;q&quot;</a></li>\n</ul>\n";
        assert_eq!(toc, (html.to_string(), false));
        assert_eq!(sink.into_ordered(), []);
    }

    // oracle: `S5b/plan5b2/probes/p08_secnum.out`, B, and
    // `S5b/plan5b2/probes/p08_k07.out`, 4; the location is this crate's.
    #[test]
    fn local_toc_crashes_as_sphinx_does() {
        let crash = |build: &ProjectBuild, docname: &str| {
            let mut sink = DiagnosticSink::default();
            let result = toc_of(build, docname, &mut sink);
            assert_eq!(sink.into_ordered(), []);
            match result {
                Err(HtmlError::Crash(crash)) => crash,
                other => panic!("{other:?}"),
            }
        };

        let documents = [
            (
                "index",
                "Index\n=====\n\n.. toctree::\n   :numbered:\n\n   a\n",
            ),
            ("a", "Aye\n===\n\nSub\n---\n\ntext\n"),
        ];
        let suffix = |suffix: &str| {
            let conf_py = format!("html_secnumber_suffix = '{suffix}'\n");
            project_build(&conf_py, &[], &documents)
        };
        for (text, exception, message) in [
            ("%s ", "TypeError", "not enough arguments for format string"),
            ("%", "ValueError", "incomplete format"),
        ] {
            let crash = crash(&suffix(text), "a");
            assert_eq!(
                (crash.exception, crash.message.as_str()),
                (exception, message)
            );
            assert_eq!(crash.category, None, "{text}");
            assert!(!crash.deliberate, "{text}");
            let location = crash.rendered_location.as_deref();
            assert_eq!(location, Some("<SRCDIR>/a.rst"), "{text}");
        }
        let (html, _) = toc_of(&suffix("%% "), "a", &mut DiagnosticSink::default()).unwrap();
        for part in [">1% Aye</a>", ">1.1% Sub</a>"] {
            assert!(html.contains(part), "{part}\n{html}");
        }

        let file: [(&str, &[u8]); 1] = [("f.txt", b"f")];
        let in_section = "Index\n=====\n\nGet :download:`f.txt`\n---------------------\n\ntext\n";
        for (source, files) in [
            (
                "Get :download:`f.txt`\n=====================\n\ntext\n",
                &file[..],
            ),
            (
                "Get :download:`https://e.org/f.zip`\n===================================\n\ntext\n",
                &[],
            ),
            (in_section, &file[..]),
        ] {
            let build = project_build("", files, &[("index", source)]);
            let crash = crash(&build, "index");
            assert_eq!(crash.exception, "KeyError", "{source}");
            assert_eq!(crash.message, "'anchorname'", "{source}");
            assert_eq!(crash.category, None, "{source}");
            assert!(!crash.deliberate, "{source}");
            let source_path = build.write("index").source_path.display().to_string();
            assert_eq!(crash.rendered_location, Some(source_path), "{source}");
            let report = crash.report();
            assert!(
                report.starts_with("\n\n    KeyError: 'anchorname'\n"),
                "{report}"
            );
        }

        // The cut takes the entry with the role out.
        let source = format!(":tocdepth: 1\n\n{in_section}");
        let build = project_build("", &file, &[("index", &source)]);
        let html = "<ul>\n<li><a class=\"reference internal\" href=\"#\">Index</a></li>\n</ul>\n";
        let mut sink = DiagnosticSink::default();
        let toc = toc_of(&build, "index", &mut sink).unwrap();
        assert_eq!(toc, (html.to_string(), true));
        assert_eq!(sink.into_ordered(), []);
    }

    /// The keyword arguments of a template's `toctree()`.
    fn keywords(pairs: &[(&str, Value)]) -> Vec<(String, Value)> {
        let pairs = pairs.iter();
        pairs
            .map(|(name, value)| (name.to_string(), value.clone()))
            .collect()
    }

    /// `toctree(includehidden=…, collapse=…)` as alabaster's `navigation.html`
    /// calls it by default.
    fn alabaster_call() -> Vec<(String, Value)> {
        keywords(&[("includehidden", true.into()), ("collapse", true.into())])
    }

    // oracle: `S5b/plan5b2/probes/p08_sidebar.out`, G; `S5b/t28/q_call.out` for
    // `tags` beside another name and for the empty containers.
    #[test]
    fn toctree_options_follow_python() {
        const D: GlobalToctreeOptions = GlobalToctreeOptions {
            collapse: true,
            includehidden: false,
            maxdepth: 0,
            titles_only: false,
        };
        const UNKNOWN: &str =
            "TypeError(\"global_toctree_for_doc() got an unexpected keyword argument 'unknown'\")";
        const TAGS: &str = "TypeError(\"sphinx.environment.adapters.toctree.\
             global_toctree_for_doc() got multiple values for keyword argument 'tags'\")";
        let depth = |maxdepth| GlobalToctreeOptions { maxdepth, ..D };
        let not_int = |type_name: &str| {
            format!(
                "TypeError(\"int() argument must be a string, a bytes-like object or a real \
                 number, not '{type_name}'\")"
            )
        };
        let not_literal = |text: &str| {
            format!("ValueError(\"invalid literal for int() with base 10: '{text}'\")")
        };
        let text = |text: &str| Value::from(text);
        let none = || Value::from(());
        let list = |items: Vec<i64>| Value::from(items);
        let map: Value = [("a", 1)].into_iter().collect();

        let one = |name: &str, value: Value, options: GlobalToctreeOptions| {
            let options: Result<GlobalToctreeOptions, String> = Ok(options);
            (keywords(&[(name, value)]), options)
        };
        let fails = |pairs: &[(&str, Value)], reason: &str| {
            let reason: Result<GlobalToctreeOptions, String> = Err(reason.to_string());
            (keywords(pairs), reason)
        };
        let expanded = GlobalToctreeOptions {
            collapse: false,
            ..D
        };
        let hidden = GlobalToctreeOptions {
            includehidden: true,
            ..D
        };
        let titles = GlobalToctreeOptions {
            titles_only: true,
            ..D
        };
        for (kwargs, expected) in [
            (Vec::new(), Ok(D)),
            one("collapse", false.into(), expanded),
            one("collapse", text(""), expanded),
            one("collapse", 0.into(), expanded),
            one("collapse", none(), expanded),
            one("collapse", Value::UNDEFINED, expanded),
            one("collapse", true.into(), D),
            one("collapse", text("false"), D),
            one("collapse", text("true"), D),
            one("includehidden", true.into(), hidden),
            one("includehidden", text("true"), hidden),
            one("includehidden", text("false"), hidden),
            one("includehidden", false.into(), D),
            one("includehidden", text(""), D),
            one("titles_only", true.into(), titles),
            one("titles_only", text("false"), titles),
            one("titles_only", text(""), D),
            one("maxdepth", 1.into(), depth(1)),
            one("maxdepth", text("1"), depth(1)),
            one("maxdepth", text(" 1 "), depth(1)),
            one("maxdepth", true.into(), depth(1)),
            one("maxdepth", text(""), D),
            one("maxdepth", 0.into(), D),
            one("maxdepth", (-1).into(), depth(-1)),
            one("maxdepth", 3.into(), depth(3)),
            one("maxdepth", 2.9.into(), depth(2)),
            one("maxdepth", (-0.5).into(), D),
            one("maxdepth", (i128::MAX).into(), depth(i64::MAX)),
            one("maxdepth", text("-99999999999999999999"), depth(i64::MIN)),
            fails(&[("maxdepth", text("x"))], &not_literal("x")),
            fails(&[("maxdepth", text("1.5"))], &not_literal("1.5")),
            fails(&[("maxdepth", none())], &not_int("NoneType")),
            fails(&[("maxdepth", list(vec![1]))], &not_int("list")),
            fails(&[("maxdepth", list(vec![]))], &not_int("list")),
            fails(&[("maxdepth", map)], &not_int("dict")),
            fails(
                &[("maxdepth", Value::UNDEFINED)],
                "UndefinedError('maxdepth is undefined')",
            ),
            fails(&[("unknown", 1.into())], UNKNOWN),
            fails(&[("unknown", 1.into()), ("maxdepth", text("x"))], UNKNOWN),
            fails(&[("maxdepth", text("x")), ("unknown", 1.into())], UNKNOWN),
            fails(&[("tags", 1.into())], TAGS),
            fails(&[("unknown", 1.into()), ("tags", 1.into())], TAGS),
            // The call of alabaster, then two of the captured cases:
            // `html_theme_basic` and `html_user_templates`.
            (
                keywords(&[("includehidden", text("true")), ("collapse", text("true"))]),
                Ok(hidden),
            ),
            (
                keywords(&[
                    ("includehidden", true.into()),
                    ("collapse", false.into()),
                    ("maxdepth", 2.into()),
                ]),
                Ok(GlobalToctreeOptions {
                    collapse: false,
                    includehidden: true,
                    ..depth(2)
                }),
            ),
            (
                keywords(&[
                    ("maxdepth", 1.into()),
                    ("collapse", false.into()),
                    ("titles_only", true.into()),
                ]),
                Ok(GlobalToctreeOptions {
                    collapse: false,
                    titles_only: true,
                    ..depth(1)
                }),
            ),
        ] {
            assert_eq!(toctree_options(&kwargs), expected, "{kwargs:?}");
        }

        for (exception, message, repr) in [
            (
                "TypeError",
                "not enough arguments for format string",
                "TypeError('not enough arguments for format string')",
            ),
            ("AssertionError", "", "AssertionError()"),
        ] {
            let crash = SphinxCrash::python(exception, message.to_string(), LogLocation::None);
            assert_eq!(exception_repr(&crash), repr);
        }
    }

    #[test]
    fn sidebar_toctrees_follow_sphinx() {
        const P2: &str = "<p class=\"caption\" role=\"heading\">\
             <span class=\"caption-text\">Cap</span></p>\n\
             <ul class=\"current\">\n\
             <li class=\"toctree-l1 current\">\
             <a class=\"current reference internal\" href=\"#\">Title</a></li>\n\
             <li class=\"toctree-l1\">\
             <a class=\"reference external\" href=\"https://example.org/\">Ext</a></li>\n\
             <li class=\"toctree-l1\">\
             <a class=\"reference internal\" href=\"genindex.html\">Index</a></li>\n</ul>\n";
        let projects = adapter_projects();
        let (mut rows, mut named) = (0, Vec::new());
        for project in &projects {
            let build = project.build();
            for row in &project.global_toctree {
                rows += 1;
                let docname = row.docname.as_str();
                let page = PageShared::new(&build.cx(docname));
                let kwargs = keywords(&[
                    ("collapse", row.collapse.into()),
                    ("includehidden", row.includehidden.into()),
                    ("maxdepth", row.maxdepth.into()),
                    ("titles_only", row.titles_only.into()),
                ]);
                let html = sidebar_toctree(&page, &kwargs);
                let name = format!("{}, {docname}, {kwargs:?}", project.name);
                assert_eq!(html.as_deref(), Ok(row.html.as_str()), "{name}");
                let records = page.take_records().into_iter().map(|(_, record)| record);
                let lines = printed_lines(records);
                assert_eq!(lines, row.warnings, "{name}");

                match (project.name.as_str(), docname, row.includehidden) {
                    ("p3", "index", false) => assert_eq!(row.html, ""),
                    ("p2", "index", true) => assert_eq!(row.html, P2),
                    ("edgeprobe", "index", _) => assert_eq!(
                        lines,
                        [
                            "<SRCDIR>/index.rst:4: WARNING: toctree contains reference to \
                             document 'notitle' that doesn't have a title: no link will be \
                             generated [toc.no_title]"
                        ]
                    ),
                    _ => continue,
                }
                named.push((project.name.as_str(), docname));
            }
        }
        assert_eq!(rows, 37);
        assert_eq!(named.len(), 3, "{named:?}");
    }

    // oracle: `S5b/plan5b2/probes/p08_sidebar.out`, H.
    #[test]
    fn relations_follow_sphinx() {
        let index = "Index\n=====\n\n.. toctree::\n   :numbered:\n\n   intro\n   guide/index\n   \
                     genindex\n\n.. toctree::\n\n   Ext <https://e.org/>\n   last\n";
        let guide = "Guide\n=====\n\n.. toctree::\n\n   install\n   deep/more\n";
        let build = project_build(
            "html_secnumber_suffix = ' - '\n",
            &[],
            &[
                ("index", index),
                ("intro", "Intro & <b>\n===========\n"),
                ("guide/index", guide),
                ("guide/install", "Install\n=======\n"),
                ("guide/deep/more", "More\n====\n"),
                ("last", "Last\n====\n"),
                ("orphan", ":orphan:\n\nOrphan\n======\n"),
            ],
        );
        let numbered = |number: &str, title: &str| {
            format!("<span class=\"section-number\">{number} - </span>{title}")
        };
        let intro = numbered("1", "Intro &amp; &lt;b&gt;");
        let guide = numbered("2", "Guide");
        let install = numbered("2.1", "Install");
        let more = numbered("2.2", "More");

        type Link<'a> = (&'a str, &'a str);
        /// The page, then its previous, next and parent link, then the
        /// documents of its next and previous row.
        type Row<'a> = (
            &'a str,
            Option<Link<'a>>,
            Option<Link<'a>>,
            Option<Link<'a>>,
            [Option<&'a str>; 2],
        );
        let rows: [Row; 7] = [
            (
                "index",
                None,
                Some(("intro.html", &intro)),
                None,
                [Some("intro"), None],
            ),
            (
                "intro",
                Some(("index.html", "Index")),
                Some(("guide/index.html", &guide)),
                None,
                [Some("guide/index"), Some("index")],
            ),
            (
                "guide/index",
                Some(("../intro.html", &intro)),
                Some(("install.html", &install)),
                None,
                [Some("guide/install"), Some("intro")],
            ),
            (
                "guide/install",
                Some(("index.html", &guide)),
                Some(("deep/more.html", &more)),
                Some(("index.html", &guide)),
                [Some("guide/deep/more"), Some("guide/index")],
            ),
            // The next document is `genindex`, which has no title.
            (
                "guide/deep/more",
                Some(("../install.html", &install)),
                None,
                Some(("../index.html", &guide)),
                [None, Some("guide/install")],
            ),
            ("last", None, None, None, [None, None]),
            ("orphan", None, None, None, [None, None]),
        ];
        for (docname, prev, next, parent, [next_doc, prev_doc]) in rows {
            let mut sink = DiagnosticSink::default();
            let actual = relations(&build.cx(docname), &build.write(docname), &mut sink).unwrap();
            assert_eq!(sink.into_ordered(), [], "{docname}");
            let owned = |(link, title): Link<'_>| (link.to_string(), title.to_string());
            assert_eq!(actual.prev, prev.map(owned), "{docname}");
            assert_eq!(actual.next, next.map(owned), "{docname}");
            let parents: Vec<(String, String)> = parent.map(owned).into_iter().collect();
            assert_eq!(actual.parents, parents, "{docname}");

            let row = |docname: Option<&str>, link: Option<Link<'_>>, key: &str, text: &str| {
                let (docname, (_, title)) = docname.zip(link)?;
                let fields = [docname, title, key, text];
                Some(tuple_value(fields.map(Value::from).to_vec()))
            };
            let expected = [
                row(next_doc, next, "N", "next"),
                row(prev_doc, prev, "P", "previous"),
            ];
            let expected: Vec<Value> = expected.into_iter().flatten().collect();
            let printed = |rows: Vec<Value>| py_str_value(&Value::from(rows));
            assert_eq!(printed(actual.rellinks), printed(expected), "{docname}");
        }
    }

    // oracle: `S5b/t28/q_rel.out`; the location is this crate's.
    #[test]
    fn rellinks_of_html_context_keep_their_type() {
        let alone = [("index", "Index\n=====\n")];
        let untitled = [("index", "Index\n=====\n\n.. toctree::\n\n   genindex\n")];
        let related = [
            ("index", "Index\n=====\n\n.. toctree::\n\n   z\n"),
            ("z", "Zed\n===\n"),
        ];
        for (value, type_name) in [("'ab'", "str"), ("('a',)", "tuple"), ("()", "tuple")] {
            let conf_py = format!("html_context = {{'rellinks': {value}}}\n");
            for documents in [&alone, &untitled] {
                let build = project_build(&conf_py, &[], documents);
                let context = document(&build, "index");
                let expected = value.trim_matches('\'');
                assert_eq!(printed(&context, "rellinks"), expected);
            }
            let build = project_build(&conf_py, &[], &related);
            for docname in ["index", "z"] {
                let mut sink = DiagnosticSink::default();
                let result = relations(&build.cx(docname), &build.write(docname), &mut sink);
                let Err(HtmlError::Crash(crash)) = result else {
                    panic!("{value}, {docname}: no crash");
                };
                let message = format!("'{type_name}' object has no attribute 'append'");
                assert_eq!(crash.exception, "AttributeError");
                assert_eq!(crash.message, message, "{docname}");
                let location = format!("<SRCDIR>/{docname}.rst");
                assert_eq!(crash.rendered_location, Some(location));
            }
        }
        let build = project_build("html_context = {'rellinks': ['x']}\n", &[], &related);
        let context = document(&build, "index");
        let expected = "['x', ('z', 'Zed', 'N', 'next')]";
        assert_eq!(printed(&context, "rellinks"), expected);
    }

    // oracle: `S5b/plan5b2/probes/p08_secnum.out`, C, `p08_k07.out`, 3, and
    // `p08_sidebar.out`, K; `S5b/t28/q_callnone.out` for the arguments without
    // a toctree.
    #[test]
    fn sidebar_errors_are_reprs() {
        let sidebar = |build: &ProjectBuild, pagename: &str, kwargs: &[(String, Value)]| {
            let page = PageShared::new(&build.cx(pagename));
            let result = sidebar_toctree(&page, kwargs);
            assert!(page.take_records().is_empty(), "{pagename}");
            result
        };
        let alabaster = alabaster_call();

        let documents = [
            (
                "index",
                "Index\n=====\n\n.. toctree::\n   :numbered:\n\n   z\n",
            ),
            ("z", "Zed\n===\n"),
        ];
        let suffix = |suffix: &str| {
            let conf_py = format!("html_secnumber_suffix = '{suffix}'\n");
            project_build(&conf_py, &[], &documents)
        };
        for (text, reason) in [
            ("%s ", "TypeError('not enough arguments for format string')"),
            ("%", "ValueError('incomplete format')"),
        ] {
            let result = sidebar(&suffix(text), "genindex", &alabaster);
            assert_eq!(result, Err(reason.to_string()));
        }
        let html = sidebar(&suffix("%% "), "genindex", &alabaster).unwrap();
        assert!(html.contains(">1% Zed</a>"), "{html}");

        let index = ("index", "Index\n=====\n\n.. toctree::\n\n   z\n");
        let title = "Get :download:`f.txt`\n=====================\n";
        let build = project_build("", &[("f.txt", &b"f"[..])], &[index, ("z", title)]);
        for pagename in ["index", "search"] {
            let result = sidebar(&build, pagename, &alabaster);
            assert_eq!(result, Err("KeyError('refuri')".to_string()), "{pagename}");
        }
        let title = "Get :download:`https://e.org/f.zip`\n===================================\n";
        let build = project_build("", &[], &[index, ("z", title)]);
        let html = sidebar(&build, "index", &alabaster).unwrap();
        let link = "<a class=\"reference download external\" download=\"\" \
                    href=\"https://e.org/f.zip\">";
        assert!(html.contains(link), "{html}");

        // Python converts `maxdepth` for each toctree of the root document.
        let build = project_build("", &[], &[("index", "Index\n=====\n")]);
        let depth = keywords(&[("maxdepth", "x".into())]);
        for pagename in ["index", "genindex", "search"] {
            for kwargs in [&[][..], &alabaster, &depth] {
                assert_eq!(sidebar(&build, pagename, kwargs), Ok(String::new()));
            }
            let unknown = sidebar(&build, pagename, &keywords(&[("unknown", 1.into())]));
            assert!(unknown.unwrap_err().starts_with("TypeError("), "{pagename}");
        }
    }

    // oracle: `S5b/plan5b2/probes/p03_page_context.out`, E1 and E2.
    #[test]
    fn sourcename_follows_the_two_options() {
        let documents = [("index", "Doc\n===\n"), ("sub/page", "Doc\n===\n")];
        for (conf_py, expected) in [
            ("", "sub/page.rst.txt"),
            ("html_sourcelink_suffix = ''\n", "sub/page.rst"),
            ("html_sourcelink_suffix = '.rst'\n", "sub/page.rst"),
            ("html_sourcelink_suffix = 'x'\n", "sub/page.rstx"),
            ("html_copy_source = False\n", ""),
        ] {
            let context = document(&project_build(conf_py, &[], &documents), "sub/page");
            assert_eq!(printed(&context, "sourcename"), expected, "{conf_py}");
            assert_eq!(printed(&context, "page_source_suffix"), ".rst");
            let keys: Vec<&str> = context.keys().collect();
            let at = position(&context, "sourcename").unwrap();
            assert_eq!(keys[at - 1..=at + 1], ["rellinks", "sourcename", "toc"]);
        }

        let build = project_build("", &[], &documents);
        let source = Path::new("<SRCDIR>").join("index.txt");
        let write = WriteCx {
            source_path: &source,
            ..build.write("index")
        };
        let context = document_of(&build, &write);
        assert_eq!(printed(&context, "sourcename"), "index.txt");
        assert_eq!(printed(&context, "page_source_suffix"), ".txt");
    }

    // oracle: `S5b/plan5b2/probes/p03_page_context.out`, G1.
    #[test]
    fn meta_follows_ruling_q16b_1() {
        const DOC: &str = "Doc\n===\n";
        let build = project_build(
            "",
            &[],
            &[
                ("index", "Doc\n===\n\n.. toctree::\n\n   b\n   zz\n"),
                ("a", DOC),
                ("b", DOC),
                ("c", ":author: Me\n:tocdepth: 1\n:nosearch:\n\nDoc\n===\n"),
                ("o", ":orphan:\n\nDoc\n===\n"),
                ("zz", DOC),
            ],
        );
        for (docname, expected) in [
            ("index", "None"),
            ("a", "{}"),
            ("b", "{}"),
            ("zz", "{}"),
            ("o", "{'orphan': ''}"),
            ("c", "{'author': 'Me', 'nosearch': '', 'tocdepth': 1}"),
        ] {
            assert_eq!(printed(&document(&build, docname), "meta"), expected);
        }
    }

    const MATHJAX: &str = "https://cdn.jsdelivr.net/npm/mathjax@4/tex-mml-chtml.js";

    /// The slot's result for a page of a project with this `conf.py`, and
    /// the scripts it adds.
    fn mathjax(conf_py: &str, has_maths: bool) -> (Result<(), HtmlError>, Vec<JsFile>) {
        let (dir, config) = test_config(conf_py, &[]);
        let dirs = BuildDirs {
            srcdir: dir.path().to_path_buf(),
            confdir: dir.path().to_path_buf(),
            outdir: dir.path().join("_out"),
        };
        let (step, copied, _) = prepared(&config, dirs);
        copied.unwrap();
        let build = step.build();
        let mut scripts = build.assets.script_files.clone();
        let mut sink = DiagnosticSink::default();
        let result = mathjax_scripts(build, has_maths, &mut scripts, &mut sink);
        assert_eq!(sink.into_ordered(), [], "{conf_py}");
        let known = build.assets.script_files.len();
        assert_eq!(scripts[..known], build.assets.script_files, "{conf_py}");
        (result, scripts.split_off(known))
    }

    // oracle: `S5b/plan5b2/probes/p06_mathjax.out`; the values of another
    // type, `S5b/t24/probe_types.out`.
    #[test]
    fn mathjax_scripts_rows() {
        type Attribute<'a> = (&'a str, PyLiteral);
        let file = |filename: &str, priority: PyLiteral, attributes: &[Attribute]| JsFile {
            filename: filename.to_string(),
            priority: Priority::of(priority).unwrap(),
            attributes: attributes
                .iter()
                .map(|(name, value)| (name.to_string(), value.clone()))
                .collect(),
        };
        let loader = |attributes: &[Attribute]| file(MATHJAX, i(500), attributes);
        let body = |text: &str| file("", i(500), &[("body", s(text))]);
        let defer = || ("defer", s("defer"));
        let default = || vec![loader(&[defer()])];
        let project = |priority: &str| {
            format!("html_js_files = [('{MATHJAX}', {{'defer': 'defer'{priority}}})]\n")
        };
        for (conf_py, has_maths, expected) in [
            ("", true, default()),
            ("", false, vec![]),
            ("mathjax3_config = {'three': 3}\n", false, vec![]),
            (
                "mathjax_path = 'mj/tex.js'\n",
                true,
                vec![file("_static/mj/tex.js", i(500), &[defer()])],
            ),
            (
                "mathjax_path = '/abs/mj.js'\n",
                true,
                vec![file("/abs/mj.js", i(500), &[defer()])],
            ),
            (
                "mathjax_path = 'https://example.org/mj.js?config=a&b'\n",
                true,
                vec![file(
                    "https://example.org/mj.js?config=a&b",
                    i(500),
                    &[defer()],
                )],
            ),
            (
                "mathjax_options = {'async': 'async'}\n",
                true,
                vec![loader(&[("async", s("async"))])],
            ),
            (
                "mathjax_options = {'defer': 'x'}\n",
                true,
                vec![loader(&[("defer", s("x"))])],
            ),
            (
                "mathjax_options = {'integrity': 'sha384-x', 'crossorigin': 'anonymous'}\n",
                true,
                vec![loader(&[
                    ("integrity", s("sha384-x")),
                    ("crossorigin", s("anonymous")),
                    defer(),
                ])],
            ),
            (
                "mathjax_options = {'nomodule': None, 'id': ''}\n",
                true,
                vec![loader(&[
                    ("nomodule", PyLiteral::None),
                    ("id", s("")),
                    defer(),
                ])],
            ),
            (
                "mathjax_options = {'priority': 100}\n",
                true,
                vec![file(MATHJAX, i(100), &[defer()])],
            ),
            (
                "mathjax_options = {'priority': 199.5}\n",
                true,
                vec![file(MATHJAX, PyLiteral::Float(199.5), &[defer()])],
            ),
            (
                "mathjax_options = {'body': 'ignored()'}\n",
                true,
                vec![loader(&[("body", s("ignored()")), defer()])],
            ),
            (
                "mathjax_options = {'data-n': 1}\n",
                true,
                vec![loader(&[("data-n", i(1)), defer()])],
            ),
            (
                "mathjax3_config = {'tex': {'inlineMath': [['$', '$'], ['\\\\(', '\\\\)']]}, \
                 'b': True, 'n': None, 'f': 1.5, 'é': '</script>'}\n",
                true,
                vec![
                    body(
                        r#"window.MathJax = {"tex": {"inlineMath": [["$", "$"], ["\\(", "\\)"]]}, "b": true, "n": null, "f": 1.5, "\u00e9": "</script>"}"#,
                    ),
                    loader(&[defer()]),
                ],
            ),
            (
                "mathjax4_config = {'four': 4}\nmathjax3_config = {'three': 3}\n",
                true,
                vec![
                    body(r#"window.MathJax = {"three": 3}"#),
                    body(r#"window.MathJax = {"four": 4}"#),
                    loader(&[defer()]),
                ],
            ),
            (
                "mathjax3_config = {}\nmathjax4_config = {}\n",
                true,
                default(),
            ),
            (
                "mathjax3_config = [1, 'a']\n",
                true,
                vec![body(r#"window.MathJax = [1, "a"]"#), loader(&[defer()])],
            ),
            ("mathjax_config = {'a': 1}\n", true, default()),
            ("mathjax2_config = {'a': 1}\n", true, default()),
            ("mathjax_config_path = 'mjconf.js'\n", true, default()),
            (&project(", 'priority': 500"), true, vec![]),
            (&project(""), true, default()),
            // Another renderer: no error, and no loader.
            (
                "extensions = ['sphinx.ext.imgmath']\nmathjax_path = ''\n",
                true,
                vec![],
            ),
            ("mathjax_path = 5\n", false, vec![]),
            ("mathjax_options = None\n", true, default()),
            ("mathjax_options = 0\n", true, default()),
            ("mathjax_options = []\n", true, default()),
            (
                "mathjax_options = [['a', 'b'], ('defer', 'x'), 'cd', ('a', 'e')]\n",
                true,
                vec![loader(&[("a", s("e")), ("defer", s("x")), ("c", s("d"))])],
            ),
        ] {
            let (result, added) = mathjax(conf_py, has_maths);
            assert!(result.is_ok(), "{conf_py}: {result:?}");
            // The equality of `JsFile` ignores the order of the attributes.
            assert_eq!(format!("{added:?}"), format!("{expected:?}"), "{conf_py}");
        }
    }

    // The exit status is Sphinx's (`S5b/t24/probe_imgmath.out`), the scripts
    // are this crate's own.
    #[test]
    fn mathjax_scripts_under_another_renderer() {
        const DEFAULT: (&str, &[(&str, &str)]) = (MATHJAX, &[("defer", "defer")]);
        for (values, (filename, attributes)) in [
            // Values MathJax can use stay.
            (
                "mathjax_path = 'mj.js'\nmathjax_options = {'async': 'x'}",
                ("_static/mj.js", &[("async", "x")][..]),
            ),
            (
                "mathjax_path = 'MathJax.js?config=a'",
                ("_static/MathJax.js?config=a", DEFAULT.1),
            ),
            // One that fails gives way to its default, the other stays.
            (
                "mathjax_path = 'mj.js'\nmathjax_options = {'priority': 'x', 'async': 'x'}",
                ("_static/mj.js", DEFAULT.1),
            ),
            (
                "mathjax_path = 'mj.js?x'\nmathjax_options = {'async': 'x'}",
                (MATHJAX, &[("async", "x")]),
            ),
            ("mathjax_path = 5", DEFAULT),
            ("mathjax_path = ['a']", DEFAULT),
            ("mathjax_path = '.'", DEFAULT),
            ("mathjax_options = {'data-n': 1}", DEFAULT),
            ("mathjax_options = {'filename': 'x'}", DEFAULT),
            ("mathjax_options = {'self': 'x'}", DEFAULT),
            ("mathjax_options = 'ab'", DEFAULT),
            ("mathjax_options = 5", DEFAULT),
        ] {
            let conf_py = format!("extensions = ['sphinx.ext.imgmath']\n{values}\n");
            let (result, added) = mathjax(&conf_py, true);
            assert!(result.is_ok(), "{values}: {result:?}");
            let attributes = attributes.iter();
            let expected = JsFile {
                filename: filename.to_string(),
                priority: SCRIPT_PRIORITY.into(),
                attributes: attributes.map(|(n, v)| (n.to_string(), s(v))).collect(),
            };
            assert_eq!(added, [expected], "{values}");
        }
    }

    fn mathjax_crash(conf_py: &str, has_maths: bool) -> SphinxCrash {
        match mathjax(conf_py, has_maths).0 {
            Err(HtmlError::Crash(crash)) => crash,
            result => panic!("{conf_py}: {result:?}"),
        }
    }

    // oracle: `S5b/plan5b2/probes/p06_c8.out`, `p06_c8b.out`,
    // `S5b/t24/probe_types.out`.
    #[test]
    fn mathjax_errors_follow_sphinx() {
        // Before it looks for math.
        for value in ["''", "None", "0", "[]"] {
            for has_maths in [false, true] {
                let crash = mathjax_crash(&format!("mathjax_path = {value}\n"), has_maths);
                assert_eq!(crash.exception, "sphinx.errors.ExtensionError", "{value}");
                assert_eq!(crash.category, Some("Extension error"), "{value}");
                assert!(crash.deliberate, "{value}");
                assert_eq!(
                    crash.report(),
                    "\nExtension error!\n\n    sphinx.errors.ExtensionError: mathjax_path config \
                     value must be set for the mathjax extension to work\n",
                    "{value}"
                );
            }
        }

        let twice = |key: &str| {
            format!("StandaloneHTMLBuilder.add_js_file() got multiple values for argument '{key}'")
        };
        let length = |at: usize, length: usize| {
            format!("dictionary update sequence element #{at} has length {length}; 2 is required")
        };
        let join = |name: &str| {
            format!("join() argument must be str, bytes, or os.PathLike object, not '{name}'")
        };
        for (conf_py, cause) in [
            ("mathjax_options = {'filename': 'x.js'}", twice("filename")),
            ("mathjax_options = {'self': 'x'}", twice("self")),
            (
                "mathjax_options = {'self': 'x', 'filename': 'y'}",
                twice("self"),
            ),
            (
                "mathjax_options = {'filename': 'x', 'self': 'y'}",
                twice("filename"),
            ),
            (
                "mathjax_options = True",
                "'bool' object is not iterable".to_string(),
            ),
            ("mathjax_options = 'ab'", length(0, 1)),
            ("mathjax_options = [('a', 'b'), 'xyz']", length(1, 3)),
            ("mathjax_options = [{'a': 1}]", length(0, 1)),
            (
                "mathjax_options = [('a', 'b'), None]",
                "cannot convert dictionary update sequence element #1 to a sequence".to_string(),
            ),
            (
                "mathjax_options = [('filename', 'x'), (1, 'y')]",
                "keywords must be strings".to_string(),
            ),
            (
                "mathjax_path = 5",
                "argument of type 'int' is not iterable".to_string(),
            ),
            ("mathjax_path = ['a']", join("list")),
            ("mathjax_path = {'a': 1}", join("dict")),
            // The arguments are bound before the path is read, and the
            // priority is read last.
            (
                "mathjax_path = 5\nmathjax_options = {'filename': 'x'}",
                twice("filename"),
            ),
            (
                "mathjax_path = 5\nmathjax_options = {'priority': 'x'}",
                "argument of type 'int' is not iterable".to_string(),
            ),
        ] {
            let conf_py = format!("{conf_py}\n");
            let crash = mathjax_crash(&conf_py, true);
            assert_eq!(crash.exception, "sphinx.errors.ExtensionError", "{conf_py}");
            assert_eq!(
                crash.category,
                Some("Extension error (sphinx.ext.mathjax)"),
                "{conf_py}"
            );
            assert!(!crash.deliberate, "{conf_py}");
            assert_eq!(
                crash.message,
                format!(
                    "Handler <function install_mathjax at 0x...> for event 'html-page-context' \
                     threw an exception (exception: {cause})"
                )
            );
            assert!(mathjax(&conf_py, false).0.is_ok(), "{conf_py}");
        }

        for (value, name) in [("'x'", "str"), ("None", "NoneType")] {
            let conf_py = format!("mathjax_options = {{'priority': {value}}}\n");
            let crash = mathjax_crash(&conf_py, true);
            assert_eq!(crash.exception, "TypeError");
            assert_eq!(
                crash.message,
                format!("'<' not supported between instances of '{name}' and 'int'")
            );
            assert_eq!(crash.category, None);
            assert!(mathjax(&conf_py, false).0.is_ok());
        }
    }
}
