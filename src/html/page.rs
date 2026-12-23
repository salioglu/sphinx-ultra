//! One page of the output: `StandaloneHTMLBuilder.handle_page`
//! (`SP/sphinx/builders/html/__init__.py:1070-1257`).

use std::path::Path;
use std::sync::Arc;

use super::context::{page_context_with, Context, PageShared};
use super::jinja::{TemplateError, TemplateFailure, MISSING_TEMPLATE};
use super::static_files::{copy_output, output_path, warning, write_output};
use super::{notice, render_error, HtmlBuild, HtmlError};
use crate::diagnostics::{DiagnosticSink, Location};
use crate::env::DocPaths;
use crate::error::ConfigError;
use crate::matching::pattern_match;
use crate::rst::SphinxCrash;
use crate::utils::py_repr_str;

/// One render of a page.
pub(crate) struct PageCx<'a> {
    pub(crate) build: &'a Arc<HtmlBuild>,
    pub(crate) paths: &'a Arc<DocPaths>,
    pub(crate) pagename: &'a str,
    /// The source file of the document the page is of; `None` for an index.
    pub(crate) source: Option<&'a Path>,
}

impl PageCx<'_> {
    /// The end of the build with a crash of this page. Its place is the
    /// document; that of an index is none.
    pub(crate) fn crash(&self, crash: SphinxCrash) -> HtmlError {
        let location = self.source.map_or(Location::None, |path| Location::Path {
            path: path.display().to_string(),
            line: None,
        });
        crash.rendered_at(location).into()
    }
}

/// `handle_page`: the text of the page, its file and the copy of its source.
/// `addctx` is the page's own context: a document's
/// ([`super::context::document_context`]) or an index's. A page that cannot
/// be written is a record.
pub(crate) fn render_page(
    cx: &PageCx<'_>,
    template: &str,
    addctx: &Context,
    sink: &mut DiagnosticSink,
) -> Result<(), HtmlError> {
    render_page_with(cx, template, addctx, sink, &notice)
}

/// [`render_page`], which gives the texts of its NOTICEs to `notice`.
fn render_page_with(
    cx: &PageCx<'_>,
    template: &str,
    addctx: &Context,
    sink: &mut DiagnosticSink,
    notice: &dyn Fn(&str),
) -> Result<(), HtmlError> {
    let own_error = |message: String| HtmlError::Config(ConfigError(message));
    let text = page_text_with(cx, template, addctx, sink, notice)?;

    let page = format!("{}.html", cx.pagename);
    let path = output_path(cx.build, &page);
    let dir = path.parent().expect("a page is below the output directory");
    std::fs::create_dir_all(dir).map_err(|error| {
        own_error(format!(
            "sphinx-ultra cannot create {}: {error}",
            dir.display()
        ))
    })?;
    if let Err(error) = write_output(cx.build, &page, text.as_bytes()) {
        sink.push_next(warning(format!(
            "error writing file {}: {error}",
            path.display()
        )));
    }

    let Some(source) = cx.source.filter(|_| cx.build.config.html_copy_source) else {
        return Ok(());
    };
    let sourcename = addctx.get("sourcename").and_then(|name| name.as_str());
    let Some(sourcename) = sourcename.filter(|name| !name.is_empty()) else {
        return Ok(());
    };
    let copy = format!("_sources/{sourcename}");
    let copied = std::fs::read(source).and_then(|bytes| copy_output(cx.build, &copy, &bytes));
    copied.map_err(|error| {
        own_error(format!(
            "sphinx-ultra cannot copy {} to {}: {error}",
            source.display(),
            output_path(cx.build, &copy).display()
        ))
    })
}

/// [`render_page`] without the two writes: the text of the page.
#[cfg(test)]
pub(crate) fn page_text(
    cx: &PageCx<'_>,
    template: &str,
    addctx: &Context,
    sink: &mut DiagnosticSink,
) -> Result<String, HtmlError> {
    page_text_with(cx, template, addctx, sink, &notice)
}

/// [`page_text`], which gives the texts of its NOTICEs to `notice`.
fn page_text_with(
    cx: &PageCx<'_>,
    template: &str,
    addctx: &Context,
    sink: &mut DiagnosticSink,
    notice: &dyn Fn(&str),
) -> Result<String, HtmlError> {
    let shared = Arc::new(PageShared::new(cx));
    let context = page_context_with(cx, &shared, addctx, sink, notice)?;
    render_context(cx, &shared, template, &context, sink, notice)
}

/// The render of `template` under the whole context of a page. The records
/// of the template and of the functions it calls reach `sink` in the order
/// they were logged, also when the render fails.
pub(crate) fn render_context(
    cx: &PageCx<'_>,
    shared: &PageShared,
    template: &str,
    context: &Context,
    sink: &mut DiagnosticSink,
    notice: &dyn Fn(&str),
) -> Result<String, HtmlError> {
    let rendered = cx.build.templates.render(template, context.to_value());
    let (text, warnings, notices) = match rendered {
        Ok(rendered) => (Ok(rendered.text), rendered.warnings, rendered.notices),
        Err(mut error) => {
            let warnings = std::mem::take(&mut error.warnings);
            let notices = std::mem::take(&mut error.notices);
            (Err(error), warnings, notices)
        }
    };
    let mut records = shared.take_records().into_iter().peekable();
    for (index, message) in warnings.into_iter().enumerate() {
        while let Some((_, record)) = records.next_if(|(before, _)| *before <= index) {
            sink.push_next(record);
        }
        sink.push_next(warning(message));
    }
    for (_, record) in records {
        sink.push_next(record);
    }
    for text in notices {
        cx.build.notice_once(text, notice);
    }
    text.map_err(|error| page_failure(cx, shared.take_raised(), &error))
}

/// What a failed render of the page ends the build with: Sphinx's error for
/// the exception a function of the context raised, or an error of this
/// crate's own, which names the page. Under the fallback theme a template
/// that is missing can be one of the project's own theme.
pub(crate) fn page_failure(
    cx: &PageCx<'_>,
    raised: Option<String>,
    error: &TemplateError,
) -> HtmlError {
    if let Some(reason) = raised {
        return cx.crash(render_error(cx.pagename, &reason));
    }
    let page = py_repr_str(cx.pagename);
    let cause = match &cx.build.unbuilt_theme {
        Some(theme) if error.construct == MISSING_TEMPLATE => format!(
            "; html_theme {} is not built into sphinx-ultra, which renders the project with \
             alabaster and has no template of that theme",
            py_repr_str(theme)
        ),
        _ if error.kind == TemplateFailure::Shared => {
            "; Sphinx 9.1.0 fails on this template too".to_string()
        }
        _ => String::new(),
    };
    HtmlError::Config(ConfigError(format!(
        "{} for the page {page}{cause}",
        error.message()
    )))
}

/// The templates of the page's sidebars (`_get_sidebars`, `:1040-1060`): the
/// theme's, or those of the pattern of `html_sidebars` that matches the
/// page; and the message of each record it logs. Of two patterns that match,
/// the later one counts if it has no wildcard.
pub(crate) fn sidebars(
    theme_default: &[String],
    html_sidebars: &[(String, Vec<String>)],
    pagename: &str,
) -> (Vec<String>, Vec<String>) {
    let has_wildcard = |pattern: &str| pattern.contains(['*', '?', '[']);
    let mut matched: Option<&str> = None;
    let mut sidebars = theme_default;
    let mut messages = Vec::new();
    for (pattern, names) in html_sidebars {
        if !pattern_match(pagename, pattern).unwrap_or(false) {
            continue;
        }
        if let Some(matched) = matched.filter(|_| has_wildcard(pattern)) {
            if has_wildcard(matched) {
                messages.push(format!(
                    "page {pagename} matches two patterns in html_sidebars: {} and {}",
                    py_repr_str(matched),
                    py_repr_str(pattern)
                ));
            }
            continue;
        }
        matched = Some(pattern);
        sidebars = names;
    }
    (sidebars.to_vec(), messages)
}

/// Whether `codecs.lookup(name)` of CPython 3.12 is the UTF-8 codec. It
/// lower-cases the name and makes one `_` of each run of bytes that are
/// neither ASCII letters, digits nor `.`, less one at an end
/// (`_Py_normalize_encoding`); an alias is looked up with `_` for `.` too.
pub(crate) fn is_utf8_spelling(name: &str) -> bool {
    let parts = name.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.'));
    let parts: Vec<&str> = parts.filter(|part| !part.is_empty()).collect();
    let normalized = parts.join("_").to_ascii_lowercase();
    normalized == "utf_8"
        || matches!(
            normalized.replace('.', "_").as_str(),
            "u8" | "utf" | "utf8" | "utf8_ucs2" | "utf8_ucs4" | "cp65001"
        )
}

/// The NOTICE of an `html_output_encoding` that is no spelling of UTF-8, the
/// only encoding pages are written in.
pub(crate) fn encoding_notice(value: &str) -> Option<String> {
    (!is_utf8_spelling(value)).then(|| {
        format!(
            "html_output_encoding {} is not supported by sphinx-ultra: pages are written as UTF-8",
            py_repr_str(value)
        )
    })
}

/// The projects the tests render pages of, and the captured builds of Sphinx
/// they are compared with.
#[cfg(test)]
pub(crate) mod testing {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use minijinja::value::{from_args, Kwargs};
    use minijinja::{Error, ErrorKind, State, Value};
    use serde_json::Value as Json;

    use super::{render_context, PageCx};
    use crate::builder::BuilderKind;
    use crate::config::BuildConfig;
    use crate::diagnostics::DiagnosticSink;
    use crate::env::genindex::{create_index, IndexGroup};
    use crate::env::py_domain::{generate_modindex, PyModindex};
    use crate::env::DocPaths;
    use crate::html::assets::{JsFile, Priority};
    use crate::html::builder::{prepared_with, BuildDirs, HtmlWriteStep};
    use crate::html::context::{
        captured_case_config, mismatches_where, page_context, test_config, Context, PageShared,
    };
    use crate::html::jinja::capture::{self, CapturedCase, CapturedPage};
    use crate::html::jinja::globals::py_str_value;
    use crate::html::notice;
    use crate::html::pytext::PyLiteral;
    use crate::html::translator::WriteCx;
    use crate::html::uri::{relative_uri, UriPolicy};
    use crate::pydate::FixedClock;
    use crate::transforms::test_support::{merge_project, Project};

    /// A project read and prepared for its pages, its documents noted at
    /// `<SRCDIR>/<docname>.rst`. The output directory is `_out` in `dir`.
    pub(crate) struct ProjectBuild {
        case: Option<&'static CapturedCase>,
        pub(crate) step: HtmlWriteStep,
        pub(crate) project: Project,
        pub(crate) paths: Arc<DocPaths>,
        pub(crate) dir: tempfile::TempDir,
        documents: BTreeMap<String, DocumentPaths>,
    }

    /// The build of a captured case.
    pub(crate) type CaseBuild = ProjectBuild;

    /// What a [`WriteCx`] borrows.
    struct DocumentPaths {
        source: PathBuf,
        imgpath: String,
        dlpath: String,
    }

    /// A document with a module, a function and an index entry of each form,
    /// with the characters that are escaped in a page.
    pub(crate) const INDEXED: &str = "Root
====

.. py:module:: zeta.mod
   :synopsis: A <b> & \"c\"
   :platform: Unix & <x>
   :deprecated:

.. py:function:: f()

.. index:: single: a <b> & \"c\"
.. index:: pair: p&q; r<s
.. index:: see: x<y; z&w
.. index:: single: <angle first
.. index:: single: main entry; sub <i>
.. index:: !bang & main

text
";

    /// 2023-11-14 22:13:20 UTC, the date of the captured builds.
    pub(crate) fn clock() -> FixedClock {
        let date = chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        FixedClock(date.fixed_offset())
    }

    /// The build of the project with this `conf.py`, these files beside it
    /// and these documents, `(docname, source)` pairs.
    pub(crate) fn project_build(
        conf_py: &str,
        files: &[(&str, &[u8])],
        documents: &[(&str, &str)],
    ) -> ProjectBuild {
        let (dir, config) = test_config(conf_py, files);
        let srcdir = dir.path().to_path_buf();
        built(None, &config, srcdir, dir, documents)
    }

    /// The build of a captured case over its own files.
    pub(crate) fn case_build(case: &'static CapturedCase) -> CaseBuild {
        let (config, srcdir) = captured_case_config(&case.case);
        let source = |docname: &String| {
            let file = format!("{docname}.rst");
            std::fs::read_to_string(srcdir.join(file.split('/').collect::<PathBuf>())).unwrap()
        };
        let sources: Vec<String> = case.all_docs.iter().map(source).collect();
        let documents = case.all_docs.iter().map(String::as_str);
        let documents: Vec<_> = documents.zip(sources.iter().map(String::as_str)).collect();
        let dir = tempfile::tempdir().unwrap();
        let build = built(Some(case), &config, srcdir, dir, &documents);
        let read: Vec<&String> = build.project.env.all_docs.keys().collect();
        assert!(read.into_iter().eq(&case.all_docs), "{}", case.case);
        build
    }

    fn built(
        case: Option<&'static CapturedCase>,
        config: &BuildConfig,
        srcdir: PathBuf,
        dir: tempfile::TempDir,
        documents: &[(&str, &str)],
    ) -> ProjectBuild {
        let mut sorted = documents.to_vec();
        sorted.sort();
        let mut project = merge_project(&sorted);
        project.env.root_doc = "index".to_string();

        let outdir = dir.path().join("_out");
        std::fs::create_dir(&outdir).unwrap();
        let dirs = BuildDirs {
            confdir: srcdir.clone(),
            srcdir,
            outdir,
        };
        let (step, copied, _) = prepared_with(config, dirs, &project.env, &clock());
        copied.unwrap();

        let uris = UriPolicy::new(BuilderKind::Html);
        let mut paths = DocPaths::new(Path::new("<SRCDIR>"), ".rst");
        let mut noted = BTreeMap::new();
        for (docname, doctree) in &project.doctrees {
            let source = PathBuf::from(format!("<SRCDIR>/{docname}.rst"));
            paths.note(docname, &source, &doctree.sources);
            let page = uris.target_uri(docname);
            let document = DocumentPaths {
                source,
                imgpath: relative_uri(&page, "_images"),
                dlpath: relative_uri(&page, "_downloads"),
            };
            noted.insert(docname.clone(), document);
        }
        ProjectBuild {
            case,
            step,
            project,
            paths: Arc::new(paths),
            dir,
            documents: noted,
        }
    }

    impl ProjectBuild {
        /// The render of `pagename`, a document or an index page.
        pub(crate) fn cx<'a>(&'a self, pagename: &'a str) -> PageCx<'a> {
            let document = self.documents.get(pagename);
            PageCx {
                build: self.step.shared(),
                paths: &self.paths,
                pagename,
                source: document.map(|document| document.source.as_path()),
            }
        }

        /// The translation of the document `docname`, as it was read.
        pub(crate) fn write<'a>(&'a self, docname: &'a str) -> WriteCx<'a> {
            let mut doctrees = self.project.doctrees.iter();
            let (_, doctree) = doctrees.find(|(name, _)| name == docname).unwrap();
            let document = &self.documents[docname];
            WriteCx {
                config: &self.step.build().writer,
                docname,
                doctree,
                source_path: &document.source,
                srcdir: Path::new("<SRCDIR>"),
                env: &self.project.env,
                uris: UriPolicy::new(BuilderKind::Html),
                imgpath: &document.imgpath,
                dlpath: &document.dlpath,
            }
        }

        /// The general index and the module index, as the build makes them.
        pub(crate) fn indices(&self, common_prefix: &[String]) -> (Vec<IndexGroup>, PyModindex) {
            let env = &self.project.env;
            let uris = UriPolicy::new(BuilderKind::Html);
            let rel_uri = |docname: &str| Some(uris.relative_uri("genindex", docname));
            let mut messages = Vec::new();
            let genindex = create_index(env, &rel_uri, &mut messages);
            assert_eq!(messages, []);
            (genindex, generate_modindex(&env.py, common_prefix))
        }

        pub(crate) fn outdir(&self) -> PathBuf {
            self.dir.path().join("_out")
        }
    }

    /// What a page has in Sphinx and not here yet.
    #[derive(Clone, Copy)]
    pub(crate) enum Entry {
        Keys(&'static [&'static str]),
        /// The result of a function of the context.
        Call(&'static str),
    }

    /// The pages an [`Entry`] is of.
    #[derive(Clone, Copy)]
    pub(crate) enum Pages {
        Of(&'static str, &'static [&'static str]),
        Documents,
        All,
    }

    /// What the tests take from the capture instead of comparing it: the
    /// task that ends it, the entry and its pages.
    pub(crate) const EXCEPTED: &[(&str, Entry, Pages)] = &[
        (
            "5b-T24",
            Entry::Keys(&["script_files"]),
            Pages::Of("core/docutils_snippets/docutils-0516", &["index"]),
        ),
        (
            "5b-T26",
            Entry::Keys(&["title"]),
            Pages::Of(
                "core/html_projects/html_chrome_config",
                &["guide/index", "guide/install", "guide/usage", "intro"],
            ),
        ),
        (
            "5b-T27",
            Entry::Keys(&["toc", "display_toc"]),
            Pages::Documents,
        ),
        (
            "5b-T28",
            Entry::Keys(&["prev", "next", "parents", "rellinks"]),
            Pages::Documents,
        ),
        ("5b-T28", Entry::Call("toctree"), Pages::All),
    ];

    /// The captured builds have this date where the environment gives one:
    /// `prepare` takes it from there.
    pub(crate) fn has_the_captured_date(case: &str) -> bool {
        case != "core/html_projects/html_last_updated"
            || std::env::var("SOURCE_DATE_EPOCH").map_or(true, |epoch| epoch == "1700000000")
    }

    /// Whether a page of a case is a document's; the others are index pages.
    pub(crate) fn is_document(case: &CapturedCase, page: &CapturedPage) -> bool {
        case.all_docs.contains(&page.pagename)
    }

    /// The entries of [`EXCEPTED`] for a page of a case.
    fn excepted(case: &CapturedCase, page: &CapturedPage) -> Vec<Entry> {
        let of_page = |pages: &Pages| match pages {
            Pages::Of(name, pagenames) => {
                case.case == *name && pagenames.contains(&page.pagename.as_str())
            }
            Pages::Documents => is_document(case, page),
            Pages::All => true,
        };
        let rows = EXCEPTED.iter().filter(|(_, _, pages)| of_page(pages));
        rows.map(|(_, entry, _)| *entry).collect()
    }

    fn excepted_keys(case: &CapturedCase, page: &CapturedPage) -> Vec<&'static str> {
        let entries = excepted(case, page).into_iter();
        let keys = entries.filter_map(|entry| match entry {
            Entry::Keys(keys) => Some(keys.iter().copied()),
            Entry::Call(_) => None,
        });
        keys.flatten().collect()
    }

    /// The captured value of a key of the page's context.
    pub(crate) fn captured<'p>(page: &'p CapturedPage, key: &str) -> &'p Json {
        let mut items = page.context["items"].as_array().unwrap().iter();
        &items.find(|item| item[0] == key).unwrap()[1]
    }

    fn decoded(value: &Json) -> Value {
        capture::decode(value, &|name| panic!("function {name}"))
    }

    /// Where the context of a page differs from the captured one: the keys
    /// and their order, then each value that [`EXCEPTED`] does not name. The
    /// functions are compared by their calls ([`replayed`]).
    ///
    /// `meta` is `None` or `{}` in Sphinx by the toctrees it resolved
    /// before, and has the order of the document's fields: here a page that
    /// is not the root has `{}` for either, and the order does not count.
    ///
    /// The capture holds the named tuples of `content` as plain ones: only
    /// their items are compared.
    pub(crate) fn page_context_mismatches(
        build: &CaseBuild,
        page: &CapturedPage,
        actual: &Context,
    ) -> Vec<String> {
        let excepted = excepted_keys(build.case.unwrap(), page);
        let is_root = page.pagename == build.project.env.root_doc;
        mismatches_where(actual, &page.context, &|key, actual, expected| {
            if excepted.contains(&key) || expected["__py__"] == "callable" {
                return false;
            }
            let same = match expected {
                expected if key == "content" => *actual == decoded(expected),
                _ if key != "meta" => false,
                Json::Null if !is_root => py_str_value(actual) == "{}",
                Json::Null => false,
                expected => *actual == decoded(expected),
            };
            !same
        })
    }

    /// The captured `script_files` as the objects a template gets.
    fn script_files(captured: &Json) -> Value {
        let literal = |value: &Json| PyLiteral::from_py_json(value).unwrap();
        let file = |file: &Json| {
            let PyLiteral::Dict(attributes) = literal(&file["attributes"]) else {
                panic!("{file}");
            };
            Value::from_object(JsFile {
                filename: file["filename"].as_str().unwrap_or_default().to_string(),
                priority: Priority::of(literal(&file["priority"])).unwrap(),
                attributes,
            })
        };
        captured.as_array().unwrap().iter().map(file).collect()
    }

    /// The text of a captured page under the context of `cx` and `addctx`,
    /// what [`EXCEPTED`] names taken from the capture. Each call of the five
    /// functions must be the recorded one, with its result.
    pub(crate) fn replayed(
        build: &CaseBuild,
        page: &'static CapturedPage,
        cx: &PageCx<'_>,
        addctx: &Context,
    ) -> Result<String, String> {
        let case = build.case.unwrap();
        let mut sink = DiagnosticSink::default();
        let shared = Arc::new(PageShared::new(cx));
        let context = page_context(cx, &shared, addctx, &mut sink);
        let mut context = context.map_err(|error| format!("{error:?}"))?;
        for key in excepted_keys(case, page) {
            let value = captured(page, key);
            context.set(
                key,
                match key {
                    "script_files" => script_files(value),
                    _ => decoded(value),
                },
            );
        }

        let next = Arc::new(AtomicUsize::new(0));
        for name in ["pathto", "hasdoc", "toctree", "css_tag", "js_tag"] {
            let own = context.get(name).unwrap().clone();
            let mut entries = excepted(case, page).into_iter();
            let is_excepted = entries.any(|e| matches!(e, Entry::Call(call) if call == name));
            let next = Arc::clone(&next);
            let call = move |state: &State, args: &[Value]| -> Result<Value, Error> {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let differs = |what: String| {
                    let detail = format!("call {at}, {name}{args:?}: {what}");
                    Error::new(ErrorKind::InvalidOperation, detail)
                };
                let recorded = page.calls.get(at).filter(|call| call["fn"] == name);
                let recorded = recorded
                    .ok_or_else(|| differs(format!("recorded: {:?}", page.calls.get(at))))?;
                // The argument of a tag is an object here.
                if !name.ends_with("_tag") {
                    let (positional, keywords): (&[Value], Kwargs) = from_args(args)?;
                    let actual = [Value::from(positional.to_vec()), Value::from(keywords)];
                    let expected = [decoded(&recorded["args"]), decoded(&recorded["kwargs"])];
                    if actual != expected {
                        return Err(differs(format!("recorded: {expected:?}")));
                    }
                }
                let result = own.call(state, args)?;
                let expected = decoded(&recorded["result"]);
                if is_excepted {
                    return Ok(expected);
                }
                if (result.kind(), &result) != (expected.kind(), &expected) {
                    return Err(differs(format!("{result:?}, Sphinx: {expected:?}")));
                }
                Ok(result)
            };
            context.set(name, Value::from_function(call));
        }

        let template = &page.template;
        let text = render_context(cx, &shared, template, &context, &mut sink, &notice);
        let text = text.map_err(|error| format!("{error:?}"))?;
        match next.load(Ordering::Relaxed) {
            made if made == page.calls.len() => Ok(text),
            made => Err(format!("{made} of {} calls", page.calls.len())),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::sync::Arc;

    use minijinja::Value;

    use super::testing::*;
    use super::*;
    use crate::builder::BuilderKind;
    use crate::diagnostics::{Category, Diagnostic, DiagnosticSink, Location, Severity};
    use crate::env::DocPaths;
    use crate::error::ConfigError;
    use crate::html::builder::{prepared_with, BuildDirs};
    use crate::html::context::{
        captured_case_config, document_context, page_context, Context, PageShared,
    };
    use crate::html::jinja::capture::{
        capture, difference, expected_page, reference_file, CapturedPage,
    };
    use crate::html::translator::golden::resolved_document;
    use crate::html::translator::{translate, Output, WriteCx};
    use crate::html::uri::UriPolicy;
    use crate::html::HtmlError;

    // oracle: `S5b/plan5b2/probes/p03_encoding.out` and
    // `S5b/t16b/probe_encoding_names.out`.
    #[test]
    fn utf8_spellings_follow_cpython() {
        for name in [
            "utf-8",
            "UTF-8",
            "Utf_8",
            "utf8",
            "U8",
            "utf",
            "UTF",
            "utf 8",
            " utf-8",
            "utf--8",
            "cp65001",
            "utf8_ucs2",
            "utf8_ucs4",
            // Any byte but an ASCII letter, a digit and `.` separates.
            "utf-8 ",
            "utf\u{e9}8",
            "utf-\u{e9}",
            "utf8.ucs2",
        ] {
            assert!(is_utf8_spelling(name), "{name:?}");
        }
        for name in [
            "utf-8-sig",
            "latin-1",
            "ascii",
            "utf-16",
            "nosuch",
            "",
            "utf.8",
            "u\u{e9}tf8",
        ] {
            assert!(!is_utf8_spelling(name), "{name:?}");
        }
        assert_eq!(
            encoding_notice("latin-1").as_deref(),
            Some(
                "html_output_encoding 'latin-1' is not supported by sphinx-ultra: pages are \
                 written as UTF-8"
            )
        );
        assert_eq!(encoding_notice("UTF-8"), None);
    }

    // oracle: `S5b/plan5b2/probes/p03_sidebars.out`.
    #[test]
    fn sidebars_follow_sphinx() {
        let strings = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let default = strings(&["d.html"]);
        type Patterns<'a> = &'a [(&'a str, &'a [&'a str])];
        let star: Patterns = &[("*", &["one.html"]), ("a*", &["two.html"])];
        let brackets: Patterns = &[("?", &[]), ("[ab]", &["l.html"]), ("sub/*", &[])];
        type Row<'a> = (
            Patterns<'a>,
            &'a str,
            &'a [&'a str],
            &'a [(&'a str, &'a str)],
        );
        let rows: [Row; 11] = [
            (star, "a", &["one.html"], &[("*", "a*")]),
            (star, "sub/x", &["d.html"], &[]),
            (star, "genindex", &["one.html"], &[]),
            (
                &[("**", &["s.html"]), ("*", &["l.html"])],
                "sub/x",
                &["s.html"],
                &[],
            ),
            (
                &[("**", &["s.html"]), ("index", &["l.html"])],
                "index",
                &["l.html"],
                &[],
            ),
            (
                &[("index", &["l.html"]), ("**", &["s.html"])],
                "index",
                &["l.html"],
                &[],
            ),
            (
                &[
                    ("**", &["s.html"]),
                    ("*", &["l.html"]),
                    ("ind*", &["r.html"]),
                ],
                "index",
                &["s.html"],
                &[("**", "*"), ("**", "ind*")],
            ),
            (
                &[
                    ("**", &["s.html"]),
                    ("index", &["l.html"]),
                    ("i*", &["r.html"]),
                ],
                "index",
                &["l.html"],
                &[],
            ),
            (brackets, "a", &[], &[("?", "[ab]")]),
            (brackets, "sub/x", &[], &[]),
            (&[("nomatch", &["l.html"])], "a", &["d.html"], &[]),
        ];
        for (patterns, page, list, records) in rows {
            let html_sidebars: Vec<(String, Vec<String>)> = patterns
                .iter()
                .map(|(pattern, names)| (pattern.to_string(), strings(names)))
                .collect();
            let records: Vec<String> = records
                .iter()
                .map(|(one, other)| {
                    format!(
                        "page {page} matches two patterns in html_sidebars: '{one}' and '{other}'"
                    )
                })
                .collect();
            assert_eq!(
                sidebars(&default, &html_sidebars, page),
                (strings(list), records),
                "{patterns:?} {page}"
            );
        }
    }

    /// A translation that wrote nothing.
    fn no_output() -> Output {
        Output {
            body: String::new(),
            metatags: String::new(),
            has_maths: false,
        }
    }

    /// The page's own context: a document's, or the empty one of an index.
    fn addctx(build: &ProjectBuild, pagename: &str) -> Context {
        let cx = build.cx(pagename);
        if cx.source.is_none() {
            return Context::new();
        }
        let mut sink = DiagnosticSink::default();
        let addctx = document_context(&cx, &build.write(pagename), &no_output(), &mut sink);
        assert_eq!(sink.into_ordered(), []);
        addctx.unwrap()
    }

    /// The whole context of a page.
    fn context(build: &ProjectBuild, pagename: &str) -> Context {
        let cx = build.cx(pagename);
        let shared = Arc::new(PageShared::new(&cx));
        let mut sink = DiagnosticSink::default();
        page_context(&cx, &shared, &addctx(build, pagename), &mut sink).unwrap()
    }

    /// What a template expression prints on a page.
    fn printed(build: &ProjectBuild, context: &Context, expression: &str) -> String {
        let source = format!("{{{{ {expression} }}}}");
        let templates = &build.step.build().templates;
        let rendered = templates.render_string(&source, context.to_value());
        rendered
            .unwrap_or_else(|error| panic!("{expression}: {}", error.message()))
            .text
    }

    /// The text of a page and the records of its render.
    fn page(build: &ProjectBuild, pagename: &str) -> (String, Vec<Diagnostic>) {
        let mut sink = DiagnosticSink::default();
        let addctx = addctx(build, pagename);
        let text = page_text(&build.cx(pagename), "page.html", &addctx, &mut sink);
        (text.unwrap(), sink.into_ordered())
    }

    #[track_caller]
    fn assert_line(text: &str, line: &str) {
        assert!(text.lines().any(|known| known == line), "{line}\n{text}");
    }

    const DOC: &str = "Doc\n===\n";

    // oracle: `S5b/plan5b2/probes/p03_page_context.out`, B1.
    #[test]
    fn a_page_below_a_subdirectory_has_relative_uris() {
        let build = project_build(
            "project = 'P'\nhtml_baseurl = 'https://docs.example.org/base'\n\
             html_logo = 'logo.png'\nhtml_favicon = 'fav.ico'\n",
            &[("logo.png", b"l"), ("fav.ico", b"f")],
            &[
                (
                    "index",
                    "Index\n=====\n\n.. toctree::\n\n   guide/install\n   a/b/c\n   sp ace\n",
                ),
                ("guide/install", DOC),
                ("a/b/c", DOC),
                ("sp ace", DOC),
            ],
        );
        for (pagename, rows) in [
            (
                "guide/install",
                &[
                    ("content_root", "../"),
                    (
                        "pageurl",
                        "https://docs.example.org/base/guide/install.html",
                    ),
                    ("logo_url", "../_static/logo.png"),
                    ("favicon_url", "../_static/fav.ico"),
                    ("pathto('genindex')", "../genindex.html"),
                    ("pathto('index')", "../index.html"),
                    ("pathto('guide/install')", "#"),
                    ("pathto('_static/x.css', 1)", "../_static/x.css"),
                    (
                        "pathto('https://e.org/x.css', resource=true)",
                        "https://e.org/x.css",
                    ),
                    ("pathto('sp ace')", "../sp%20ace.html"),
                    ("sourcename", "guide/install.rst.txt"),
                    ("page_source_suffix", ".rst"),
                    (
                        "css_tag(css_files[0])",
                        "<link rel=\"stylesheet\" type=\"text/css\" \
                         href=\"../_static/pygments.css?v=5ecbeea2\" />",
                    ),
                    (
                        "js_tag('_static/x.js')",
                        "<script src=\"../_static/x.js\"></script>",
                    ),
                    ("hasdoc('guide/install')", "True"),
                    ("hasdoc('genindex')", "True"),
                    ("hasdoc('search')", "True"),
                    ("hasdoc('py-modindex')", "False"),
                    ("hasdoc('nosuch')", "False"),
                ][..],
            ),
            (
                "a/b/c",
                &[
                    ("content_root", "../../"),
                    ("pathto('genindex')", "../../genindex.html"),
                    ("logo_url", "../../_static/logo.png"),
                    ("pageurl", "https://docs.example.org/base/a/b/c.html"),
                ],
            ),
            (
                "sp ace",
                &[
                    ("content_root", "./"),
                    ("pageurl", "https://docs.example.org/base/sp%20ace.html"),
                    ("pathto('sp ace')", "#"),
                ],
            ),
            (
                "genindex",
                &[
                    ("pathto('genindex')", "#"),
                    ("pathto('index')", "index.html"),
                    ("logo_url", "_static/logo.png"),
                ],
            ),
        ] {
            let context = context(&build, pagename);
            for (expression, expected) in rows {
                let actual = printed(&build, &context, expression);
                assert_eq!(actual, *expected, "{pagename}: {expression}");
            }
        }

        let (text, records) = page(&build, "guide/install");
        assert_eq!(records, []);
        for line in [
            "<html lang=\"en\" data-content_root=\"../\">",
            "    <link rel=\"canonical\" \
             href=\"https://docs.example.org/base/guide/install.html\" />",
            "    <link rel=\"icon\" href=\"../_static/fav.ico\"/>",
            "              <img class=\"logo\" src=\"../_static/logo.png\" alt=\"Logo of P\"/>",
            "      <a href=\"../_sources/guide/install.rst.txt\"",
        ] {
            assert_line(&text, line);
        }
        // A resource is not quoted.
        let (text, _) = page(&build, "sp ace");
        assert_line(&text, "      <a href=\"_sources/sp ace.rst.txt\"");
    }

    // oracle: `S5b/plan5b2/probes/p03_page_context.out`, B2.
    #[test]
    fn pageurl_joins_as_posixpath() {
        for (base, pageurl, href) in [
            (
                "https://docs.example.org/base/",
                "https://docs.example.org/base/guide/install.html",
                "https://docs.example.org/base/guide/install.html",
            ),
            (
                "docs/base",
                "docs/base/guide/install.html",
                "docs/base/guide/install.html",
            ),
            (
                "https://e.org/a b/?x=1&y=\"2\"<",
                "https://e.org/a b/?x=1&y=\"2\"</guide/install.html",
                "https://e.org/a b/?x=1&amp;y=&#34;2&#34;&lt;/guide/install.html",
            ),
        ] {
            let conf_py = format!("html_baseurl = '{base}'\n");
            let build = project_build(&conf_py, &[], &[("index", DOC), ("guide/install", DOC)]);
            let context = context(&build, "guide/install");
            assert_eq!(context.get("pageurl"), Some(&pageurl.into()));
            let (text, _) = page(&build, "guide/install");
            assert_line(
                &text,
                &format!("    <link rel=\"canonical\" href=\"{href}\" />"),
            );
        }
        let build = project_build("", &[], &[("index", DOC)]);
        assert!(context(&build, "index").get("pageurl").unwrap().is_none());
        let (text, _) = page(&build, "index");
        assert!(!text.contains("rel=\"canonical\""), "{text}");
    }

    // oracle: `S5b/plan5b2/probes/p03_page_context.out`, I1 to I3.
    #[test]
    fn hooks_follow_sphinx() {
        let shown = |conf_py: &str| {
            let build = project_build(conf_py, &[], &[("index", DOC)]);
            let context = context(&build, "index");
            assert_eq!(context.get("alabaster_version"), Some(&"1.0.0".into()));
            let info = printed(&build, &context, "alabaster_version_info");
            assert_eq!(info, "(1, 0, 0)", "{conf_py}");
            printed(&build, &context, "show_sphinx")
        };
        for (value, expected) in [
            ("'false'", "False"),
            ("'False'", "False"),
            ("'true'", "True"),
            ("'TRUE'", "True"),
            ("'no'", "False"),
            ("False", "False"),
            ("True", "True"),
            ("0", "False"),
            ("1", "True"),
            ("None", "False"),
            ("''", "False"),
        ] {
            let option = format!("html_theme_options = {{'show_powered_by': {value}}}\n");
            assert_eq!(shown(&option), expected, "{value}");
        }
        assert_eq!(shown(""), "True");
        assert_eq!(shown("html_show_sphinx = False\n"), "False");
        assert_eq!(
            shown("html_theme = 'basic'\nhtml_theme_options = {'show_powered_by': 'false'}\n"),
            "False"
        );

        let build = project_build("html_use_index = False\n", &[], &[("index", DOC)]);
        let context = context(&build, "index");
        assert_eq!(printed(&build, &context, "hasdoc('genindex')"), "False");
    }

    /// `'://' in value` and `'_static/' + value` of the hook, for each type a
    /// `conf.py` can give.
    //
    // oracle: `S5b/t16c/probe_context_crashes.out`.
    #[test]
    fn a_logo_that_is_no_str_crashes_as_in_sphinx() {
        let crash = |html_context: &str, pagename: &str| {
            let conf_py = format!("html_context = {{{html_context}}}\n");
            let build = project_build(&conf_py, &[], &[("index", DOC)]);
            let mut sink = DiagnosticSink::default();
            let cx = build.cx(pagename);
            crashed(page_text(&cx, "page.html", &Context::new(), &mut sink))
        };
        for (value, cause) in [
            ("5", "argument of type 'int' is not iterable"),
            ("5.0", "argument of type 'float' is not iterable"),
            ("True", "argument of type 'bool' is not iterable"),
            (
                "1180591620717411303424",
                "argument of type 'int' is not iterable",
            ),
            ("['a']", "can only concatenate str (not \"list\") to str"),
            ("('a',)", "can only concatenate str (not \"tuple\") to str"),
            ("{'a': 1}", "can only concatenate str (not \"dict\") to str"),
        ] {
            for key in ["logo_url", "favicon_url"] {
                let crash = crash(&format!("'{key}': {value}"), "index");
                assert_eq!(
                    crash.report(),
                    format!(
                        "\nExtension error (sphinx.builders.html)!\n\n    \
                         sphinx.errors.ExtensionError: Handler <function setup_resource_paths at \
                         0x...> for event 'html-page-context' threw an exception (exception: \
                         {cause})\n\n<SRCDIR>/index.rst: Sphinx 9.1.0 crashes on this input; \
                         sphinx-ultra stops the build as it does.\n"
                    ),
                    "{key} {value}"
                );
            }
        }
        // The favicon is first, and an index has no place in a document.
        let crash = crash("'logo_url': 5, 'favicon_url': ['a']", "genindex");
        assert!(crash.message.contains("\"list\""), "{}", crash.message);
        assert_eq!(crash.rendered_location, None);

        for value in ["['://']", "('://',)", "{'://': 1}", "0", "[]", "{}", "None"] {
            let conf_py = format!("html_context = {{'logo_url': {value}}}\n");
            let build = project_build(&conf_py, &[], &[("index", DOC)]);
            let context = context(&build, "index");
            assert_eq!(printed(&build, &context, "logo_url"), value);
        }
    }

    /// `self.globalcontext['rellinks'][:]` of a document's page.
    //
    // oracle: `S5b/t16c/probe_context_crashes.out`.
    #[test]
    fn rellinks_that_cannot_be_sliced_crash_as_in_sphinx() {
        let document_context = |value: &str| {
            let conf_py = format!("html_context = {{'rellinks': {value}}}\n");
            let build = project_build(&conf_py, &[], &[("index", DOC)]);
            let mut sink = DiagnosticSink::default();
            let (cx, write) = (build.cx("index"), build.write("index"));
            let addctx = document_context(&cx, &write, &no_output(), &mut sink)?;
            Ok(printed(&build, &addctx, "rellinks"))
        };
        for (value, exception, message) in [
            ("5", "TypeError", "'int' object is not subscriptable"),
            ("5.0", "TypeError", "'float' object is not subscriptable"),
            ("True", "TypeError", "'bool' object is not subscriptable"),
            (
                "None",
                "TypeError",
                "'NoneType' object is not subscriptable",
            ),
            ("{}", "KeyError", "slice(None, None, None)"),
            ("{'a': 1}", "KeyError", "slice(None, None, None)"),
        ] {
            let crash = crashed(document_context(value));
            assert_eq!(
                crash.report(),
                format!(
                    "\n\n    {exception}: {message}\n\n<SRCDIR>/index.rst: Sphinx 9.1.0 crashes \
                     on this input; sphinx-ultra stops the build as it does.\n"
                ),
                "{value}"
            );
        }
        for value in ["[]", "['x']"] {
            assert_eq!(document_context(value).unwrap(), value);
        }
        // These build. The list they become is this crate's: Sphinx keeps the
        // type, and prints `ab` and `('a',)` (5b-T28).
        for value in ["'ab'", "('a',)"] {
            document_context(value).unwrap();
        }
    }

    // oracle: `S5b/plan5b2/probes/p03_page_context.out`, J1.
    #[test]
    fn page_keys_beat_html_context() {
        let build = project_build(
            "html_context = {'pagename': 'ctx', 'title': 'ctx-title', 'content_root': 'ctx-root', \
             'alabaster_version': 'ctx', 'sidebars': ['ctx.html'], 'encoding': 'ctx-enc', \
             'pageurl': 'ctx-url', 'toc': 'ctx-toc', 'meta': 'ctx-meta', \
             'sourcename': 'ctx-src', 'show_sphinx': 'ctx-show', 'logo_url': 'ctx-logo.png', \
             'parents': 'ctx-parents'}\n",
            &[],
            &[("index", "Doc Title\n=========\n")],
        );
        for (pagename, rows) in [
            (
                "index",
                &[
                    ("pagename", "index"),
                    ("title", "Doc Title"),
                    ("content_root", "./"),
                    ("alabaster_version", "1.0.0"),
                    (
                        "sidebars",
                        "['about.html', 'searchfield.html', 'navigation.html', 'relations.html', \
                         'donate.html']",
                    ),
                    ("encoding", "utf-8"),
                    ("pageurl", "None"),
                    ("meta", "None"),
                    ("sourcename", "index.rst.txt"),
                    ("parents", "[]"),
                    ("show_sphinx", "ctx-show"),
                    ("logo_url", "_static/ctx-logo.png"),
                ][..],
            ),
            (
                "genindex",
                &[
                    ("pagename", "genindex"),
                    ("title", "ctx-title"),
                    ("toc", "ctx-toc"),
                    ("meta", "ctx-meta"),
                    ("sourcename", "ctx-src"),
                    ("parents", "ctx-parents"),
                ],
            ),
        ] {
            let context = context(&build, pagename);
            for (key, expected) in rows {
                let actual = printed(&build, &context, key);
                assert_eq!(actual, *expected, "{pagename}: {key}");
            }
        }

        let mut sink = DiagnosticSink::default();
        let cx = build.cx("genindex");
        render_page(&cx, "page.html", &Context::new(), &mut sink).unwrap();
        assert!(build.outdir().join("genindex.html").is_file());
        let sources = std::fs::read_dir(build.outdir().join("_sources")).unwrap();
        assert_eq!(sources.count(), 0);
    }

    #[test]
    fn calls_outside_the_model_end_the_render() {
        let build = project_build("", &[], &[("index", DOC)]);
        let context = context(&build, "index");
        let templates = &build.step.build().templates;
        for (function, arguments) in [
            ("pathto", ""),
            ("pathto", "5"),
            ("pathto", "'a', 1, 'b'"),
            ("pathto", "'a', 1, resource=1"),
            ("pathto", "'a', baseuri='b'"),
            ("hasdoc", ""),
            ("hasdoc", "5"),
            ("hasdoc", "'a', 'b'"),
            ("hasdoc", "'a', name='a'"),
            ("toctree", "'a'"),
            ("css_tag", ""),
            ("css_tag", "'a.css'"),
            ("css_tag", "script_files[0]"),
            ("js_tag", "5"),
            ("js_tag", "css_files[0]"),
        ] {
            let source = format!("{{{{ {function}({arguments}) }}}}");
            let error = templates.render_string(&source, context.to_value());
            let message = error.unwrap_err().message();
            let expected =
                format!("{function}() called with arguments sphinx-ultra does not model");
            assert!(message.ends_with(&expected), "{source}: {message}");
        }
    }

    /// The records of the template and of the functions it calls stand in
    /// the order of the calls, also when the render fails.
    #[test]
    fn records_of_a_render_keep_their_order() {
        let warnings = "{{ warning('a') }}{{ note() }}{{ note() }}{{ warning('b') }}{{ note() }}";
        let build = project_build(
            "templates_path = ['_t']\n",
            &[
                ("_t/whole.html", warnings.as_bytes()),
                (
                    "_t/failed.html",
                    format!("{warnings}{{{{ fail() }}}}").as_bytes(),
                ),
            ],
            &[("index", DOC)],
        );
        let cx = build.cx("index");
        for (template, raised) in [
            ("whole.html", None),
            (
                "failed.html",
                Some("An error happened in rendering the page index.\n    Reason: ValueError('x')"),
            ),
        ] {
            let shared = Arc::new(PageShared::new(&cx));
            let mut context = context(&build, "index");
            let page = Arc::clone(&shared);
            let note = move || {
                page.record(Diagnostic {
                    location: Location::None,
                    severity: Severity::Warning,
                    message: "note".to_string(),
                    category: Category::None,
                });
                ""
            };
            context.set("note", Value::from_function(note));
            let page = Arc::clone(&shared);
            let fail = move || -> Result<String, minijinja::Error> {
                let error = page.raise("ValueError('x')".to_string());
                page.raise("ValueError('later')".to_string());
                Err(error)
            };
            context.set("fail", Value::from_function(fail));

            let mut sink = DiagnosticSink::default();
            let text = render_context(&cx, &shared, template, &context, &mut sink, &notice);
            let records = sink.into_ordered();
            let messages: Vec<&str> = records.iter().map(|r| r.message.as_str()).collect();
            let warning = |text: &str| format!("in rendering index.html: {text}");
            let (a, b) = (warning("a"), warning("b"));
            assert_eq!(messages, [&a, "note", "note", &b, "note"], "{template}");
            let crash = raised.map(|_| crashed(text).message);
            assert_eq!(crash.as_deref(), raised, "{template}");
        }
    }

    #[test]
    fn document_page_contexts_match_captured() {
        assert_eq!(EXCEPTED.len(), 5);
        let mut pages = 0;
        let mut mismatches = Vec::new();
        let mut records = Vec::new();
        for case in &capture().cases {
            let build = case_build(case);
            for page in &case.pages {
                if !is_document(case, page) {
                    continue;
                }
                pages += 1;
                let cx = build.cx(&page.pagename);
                let mut sink = DiagnosticSink::default();
                let addctx = captured_document_context(&build, page, &mut sink);
                let shared = Arc::new(PageShared::new(&cx));
                let context = page_context(&cx, &shared, &addctx, &mut sink).unwrap();
                let logged = sink.into_ordered().into_iter();
                records.extend(logged.map(|record| (case.case.as_str(), record.message)));
                if has_the_captured_date(&case.case) {
                    let found = page_context_mismatches(&build, page, &context).into_iter();
                    let page = &page.pagename;
                    mismatches.extend(found.map(|found| format!("{} {page}: {found}", case.case)));
                }
            }
        }
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
        assert_eq!(pages, 37);
        let message = "page notes/extra matches two patterns in html_sidebars: '**' and 'notes/*'";
        assert_eq!(
            records,
            [(
                "core/html_projects/html_user_templates",
                message.to_string()
            )]
        );
    }

    /// [`document_context`] over the captured translation of the page.
    fn captured_document_context(
        build: &CaseBuild,
        page: &CapturedPage,
        sink: &mut DiagnosticSink,
    ) -> Context {
        let text = |key: &str| captured(page, key).as_str().unwrap().to_string();
        let output = Output {
            body: text("body"),
            metatags: text("metatags"),
            has_maths: captured(page, "has_maths_elements").as_bool().unwrap(),
        };
        let cx = build.cx(&page.pagename);
        document_context(&cx, &build.write(&page.pagename), &output, sink).unwrap()
    }

    #[test]
    fn document_pages_render_from_computed_contexts() {
        let (mut pages, mut calls) = (0, 0);
        let mut differences = Vec::new();
        for case in &capture().cases {
            let build = case_build(case);
            for page in &case.pages {
                if !is_document(case, page) {
                    continue;
                }
                pages += 1;
                calls += page.calls.len();
                let mut sink = DiagnosticSink::default();
                let addctx = captured_document_context(&build, page, &mut sink);
                let text = replayed(&build, page, &build.cx(&page.pagename), &addctx);
                if !has_the_captured_date(&case.case) {
                    continue;
                }
                if let Some(difference) = difference(text, &expected_page(case, page)) {
                    differences.push(format!("{} {}: {difference}", case.case, page.outfile));
                }
            }
        }
        assert!(differences.is_empty(), "{}", differences.join("\n"));
        assert_eq!((pages, calls), (37, 768));
    }

    #[test]
    fn core_only_pages_render_with_nothing_substituted() {
        for case in [
            "core/docutils_snippets/docutils-0001",
            "core/sphinx_read_snippets/sphinx_read-0781",
            "core/sphinx_read_snippets/sphinx_read-0782",
            "core/sphinx_read_snippets/sphinx_read-0784",
            "core/sphinx_read_snippets/sphinx_read-0785",
            "core/sphinx_read_snippets/sphinx_read-0788",
            "core/sphinx_read_snippets/sphinx_read-0790",
        ] {
            let (config, srcdir) = captured_case_config(case);
            let file = srcdir.join("index.rst");
            let rst = std::fs::read_to_string(&file).unwrap();
            let (read, resolved) =
                resolved_document(&rst, &file.display().to_string(), "index", &config).unwrap();

            let out = tempfile::tempdir().unwrap();
            let dirs = BuildDirs {
                confdir: srcdir.clone(),
                srcdir: srcdir.clone(),
                outdir: out.path().to_path_buf(),
            };
            let (step, copied, _) = prepared_with(&config, dirs, &resolved.env, &clock());
            copied.unwrap();
            let mut paths = DocPaths::new(&srcdir, ".rst");
            paths.note("index", &file, &resolved.doctree.sources);

            let write = WriteCx {
                config: &step.build().writer,
                docname: "index",
                doctree: &resolved.doctree,
                source_path: &read.source_path,
                srcdir: &read.source_dir,
                env: &resolved.env,
                uris: UriPolicy::new(BuilderKind::Html),
                imgpath: "_images",
                dlpath: "_downloads",
            };
            let cx = PageCx {
                build: step.shared(),
                paths: &Arc::new(paths),
                pagename: "index",
                source: Some(&file),
            };
            let mut sink = DiagnosticSink::default();
            let output = translate(&write, &mut sink).unwrap();
            let addctx = document_context(&cx, &write, &output, &mut sink).unwrap();
            let text = page_text(&cx, "page.html", &addctx, &mut sink);
            let text = text.map_err(|error| format!("{error:?}"));
            let expected = String::from_utf8(reference_file(case, "index.html")).unwrap();
            assert_eq!(difference(text, &expected), None, "{case}");
            assert_eq!(sink.into_ordered(), [], "{case}");
        }
    }

    /// `index`, with a toctree of `b`; the orphan `a`; `b`.
    const DOCUMENTS: [(&str, &str); 3] = [
        ("index", "Index\n=====\n\n.. toctree::\n\n   b\n"),
        ("a", ":orphan:\n\nA\n=\n"),
        ("b", "B\n=\n"),
    ];

    /// The render of a page of [`DOCUMENTS`] and its records.
    fn rendered(
        build: &ProjectBuild,
        pagename: &str,
        template: &str,
    ) -> (Result<String, HtmlError>, Vec<Diagnostic>) {
        let mut sink = DiagnosticSink::default();
        let addctx = addctx(build, pagename);
        let text = page_text(&build.cx(pagename), template, &addctx, &mut sink);
        (text, sink.into_ordered())
    }

    // oracle: `S5b/plan5b2/probes/p03_tag_errors.out`.
    #[test]
    fn a_tag_failure_is_sphinx_theme_error() {
        const DIRECTORY: &str = "IsADirectoryError(21, 'Is a directory')";
        let query = |name: &str| {
            format!(
                "ThemeError(\"Local asset file paths must not contain query strings: \
                 '_static/{name}'\")"
            )
        };
        for (conf_py, reason) in [
            ("html_css_files = ['']\n", DIRECTORY.to_string()),
            ("html_style = ''\n", DIRECTORY.to_string()),
            ("html_css_files = ['a?b.css']\n", query("a?b.css")),
            ("html_js_files = ['a?b.js']\n", query("a?b.js")),
        ] {
            let build = project_build(conf_py, &[], &DOCUMENTS);
            let crash = crashed(rendered(&build, "a", "page.html").0);
            assert_eq!(crash.exception, "sphinx.errors.ThemeError");
            assert_eq!(crash.category, Some("Theme error"));
            assert!(!crash.deliberate);
            let message =
                format!("An error happened in rendering the page a.\n    Reason: {reason}");
            assert_eq!(crash.message, message, "{conf_py}");
            assert_eq!(crash.rendered_location.as_deref(), Some("<SRCDIR>/a.rst"));
            assert_eq!(
                crash.report(),
                format!(
                    "\nTheme error!\n\n    sphinx.errors.ThemeError: {message}\n\n\
                     <SRCDIR>/a.rst: Sphinx 9.1.0 crashes on this input; sphinx-ultra stops the \
                     build as it does.\n"
                )
            );

            let crash = crashed(rendered(&build, "genindex", "genindex.html").0);
            assert_eq!(crash.rendered_location, None);
            let page = "rendering the page genindex.\n";
            assert!(crash.message.contains(page), "{}", crash.message);
        }

        let build = project_build("html_js_files = ['']\n", &[], &DOCUMENTS);
        let (text, _) = page(&build, "a");
        assert!(text.contains("<script></script>"), "{text}");
    }

    // Sphinx: `S5b/plan5b2/probes/fallback_missing_templates.out`, 12.
    #[test]
    fn a_missing_sidebar_is_this_crate_s_error() {
        let conf_py = "html_sidebars = {'b': ['nosuch.html']}\n";
        let build = project_build(conf_py, &[], &DOCUMENTS);
        page(&build, "a");
        let (texts, notice) = noticed();
        let text = page_text_with(
            &build.cx("b"),
            "page.html",
            &addctx(&build, "b"),
            &mut DiagnosticSink::default(),
            &notice,
        );
        let error = config_error(text);
        assert!(
            error.starts_with("sphinx-ultra cannot render template "),
            "{error}"
        );
        for part in ["missing template", "nosuch.html", " for the page 'b'"] {
            assert!(error.contains(part), "{error}");
        }
        let end = "; Sphinx 9.1.0 fails on this template too";
        assert!(error.ends_with(end), "{error}");
        assert_eq!(*texts.borrow(), [""; 0]);
    }

    /// A project whose `layout.html` is alabaster's with `footer` as the
    /// block of that name.
    fn with_footer(conf_py: &str, footer: &str) -> ProjectBuild {
        let layout =
            format!("{{% extends \"!layout.html\" %}}{{% block footer %}}{footer}{{% endblock %}}");
        project_build(
            &format!("project = 'P'\ntemplates_path = ['_templates']\n{conf_py}"),
            &[("_templates/layout.html", layout.as_bytes())],
            &DOCUMENTS,
        )
    }

    #[test]
    fn template_failures_name_the_page_by_class() {
        let error = |footer: &str| {
            let build = with_footer("", footer);
            config_error(rendered(&build, "a", "page.html").0)
        };
        assert_eq!(
            error("{{ 1.5|round }}"),
            "sphinx-ultra cannot render template 'layout.html' (line 1): round or pprint filter: \
             round for the page 'a'"
        );
        let layer_only = error("{{ project.startswith('P') }}");
        let construct = "Python method or operator";
        assert!(layer_only.contains(construct), "{layer_only}");
        assert!(layer_only.ends_with(" for the page 'a'"), "{layer_only}");
        let shared = error("{{ x");
        assert!(shared.contains("template syntax"), "{shared}");
        let end = " for the page 'a'; Sphinx 9.1.0 fails on this template too";
        assert!(shared.ends_with(end), "{shared}");
    }

    #[test]
    fn a_failed_render_keeps_its_records() {
        let build = with_footer("", "{{ warning(\"seen\") }}{{ 1|nope }}");
        let (text, records) = rendered(&build, "a", "page.html");
        config_error(text);
        let messages: Vec<&str> = records.iter().map(|r| r.message.as_str()).collect();
        assert_eq!(messages, ["in rendering a.html: seen"]);
    }

    /// A `notice` that keeps the texts it is given, and the texts.
    fn noticed() -> (Rc<RefCell<Vec<String>>>, impl Fn(&str)) {
        let texts = Rc::<RefCell<Vec<String>>>::default();
        let kept = Rc::clone(&texts);
        (texts, move |text: &str| {
            kept.borrow_mut().push(text.to_string());
        })
    }

    #[test]
    fn sidebars_of_another_theme_are_left_out() {
        const FURO: &str = "{'**': ['sidebar/brand.html', 'sidebar/search.html', \
                            'searchbox.html', 'sidebar/navigation.html']}";
        let build = |theme: &str, html_sidebars: &str| {
            let conf_py = format!("html_theme = '{theme}'\nhtml_sidebars = {html_sidebars}\n");
            project_build(&conf_py, &[], &DOCUMENTS)
        };
        let left_out = |name: &str, theme: &str| {
            format!(
                "html_sidebars names the template '{name}', which sphinx-ultra does not have: \
                 html_theme '{theme}' is not built in and the build uses alabaster; the sidebar \
                 is left out"
            )
        };
        for (theme, html_sidebars, sidebars, names) in [
            (
                "furo",
                FURO,
                "['searchbox.html']",
                &[
                    "sidebar/brand.html",
                    "sidebar/search.html",
                    "sidebar/navigation.html",
                ][..],
            ),
            (
                "sphinx_rtd_theme",
                "{'**': ['globaltoc.html', 'versions.html']}",
                "['globaltoc.html']",
                &["versions.html"],
            ),
            (
                "furo",
                "{'**': ['sidebar/brand.html']}",
                "[]",
                &["sidebar/brand.html"],
            ),
        ] {
            let build = build(theme, html_sidebars);
            assert_eq!(build.step.build().unbuilt_theme.as_deref(), Some(theme));
            let mut sink = DiagnosticSink::default();
            let (texts, notice) = noticed();
            let (cx, a) = (build.cx("a"), addctx(&build, "a"));
            let text = page_text_with(&cx, "page.html", &a, &mut sink, &notice).unwrap();
            let expected: Vec<_> = names.iter().map(|name| left_out(name, theme)).collect();
            assert_eq!(*texts.borrow(), expected);
            assert_eq!(
                text.contains("<div class=\"sphinxsidebar\""),
                sidebars != "[]",
                "{text}"
            );
            let context = context(&build, "a");
            assert_eq!(printed(&build, &context, "sidebars"), sidebars);

            // Once per name per build.
            texts.borrow_mut().clear();
            let source = build.dir.path().join("conf.py");
            let cx = PageCx {
                source: Some(&source),
                ..build.cx("b")
            };
            let b = addctx(&build, "b");
            render_page_with(&cx, "page.html", &b, &mut sink, &notice).unwrap();
            assert_eq!(*texts.borrow(), [""; 0]);
            assert_eq!(sink.into_ordered(), []);
        }

        let build = build("alabaster", FURO);
        assert_eq!(build.step.build().unbuilt_theme, None);
        let mut sink = DiagnosticSink::default();
        let (texts, notice) = noticed();
        let (cx, a) = (build.cx("a"), addctx(&build, "a"));
        let error = config_error(page_text_with(&cx, "page.html", &a, &mut sink, &notice));
        assert!(error.contains("sidebar/brand.html"), "{error}");
        assert_eq!(*texts.borrow(), [""; 0]);
    }

    #[test]
    fn a_project_template_of_another_theme_ends_the_build() {
        let build = project_build(
            "html_theme = 'furo'\ntemplates_path = ['_templates']\n",
            &[("_templates/page.html", b"{% extends \"furo/page.html\" %}")],
            &DOCUMENTS,
        );
        let error = config_error(rendered(&build, "a", "page.html").0);
        for part in ["missing template", "furo/page.html"] {
            assert!(error.contains(part), "{error}");
        }
        let end = " for the page 'a'; html_theme 'furo' is not built into sphinx-ultra, which \
                   renders the project with alabaster and has no template of that theme";
        assert!(error.ends_with(end), "{error}");
    }

    #[test]
    fn a_project_layout_renders_under_the_fallback() {
        let build = with_footer(
            "html_theme = 'furo'\nhtml_theme_options = {'light_css_variables': {'x': 1}}\n",
            "[{{ theme_light_css_variables }}][{{ theme_navigation_depth|default('d') }}]",
        );
        let (text, _) = page(&build, "a");
        assert!(text.contains("[][d]"), "{text}");
        assert!(text.contains("<h1 class=\"logo\">"), "{text}");
    }

    /// The crash a page ends with.
    #[track_caller]
    fn crashed<T: std::fmt::Debug>(result: Result<T, HtmlError>) -> SphinxCrash {
        match result {
            Err(HtmlError::Crash(crash)) => crash,
            other => panic!("{other:?}"),
        }
    }

    /// The text of an error of this crate's own.
    #[track_caller]
    fn config_error<T: std::fmt::Debug>(result: Result<T, HtmlError>) -> String {
        match result {
            Err(HtmlError::Config(ConfigError(message))) => message,
            other => panic!("{other:?}"),
        }
    }

    /// Renders the document `docname`, whose source is the file `source`,
    /// and writes it.
    fn write_document(
        build: &ProjectBuild,
        docname: &str,
        source: &Path,
    ) -> (Result<(), HtmlError>, Vec<Diagnostic>) {
        let cx = PageCx {
            source: Some(source),
            ..build.cx(docname)
        };
        let mut sink = DiagnosticSink::default();
        let result = render_page(&cx, "page.html", &addctx(build, docname), &mut sink);
        (result, sink.into_ordered())
    }

    // oracle: `S5b/plan5b2/probes/p03_encoding.out` and
    // `S5b/plan5b2/probes/p03_page_context.out`, E1.
    #[test]
    fn render_page_writes_the_page_and_its_source() {
        let bytes = "\u{feff}T\u{ef}tle\r\n=====\r\n".as_bytes();
        let documents = [("index", DOC), ("sub/page", "T\u{ef}tle\n=====\n")];
        for (conf_py, charset, copied) in [
            ("", "utf-8", true),
            ("html_copy_source = False\n", "utf-8", false),
            ("html_output_encoding = 'UTF-8'\n", "UTF-8", true),
            ("html_output_encoding = 'latin-1'\n", "utf-8", true),
        ] {
            let build = project_build(conf_py, &[("sub/page.rst", bytes)], &documents);
            let source = build.dir.path().join("sub").join("page.rst");
            let (result, records) = write_document(&build, "sub/page", &source);
            result.unwrap();
            assert_eq!(records, [], "{conf_py}");

            let page = std::fs::read(build.outdir().join("sub").join("page.html")).unwrap();
            let title = b"<title>T\xc3\xaftle &#8212;";
            assert!(page.windows(title.len()).any(|found| found == title));
            let page = String::from_utf8(page).unwrap();
            assert_line(&page, &format!("    <meta charset=\"{charset}\" />"));

            let sources = build.outdir().join("_sources");
            let copy = std::fs::read(sources.join("sub").join("page.rst.txt")).ok();
            assert_eq!(copy.as_deref(), copied.then_some(bytes), "{conf_py}");
            let entries = std::fs::read_dir(sources).unwrap().count();
            assert_eq!(entries, usize::from(copied), "{conf_py}");
        }
    }

    // oracle: `S5b/plan5b2/probes/p03_write_failures.out`; the two errors are
    // this crate's own.
    #[test]
    fn a_page_that_cannot_be_written_is_a_record() {
        let files: [(&str, &[u8]); 2] = [("a.rst", b"Doc\n===\n"), ("sub/x.rst", b"Doc\n===\n")];
        let documents = [("index", DOC), ("a", DOC), ("sub/x", DOC)];
        let build = || {
            let build = project_build("", &files, &documents);
            let out = build.outdir();
            (build, out)
        };
        let source = |build: &ProjectBuild, path: PathBuf| build.dir.path().join(path);

        let (project, out) = build();
        let page = out.join("a.html");
        std::fs::create_dir(&page).unwrap();
        let (result, records) = write_document(&project, "a", &source(&project, "a.rst".into()));
        result.unwrap();
        let [record] = &records[..] else {
            panic!("one record: {records:?}");
        };
        let expected = format!("error writing file {}: ", page.display());
        assert!(record.message.starts_with(&expected), "{}", record.message);
        assert_eq!(record.location, Location::None);
        assert_eq!(record.category, Category::None);
        // The build goes on: the source is copied.
        assert!(out.join("_sources").join("a.rst.txt").is_file());

        let (project, out) = build();
        std::fs::write(out.join("sub"), "").unwrap();
        let x = source(&project, Path::new("sub").join("x.rst"));
        let (result, records) = write_document(&project, "sub/x", &x);
        let expected = format!("sphinx-ultra cannot create {}: ", out.join("sub").display());
        let error = config_error(result);
        assert!(error.starts_with(&expected), "{error}");
        assert_eq!(records, []);

        let (project, out) = build();
        let copy = out.join("_sources").join("a.rst.txt");
        std::fs::create_dir(&copy).unwrap();
        let a = source(&project, "a.rst".into());
        let (result, records) = write_document(&project, "a", &a);
        let expected = format!(
            "sphinx-ultra cannot copy {} to {}: ",
            a.display(),
            copy.display()
        );
        let error = config_error(result);
        assert!(error.starts_with(&expected), "{error}");
        assert_eq!(records, []);
        assert!(out.join("a.html").is_file());

        // A source that is gone.
        let (project, _) = build();
        let gone = source(&project, "gone.rst".into());
        let (result, _) = write_document(&project, "a", &gone);
        let expected = format!("sphinx-ultra cannot copy {} to ", gone.display());
        let error = config_error(result);
        assert!(error.starts_with(&expected), "{error}");
    }
}
