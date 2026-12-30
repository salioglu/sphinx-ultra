//! The unit goldens of the translator: the translation of one source,
//! compared with the body of the page Sphinx 9.1.0 wrote for it in the HTML
//! oracle.

use std::path::{Path, PathBuf};

use super::escape::encode;
use super::media::{post_process_images, BuilderImages, PageImages};
use super::{render_partial, translate, Output, WriteCx, VIEWPORT_META};
use crate::builder::BuilderKind;
use crate::config::BuildConfig;
use crate::diagnostics::{Diagnostic, DiagnosticSink, Location};
use crate::doctree::{Doctree, Node};
use crate::env::BuildEnvironment;
use crate::html::config::{HtmlConfig, WriterConfig};
use crate::html::context::{captured_case_config, test_config};
use crate::html::jinja::capture;
use crate::html::uri::{relative_uri, UriPolicy};
use crate::py::PySigConfig;
use crate::read::{
    read_standalone, resolve_standalone_with, ReadSettings, ResolveSettings, StandaloneRead,
    StandaloneResolve,
};
use crate::rst::{ParseOptions, ReadConfig, SphinxCrash};

/// What the layout writes before the body.
pub(crate) const START: &str = "<div class=\"body\" role=\"main\">\n            \n  ";
/// What it writes after the body under `alabaster`.
pub(crate) const END_ALABASTER: &str = "\n\n          </div>";
/// The same under `basic`.
pub(crate) const END_BASIC: &str =
    "\n\n            <div class=\"clearer\"></div>\n          </div>";
/// The layout's own viewport line, which `metatags` follows.
const LAYOUT_VIEWPORT: &str =
    "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\" />";

/// The `conf.py` of the oracle's snippet cases.
pub(crate) const ORACLE_CONF: &str = "project = 'html-oracle'\nextensions = []\nmaster_doc = 'index'\nexclude_patterns = ['_build']\nsmartquotes = False\nkeep_warnings = False\n";

/// The text of a page between `start` and the end `end` finds in the rest.
fn cut(case: &str, page: &str, start: &str, end: impl Fn(&str) -> Option<usize>) -> String {
    let html = String::from_utf8(capture::reference_file(case, &format!("{page}.html"))).unwrap();
    let rest = html.split_once(start).map(|(_, rest)| rest);
    rest.and_then(|rest| Some(rest[..end(rest)?].to_string()))
        .unwrap_or_else(|| panic!("{page}.html of {case} does not have the layout's markers"))
}

/// The body of the reference page `page` of `case`, a key of
/// [`capture::reference_file`]. Panics for a page whose template has no
/// [`START`].
pub(crate) fn reference_body(case: &str, page: &str) -> String {
    cut(case, page, START, |rest| {
        rest.rfind(END_BASIC).or_else(|| rest.rfind(END_ALABASTER))
    })
}

/// The `metatags` of the same page.
pub(crate) fn reference_metatags(case: &str, page: &str) -> String {
    cut(case, page, LAYOUT_VIEWPORT, |rest| {
        rest.find("\n    <title>")
    })
}

#[derive(Debug)]
pub(crate) struct Translated {
    pub(crate) output: Output,
    /// What the image pass logged, then the translation; the read's and the
    /// resolve's records are not among them.
    pub(crate) records: Vec<Diagnostic>,
    /// `output.notices`, moved here.
    pub(crate) notices: Vec<String>,
}

/// The translation of the source `<page>.rst` of `case` under the case's
/// `conf.py`, the case's directory spelled `<SRCDIR>` in its records and its
/// body. Panics on a crash.
///
/// The document is read on its own, so what a page takes from the project's
/// other documents is not there. It is numbered as if it were the project's
/// root: under `numfig = True` the figure numbers are Sphinx's only for a
/// project of one document. A page that is not the root starts at 1 where
/// Sphinx continues the project's count, and an orphan page gets numbers
/// where Sphinx gives none.
pub(crate) fn translated(case: &str, page: &str) -> Translated {
    let (config, dir) = captured_case_config(case);
    let file = dir.join(format!("{page}.rst").split('/').collect::<PathBuf>());
    let rst = std::fs::read_to_string(&file).unwrap();
    let source_path = file.display().to_string();
    let translated = translate_document(&rst, &source_path, page, &config, &dir, None)
        .unwrap_or_else(|crash| panic!("{case}, {page}: {crash}"));
    spelled_below_srcdir(translated, &dir)
}

/// `translated` with the location of each record spelled by
/// [`below_srcdir`], and `dir` in the body, which the title of a system
/// message holds, as the reference pages spell it.
fn spelled_below_srcdir(mut translated: Translated, dir: &Path) -> Translated {
    let printed = encode(&dir.join("").display().to_string());
    let body = &mut translated.output.body;
    *body = body.replace(&printed, "<SRCDIR>/");
    for record in &mut translated.records {
        let location = std::mem::replace(&mut record.location, Location::None);
        record.location = below_srcdir(location, dir);
    }
    translated
}

/// `location` with `dir` spelled `<SRCDIR>` and `/` between the components
/// below it.
fn below_srcdir(location: Location, dir: &Path) -> Location {
    let spelled = |path: String| match Path::new(&path).strip_prefix(dir) {
        Ok(below) => {
            let below = below
                .components()
                .map(|part| part.as_os_str().to_string_lossy());
            let below: Vec<_> = below.collect();
            format!("<SRCDIR>/{}", below.join("/"))
        }
        Err(_) => path,
    };
    match location {
        Location::None => Location::None,
        Location::Verbatim(text) => Location::Verbatim(spelled(text)),
        Location::Path { path, line } => Location::Path {
            path: spelled(path),
            line,
        },
    }
}

/// The crash that ends the translation of `rst`, as [`translate_source`] makes
/// it, and the records before it. Panics when nothing ends it.
pub(crate) fn crashed(rst: &str, conf: &str) -> (SphinxCrash, Vec<Diagnostic>) {
    let (dir, config) = test_config(&format!("{ORACLE_CONF}{conf}"), &[]);
    let source_path = "<SRCDIR>/index.rst";
    let (read, resolved) = resolved_document(rst, source_path, "index", &config, None).unwrap();
    let mut sink = DiagnosticSink::default();
    let page = on_page(
        &WriterConfig::new(&HtmlConfig::new(&config, dir.path()), &config),
        "index",
        &resolved.doctree,
        &read.source_path,
        &read.source_dir,
        &resolved.env,
        &mut sink,
        translate,
    );
    (page.unwrap_err(), sink.into_ordered())
}

/// The translation of `rst` as `index.rst` under [`ORACLE_CONF`] followed by
/// `conf`.
pub(crate) fn translate_source(rst: &str, conf: &str) -> Result<Translated, SphinxCrash> {
    let (dir, config) = test_config(&format!("{ORACLE_CONF}{conf}"), &[]);
    let source_path = "<SRCDIR>/index.rst";
    translate_document(rst, source_path, "index", &config, dir.path(), None)
}

/// [`translate_source`] in a directory with `files`, each at a path written
/// with `/`, below which the read finds its images. The directory is spelled
/// `<SRCDIR>` in the records and in the body.
pub(crate) fn translate_project(
    rst: &str,
    conf: &str,
    files: &[(&str, &[u8])],
) -> Result<Translated, SphinxCrash> {
    translate_with(rst, conf, files, &|_| {})
}

/// [`translate_project`] with `edit` applied to the resolved environment,
/// for what the read of one document cannot give it: the numbers of a
/// section a toctree numbers.
pub(crate) fn translate_with(
    rst: &str,
    conf: &str,
    files: &[(&str, &[u8])],
    edit: &dyn Fn(&mut BuildEnvironment),
) -> Result<Translated, SphinxCrash> {
    let (dir, config) = test_config(&format!("{ORACLE_CONF}{conf}"), files);
    let dir = dir.path();
    let source_path = dir.join("index.rst").display().to_string();
    let (read, mut resolved) = resolved_document(rst, &source_path, "index", &config, Some(dir))?;
    edit(&mut resolved.env);
    let translated = translate_doctree(
        &WriterConfig::new(&HtmlConfig::new(&config, dir), &config),
        "index",
        &resolved.doctree,
        &read.source_path,
        &read.source_dir,
        &resolved.env,
    )?;
    Ok(spelled_below_srcdir(translated, dir))
}

/// [`render_partial`] of `node` on the page of an empty `index.rst` under
/// [`ORACLE_CONF`] followed by `conf`, with the records it leaves.
pub(crate) fn partial(conf: &str, node: &Node) -> Result<(String, Vec<Diagnostic>), SphinxCrash> {
    let (dir, config) = test_config(&format!("{ORACLE_CONF}{conf}"), &[]);
    let (read, resolved) = resolved_document("", "<SRCDIR>/index.rst", "index", &config, None)?;
    let mut sink = DiagnosticSink::default();
    let html = on_page(
        &WriterConfig::new(&HtmlConfig::new(&config, dir.path()), &config),
        "index",
        &resolved.doctree,
        &read.source_path,
        &read.source_dir,
        &resolved.env,
        &mut sink,
        |cx, sink| render_partial(cx, node, sink),
    )?;
    Ok((html, sink.into_ordered()))
}

/// The translation of a tree built by hand, its `sources` the one file
/// `<SRCDIR>/index.rst`, under an empty `conf.py`.
pub(crate) fn translate_tree(root: Node) -> Result<Translated, SphinxCrash> {
    let (dir, config) = test_config("", &[]);
    let doctree = Doctree {
        root,
        sources: vec!["<SRCDIR>/index.rst".to_string()],
    };
    let writer = WriterConfig::new(&HtmlConfig::new(&config, dir.path()), &config);
    translate_doctree(
        &writer,
        "index",
        &doctree,
        Path::new("<SRCDIR>/index.rst"),
        Path::new("<SRCDIR>"),
        &BuildEnvironment::default(),
    )
}

/// Reads `rst` as the document `docname` at `source_path`, resolves it and
/// translates it. `confdir` is the directory of the `conf.py`, `srcdir` that
/// of the project, for a read that looks its files up.
fn translate_document(
    rst: &str,
    source_path: &str,
    docname: &str,
    config: &BuildConfig,
    confdir: &Path,
    srcdir: Option<&Path>,
) -> Result<Translated, SphinxCrash> {
    let (read, resolved) = resolved_document(rst, source_path, docname, config, srcdir)?;
    translate_doctree(
        &WriterConfig::new(&HtmlConfig::new(config, confdir), config),
        docname,
        &resolved.doctree,
        &read.source_path,
        &read.source_dir,
        &resolved.env,
    )
}

/// The read of `rst` as the document `docname` at `source_path`, and its
/// resolve.
pub(crate) fn resolved_document(
    rst: &str,
    source_path: &str,
    docname: &str,
    config: &BuildConfig,
    srcdir: Option<&Path>,
) -> Result<(StandaloneRead, StandaloneResolve), SphinxCrash> {
    let settings = ReadSettings::from_config(config, BuilderKind::Html);
    let parse = ParseOptions {
        source_path: source_path.to_string(),
        sphinx: true,
        docname: docname.to_string(),
        exclude_patterns: config.exclude_patterns.clone(),
        py: PySigConfig::from(config),
        srcdir: srcdir.map(Path::to_path_buf),
        source_encoding: config.source_encoding.clone(),
        read: ReadConfig::from(config),
        ..ParseOptions::default()
    };
    let read = read_standalone(rst, &parse, &settings);
    if let Some(crash) = &read.outcome.state().crash {
        return Err(crash.clone());
    }
    let resolve = ResolveSettings::from_config(config);
    let resolved = resolve_standalone_with(&read, &settings, BuilderKind::Html, &resolve);
    Ok((read, resolved))
}

/// The image pass over `doctree`, the only document of its build, and its
/// translation as the document `docname`.
pub(crate) fn translate_doctree(
    config: &WriterConfig,
    docname: &str,
    doctree: &Doctree,
    source_path: &Path,
    srcdir: &Path,
    env: &BuildEnvironment,
) -> Result<Translated, SphinxCrash> {
    let mut sink = DiagnosticSink::default();
    let mut output = on_page(
        config,
        docname,
        doctree,
        source_path,
        srcdir,
        env,
        &mut sink,
        translate,
    )?;
    Ok(Translated {
        notices: std::mem::take(&mut output.notices),
        output,
        records: sink.into_ordered(),
    })
}

/// What `render` returns for the page of `doctree`, after its image pass.
/// Both log to `sink`.
#[allow(clippy::too_many_arguments)] // what a page is made of
fn on_page<T>(
    config: &WriterConfig,
    docname: &str,
    doctree: &Doctree,
    source_path: &Path,
    srcdir: &Path,
    env: &BuildEnvironment,
    sink: &mut DiagnosticSink,
    render: impl FnOnce(&WriteCx<'_>, &mut DiagnosticSink) -> Result<T, SphinxCrash>,
) -> Result<T, SphinxCrash> {
    let uris = UriPolicy::new(BuilderKind::Html);
    let page = uris.target_uri(docname);
    let imgpath = relative_uri(&page, "_images");
    let mut copied = BuilderImages::default();
    let plans = post_process_images(
        doctree,
        srcdir,
        &env.images,
        &mut copied,
        &imgpath,
        config.html_scaled_image_link,
        sink,
    );
    let cx = WriteCx {
        config,
        docname,
        doctree,
        source_path,
        srcdir,
        env,
        imgpath: &imgpath,
        images: &PageImages::new(&copied, plans),
        dlpath: &relative_uri(&page, "_downloads"),
    };
    render(&cx, sink)
}

/// One line per case of `cases` whose page `index` is not the reference's
/// ([`difference`]): its body and its metatags are compared. What the
/// translation records, `has_maths` and its notices are not: the page gates
/// compare the pages and the streams of these cases.
pub(crate) fn mismatches(cases: &[&str]) -> Vec<String> {
    let mismatch = |case: &&str| {
        let body = reference_body(case, "index");
        let metatags = reference_metatags(case, "index");
        difference(case, &translated(case, "index").output, &body, &metatags)
    };
    cases.iter().filter_map(mismatch).collect()
}

/// Which of the body and the metatags differs from the reference's, the body
/// first, and the first lines that differ: `None` for the end of a text.
fn difference(case: &str, output: &Output, body: &str, metatags: &str) -> Option<String> {
    let parts = [
        ("body", output.body.as_str(), body),
        ("metatags", output.metatags.as_str(), metatags),
    ];
    let (part, actual, expected) = parts
        .into_iter()
        .find(|(_, actual, expected)| actual != expected)?;
    let mut actual = actual.split('\n');
    let mut expected = expected.split('\n');
    loop {
        let (actual, expected) = (actual.next(), expected.next());
        if actual != expected {
            return Some(format!("{case}: {part}: {actual:?}, Sphinx: {expected:?}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // oracle: Sphinx 9.1.0.
    #[test]
    fn reference_pages_are_cut_as_measured() {
        let body = |id: &str| reference_body(&format!("core/{id}"), "index");
        assert_eq!(
            body("docutils_snippets/docutils-0003"),
            "<p>Just some text.</p>\n"
        );
        assert_eq!(body("docutils_snippets/docutils-0002"), "");
        assert_eq!(body("docutils_snippets/docutils-0517"), "<hr>");
        // The `basic` theme.
        let basic = body("sphinx_read_snippets/sphinx_read-0789");
        assert!(basic.starts_with("<section id=\"title\">\n"), "{basic}");
        assert!(basic.ends_with("</section>\n"), "{basic}");
        // A relation bar below the body.
        let bar = body("html_projects/html_theme_options");
        assert!(bar.ends_with("</section>\n"), "{bar}");

        let metatags = |id: &str| reference_metatags(&format!("core/{id}"), "index");
        assert_eq!(metatags("docutils_snippets/docutils-0003"), VIEWPORT_META);
        assert_eq!(
            metatags("docutils_snippets/docutils-0752"),
            format!("{VIEWPORT_META}<meta content=\"fine\" name=\"ok\" />\n")
        );

        // A user template without the layout's body.
        let uncut = std::panic::catch_unwind(|| body("html_projects/html_user_templates"));
        assert!(uncut.is_err());
    }

    #[test]
    fn a_difference_names_the_part_and_its_first_differing_lines() {
        let output = |body: &str, metatags: &str| Output {
            body: body.to_string(),
            metatags: metatags.to_string(),
            has_maths: false,
            notices: Vec::new(),
            unvisited: None,
        };
        let differs = |output: Output| difference("c", &output, "a\nb\n", "m");
        assert_eq!(differs(output("a\nb\n", "m")), None);
        assert_eq!(
            differs(output("a\nx\n", "n")).as_deref(),
            Some("c: body: Some(\"x\"), Sphinx: Some(\"b\")")
        );
        assert_eq!(
            differs(output("a\nb", "m")).as_deref(),
            Some("c: body: None, Sphinx: Some(\"\")")
        );
        assert_eq!(
            differs(output("a\nb\n", "n")).as_deref(),
            Some("c: metatags: Some(\"n\"), Sphinx: Some(\"m\")")
        );
    }

    /// A record of a case names its file below `<SRCDIR>`, whatever the
    /// platform's separator.
    #[test]
    fn record_paths_are_spelled_below_srcdir() {
        let dir = Path::new("cases").join("one");
        let file = dir.join("sub").join("a.rst").display().to_string();
        let path = |path: &str| Location::Path {
            path: path.to_string(),
            line: Some(3),
        };
        assert_eq!(below_srcdir(path(&file), &dir), path("<SRCDIR>/sub/a.rst"));
        assert_eq!(
            below_srcdir(Location::Verbatim(format!("{file}:")), &dir),
            Location::Verbatim("<SRCDIR>/sub/a.rst:".to_string())
        );
        assert_eq!(below_srcdir(path("other.rst"), &dir), path("other.rst"));
        assert_eq!(below_srcdir(Location::None, &dir), Location::None);
    }
}
