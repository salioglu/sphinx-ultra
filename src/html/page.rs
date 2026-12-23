#![allow(dead_code)] // 5b-T17: HtmlWriteStep::finish renders the first page

//! One page of the output: `StandaloneHTMLBuilder.handle_page`
//! (`SP/sphinx/builders/html/__init__.py:1070-1257`).

use std::path::Path;
use std::sync::Arc;

use super::context::{page_context, Context, PageShared};
use super::static_files::{copy_output, output_path, warning, write_output};
use super::{notice, HtmlBuild, HtmlError};
use crate::diagnostics::DiagnosticSink;
use crate::env::DocPaths;
use crate::error::ConfigError;
use crate::matching::pattern_match;
use crate::utils::py_repr_str;

/// One render of a page.
pub(crate) struct PageCx<'a> {
    pub(crate) build: &'a Arc<HtmlBuild>,
    pub(crate) paths: &'a Arc<DocPaths>,
    pub(crate) pagename: &'a str,
    /// The source file of the document the page is of; `None` for an index.
    pub(crate) source: Option<&'a Path>,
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
    let own_error = |message: String| HtmlError::Config(ConfigError(message));
    let text = page_text(cx, template, addctx, sink)?;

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
pub(crate) fn page_text(
    cx: &PageCx<'_>,
    template: &str,
    addctx: &Context,
    sink: &mut DiagnosticSink,
) -> Result<String, HtmlError> {
    let shared = Arc::new(PageShared::new(cx));
    let context = page_context(cx, &shared, addctx, sink)?;
    render_context(cx, &shared, template, &context, sink)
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
        cx.build.notice_once(text, &notice);
    }
    text.map_err(HtmlError::from)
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
    use crate::env::DocPaths;
    use crate::html::assets::{JsFile, Priority};
    use crate::html::builder::{prepared_with, BuildDirs, HtmlWriteStep};
    use crate::html::context::{
        captured_case_config, mismatches_where, page_context, test_config, Context, PageShared,
    };
    use crate::html::jinja::capture::{self, CapturedCase, CapturedPage};
    use crate::html::jinja::globals::py_str_value;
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

    /// The entries of [`EXCEPTED`] for a page of a case.
    fn excepted(case: &CapturedCase, page: &CapturedPage) -> Vec<Entry> {
        let of_page = |pages: &Pages| match pages {
            Pages::Of(name, pagenames) => {
                case.case == *name && pagenames.contains(&page.pagename.as_str())
            }
            Pages::Documents => case.all_docs.contains(&page.pagename),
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
            let same_meta = match expected {
                _ if key != "meta" => false,
                Json::Null if !is_root => py_str_value(actual) == "{}",
                Json::Null => false,
                expected => *actual == decoded(expected),
            };
            !same_meta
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

        let text = render_context(cx, &shared, &page.template, &context, &mut sink);
        let text = text.map_err(|error| format!("{error:?}"))?;
        match next.load(Ordering::Relaxed) {
            made if made == page.calls.len() => Ok(text),
            made => Err(format!("{made} of {} calls", page.calls.len())),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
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

    /// Sphinx fails on every one of these values too, inside the hook.
    //
    // oracle: `S5b/t16b/probe_logo.out`.
    #[test]
    fn a_logo_that_is_no_str_ends_the_build() {
        for (conf_py, expected) in [
            (
                "html_context = {'logo_url': 5}\n",
                "html_context sets logo_url to 5: sphinx-ultra can only make a path of a str",
            ),
            (
                "html_context = {'favicon_url': ['a']}\n",
                "html_context sets favicon_url to ['a']: sphinx-ultra can only make a path of a \
                 str",
            ),
        ] {
            let build = project_build(conf_py, &[], &[("index", DOC)]);
            let mut sink = DiagnosticSink::default();
            let text = page_text(&build.cx("index"), "page.html", &Context::new(), &mut sink);
            assert_eq!(config_error(text), expected);
        }
        let build = project_build("html_context = {'logo_url': 0}\n", &[], &[("index", DOC)]);
        assert_eq!(context(&build, "index").get("logo_url"), Some(&0.into()));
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
            ("failed.html", Some("ValueError('x')")),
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
            let text = render_context(&cx, &shared, template, &context, &mut sink);
            let records = sink.into_ordered();
            let messages: Vec<&str> = records.iter().map(|r| r.message.as_str()).collect();
            let warning = |text: &str| format!("in rendering index.html: {text}");
            let (a, b) = (warning("a"), warning("b"));
            assert_eq!(messages, [&a, "note", "note", &b, "note"], "{template}");
            assert_eq!(text.is_err(), raised.is_some(), "{template}");
            assert_eq!(shared.take_raised().as_deref(), raised, "{template}");
        }
    }

    /// The captured builds have this date where the environment gives one:
    /// `prepare` takes it from there.
    fn has_the_captured_date(case: &str) -> bool {
        case != "core/html_projects/html_last_updated"
            || std::env::var("SOURCE_DATE_EPOCH").map_or(true, |epoch| epoch == "1700000000")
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
                if !case.all_docs.contains(&page.pagename) {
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
                if !case.all_docs.contains(&page.pagename) {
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
