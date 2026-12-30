//! The write step of the HTML builder: what `StandaloneHTMLBuilder` does at
//! its `init`, before it writes the first page, for each page and after the
//! last (`SP/sphinx/builders/html/__init__.py`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use super::assets::{asset_lists, Checksums};
use super::config::{
    math_renderer, pygments_style, DomainIndices, HtmlConfig, StyleChoice, WriterConfig,
};
use super::context::{
    default_failing_mathjax_values, document_context, global_context, last_updated, DateCrash,
    DomainIndexLink, GlobalInputs,
};
use super::indices::write_index_pages;
use super::jinja::loader::SphinxLoader;
use super::jinja::CompatEnv;
use super::page::{encoding_notice, render_page, PageCx};
use super::pytext::PyLiteral;
use super::static_files::{
    below_output, copy_extra_files, copy_output, copy_project_static, copy_theme_static,
    output_path, read,
};
use super::theme::{load_theme, theme_notices, Theme, EMPTY_NAME_MESSAGE, FALLBACK_THEME};
use super::translator::media::{post_process_images, BuilderImages, ImagePlans, PageImages};
use super::translator::{translate, WriteCx};
use super::uri::{relative_uri, UriPolicy};
use super::{notice, on_render_stack, theme_error, HtmlBuild, HtmlError};
use crate::builder::BuilderKind;
use crate::config::{literal_of_json, BuildConfig};
use crate::diagnostics::{Category, Diagnostic, DiagnosticSink, Location, Severity};
use crate::doctree::Doctree;
use crate::env::genindex::IndexGroup;
use crate::env::py_domain::{generate_modindex, PyModindex};
use crate::env::toctree::collect_relations;
use crate::env::{BuildEnvironment, DocPaths};
use crate::error::ConfigError;
use crate::pydate::Clock;
use crate::read::ReadSettings;
use crate::rst::SphinxCrash;
use crate::search::SphinxIndexBuilder;
use crate::transforms::tags::Tags;
use crate::utils::{canonicalize_simplified, py_repr_str};

pub(crate) struct BuildDirs {
    pub(crate) srcdir: PathBuf,
    /// The directory the paths of the configuration are relative to.
    pub(crate) confdir: PathBuf,
    pub(crate) outdir: PathBuf,
}

/// A document to write.
pub(crate) struct PageInput<'a> {
    pub(crate) docname: &'a str,
    /// The absolute path of the document's source.
    pub(crate) source_path: &'a Path,
    /// Resolved for this builder: what `get_and_resolve_doctree` returns.
    pub(crate) doctree: &'a Doctree,
    pub(crate) env: &'a BuildEnvironment,
    /// The document's long title as plain text, `""` without one
    /// (`:670-672`).
    pub(crate) title: &'a str,
    /// The source file below the source directory, as the search index
    /// names it (`env.doc2path(docname, base=False)`, `:1015`).
    pub(crate) filename: &'a str,
    /// The build's search index, which the write of a document feeds.
    pub(crate) search_index: &'a Mutex<SphinxIndexBuilder>,
}

/// What the pages after the documents are made of.
pub(crate) struct FinishInput<'a> {
    pub(crate) env: &'a BuildEnvironment,
    pub(crate) genindex: &'a [IndexGroup],
    pub(crate) py_modindex: &'a PyModindex,
}

/// The entry points of one HTML build, called in the order they stand here.
pub(crate) struct HtmlWriteStep {
    config: HtmlConfig,
    writer: WriterConfig,
    dirs: BuildDirs,
    theme: Theme,
    unbuilt_theme: Option<String>,
    other_math_renderer: bool,
    modindex_common_prefix: Vec<String>,
    /// The `-t` tags and those of the HTML builder.
    tags: Tags,
    include_patterns: Vec<String>,
    /// `source_suffix[0]`.
    first_suffix: String,
    build: OnceLock<Arc<HtmlBuild>>,
    paths: OnceLock<Arc<DocPaths>>,
    /// `builder.images`, which the image pass of each page fills.
    images: Mutex<BuilderImages>,
}

impl HtmlWriteStep {
    /// `StandaloneHTMLBuilder.init` (`:162-185`): the theme, the template
    /// bridge, the Pygments style, then the math renderer, the first error
    /// ending the build. It reads the configuration only. A theme that is
    /// not built in gives way to [`FALLBACK_THEME`].
    pub(crate) fn init(config: &BuildConfig, dirs: BuildDirs) -> Result<HtmlWriteStep, HtmlError> {
        let mut view = HtmlConfig::new(config, &dirs.confdir);
        let value = |name: &str| config.conf_values.get(name).map(literal_of_json);

        let name = &view.html_theme;
        let built_in = load_theme(name);
        let theme_path = value("html_theme_path").is_some_and(|path| path.is_truthy());
        // Set, be it to a value `conf.py` computes.
        let options = value("html_theme_options").is_some_and(|options| options.is_truthy())
            || (config.unevaluated_html_keys.iter()).any(|(key, _)| key == "html_theme_options");
        for text in theme_notices(name, built_in.as_ref(), theme_path, options) {
            notice(&text);
        }
        if name.is_empty() {
            return Err(theme_error(EMPTY_NAME_MESSAGE.to_string()).into());
        }
        let unbuilt_theme = built_in.is_none().then(|| name.clone());
        let theme = built_in.unwrap_or_else(|| {
            // They are another theme's. `config`, which `.buildinfo` hashes,
            // keeps them.
            view.html_theme_options.clear();
            load_theme(FALLBACK_THEME).expect("the fallback theme is built in")
        });
        // An empty name is no bridge.
        if let Some(PyLiteral::Str(bridge)) = value("template_bridge") {
            if !bridge.is_empty() {
                return Err(HtmlError::Config(ConfigError(format!(
                    "template_bridge is set to {}: sphinx-ultra renders pages with its built-in \
                     template loader and cannot load a template bridge",
                    py_repr_str(&bridge)
                ))));
            }
        }
        match pygments_style(view.pygments_style.as_deref(), &theme) {
            StyleChoice::Vendored(_) => {}
            StyleChoice::Fallback { notice: text, .. } => notice(&text),
            StyleChoice::Crash(crash) => return Err(crash.into()),
        }
        let renderer = math_renderer(view.html_math_renderer.as_deref(), &config.extensions);
        let other_renderer = renderer.map_err(ConfigError)?;
        if let Some(text) = &other_renderer {
            notice(text);
            // `config`, which `.buildinfo` hashes, keeps the values.
            default_failing_mathjax_values(&mut view);
        }
        if let Some(text) = encoding_notice(&view.html_output_encoding) {
            notice(&text);
        }
        // Asked before the first write; the copy of a source would fail too.
        if view.html_copy_source {
            let suffix = &view.html_sourcelink_suffix;
            below_output(&format!("_sources/<page>{suffix}")).map_err(|error| {
                ConfigError(format!(
                    "html_sourcelink_suffix is set to {}, and the copies of the sources cannot \
                     be written: {error}",
                    py_repr_str(suffix)
                ))
            })?;
        }
        let own_tags = BuilderKind::Html.tags().iter().map(|tag| tag.to_string());
        Ok(HtmlWriteStep {
            writer: WriterConfig::new(&view, config),
            config: view,
            dirs,
            theme,
            unbuilt_theme,
            other_math_renderer: other_renderer.is_some(),
            modindex_common_prefix: config.modindex_common_prefix.clone(),
            tags: Tags::new(config.tags.iter().cloned().chain(own_tags)),
            include_patterns: config.include_patterns.clone(),
            first_suffix: config.source_suffix.first().to_string(),
            build: OnceLock::new(),
            paths: OnceLock::new(),
            images: Mutex::default(),
        })
    }

    /// `prepare_writing` (`:427-562`) over the environment of a finished
    /// read: makes what [`Self::build`] returns, then the directory of the
    /// sources. The caller flushes `sink` whether or not it fails.
    pub(crate) fn prepare(
        &self,
        env: &BuildEnvironment,
        clock: &dyn Clock,
        sink: &mut DiagnosticSink,
    ) -> Result<(), HtmlError> {
        let mut config = self.config.clone();
        // The read may have fallen back to `contents` since `init`
        // (`check_master_doc`). An environment no build has read has none.
        if !env.root_doc.is_empty() {
            config.root_doc.clone_from(&env.root_doc);
        }
        let domain_indices = self.domain_indices(env);

        let epoch = std::env::var_os("SOURCE_DATE_EPOCH")
            .is_some()
            .then(|| ReadSettings::sphinx_defaults().build_date);
        let last_updated = match last_updated(&config, epoch, clock) {
            Ok(last_updated) => last_updated,
            Err(DateCrash { record, crash }) => {
                if let Some(record) = record {
                    sink.push_next(record);
                }
                return Err(crash.into());
            }
        };

        if toctree_cycle(&env.toctree_includes, &env.root_doc) {
            return Err(SphinxCrash::recursion_error().into());
        }
        let relations = collect_relations(env);

        let (theme_options, unsupported) = self.theme.get_options(&config.html_theme_options);
        for message in unsupported {
            sink.push_next(Diagnostic {
                location: Location::None,
                severity: Severity::Warning,
                message,
                category: Category::None,
            });
        }

        let assets = asset_lists(&config, &self.theme);
        let global = global_context(&GlobalInputs {
            config: &config,
            theme_options: &theme_options,
            assets: &assets,
            last_updated,
            domain_indices: &domain_indices,
        });
        let BuildDirs {
            srcdir,
            confdir,
            outdir,
        } = &self.dirs;
        let templates_path = config.templates_path.iter();
        let templates_path = templates_path.map(|path| confdir.join(path)).collect();
        let loader = SphinxLoader::new(templates_path, self.theme.dirs.clone());
        let build = HtmlBuild {
            writer: self.writer.clone(),
            theme: self.theme.clone(),
            unbuilt_theme: self.unbuilt_theme.clone(),
            templates: CompatEnv::new(Arc::new(loader)),
            uris: UriPolicy::new(BuilderKind::Html),
            assets,
            other_math_renderer: self.other_math_renderer,
            global,
            checksums: Checksums::new(outdir),
            srcdir: srcdir.clone(),
            confdir: confdir.clone(),
            outdir: outdir.clone(),
            tags: self.tags.clone(),
            include_patterns: self.include_patterns.clone(),
            toc_env: toctree_side(env),
            relations,
            notices: Mutex::default(),
            config,
        };
        assert!(self.build.set(Arc::new(build)).is_ok(), "prepare runs once");

        // Whatever `html_copy_source` says.
        let sources = outdir.join("_sources");
        std::fs::create_dir_all(&sources).map_err(|error| {
            HtmlError::Config(ConfigError(format!(
                "sphinx-ultra cannot create {}: {error}",
                sources.display()
            )))
        })
    }

    /// The indices of the domains that have content and that
    /// `html_domain_indices` selects (`:443-468`). The Python domain's
    /// `modindex` is the only one Sphinx has.
    fn domain_indices(&self, env: &BuildEnvironment) -> Vec<DomainIndexLink> {
        const NAME: &str = "py-modindex";
        let selected = match &self.config.html_domain_indices {
            DomainIndices::All => true,
            DomainIndices::None => false,
            DomainIndices::Named(names) => names.iter().any(|name| name == NAME),
        };
        if !selected
            || generate_modindex(&env.py, &self.modindex_common_prefix)
                .groups
                .is_empty()
        {
            return Vec::new();
        }
        vec![DomainIndexLink {
            name: NAME.to_string(),
            localname: "Python Module Index".to_string(),
            shortname: Some("modules".to_string()),
        }]
    }

    /// `copy_assets` (`:644-648`).
    pub(crate) fn copy_assets(
        &self,
        env: &BuildEnvironment,
        sink: &mut DiagnosticSink,
    ) -> Result<(), HtmlError> {
        on_render_stack(|| self.copy_assets_here(env, sink))
    }

    fn copy_assets_here(
        &self,
        env: &BuildEnvironment,
        sink: &mut DiagnosticSink,
    ) -> Result<(), HtmlError> {
        let build = self.build();
        copy_download_files(build, env, sink)?;
        copy_theme_static(build, sink)?;
        copy_project_static(build, sink, &notice)?;
        copy_extra_files(build, sink, &notice)
    }

    /// `write_doc_serialized` (`:667-673`), then `write_doc` (`:650-665`),
    /// the order of `_write_docname`
    /// (`SP/sphinx/builders/__init__.py:877-890`).
    pub(crate) fn write_doc(
        &self,
        page: &PageInput<'_>,
        sink: &mut DiagnosticSink,
    ) -> Result<(), HtmlError> {
        on_render_stack(|| self.write_doc_here(page, sink))
    }

    fn write_doc_here(
        &self,
        page: &PageInput<'_>,
        sink: &mut DiagnosticSink,
    ) -> Result<(), HtmlError> {
        let (build, paths) = (self.shared(), self.paths());
        let page_uri = build.uris.target_uri(page.docname);
        let imgpath = relative_uri(&page_uri, "_images");
        let dlpath = dlpath(build.uris, page.docname);

        // Held to the end: the pages are written one after another.
        let mut copied = self.images();
        let plans = self.image_pass(page, &imgpath, &mut copied, sink);
        page.search_index.lock().unwrap().feed(
            page.docname,
            page.filename,
            page.title,
            page.doctree,
            page.env,
        );

        let write = WriteCx {
            config: &build.writer,
            docname: page.docname,
            doctree: page.doctree,
            source_path: page.source_path,
            srcdir: &build.srcdir,
            env: page.env,
            imgpath: &imgpath,
            images: &PageImages::new(&copied, plans),
            dlpath: &dlpath,
        };
        let mut output = translate(&write, sink)?;
        if let Some((kind, reason)) = &output.unvisited {
            return Err(HtmlError::Config(ConfigError(format!(
                "sphinx-ultra internal error: a '{kind}' node reached the HTML writer ({reason})"
            ))));
        }
        for text in std::mem::take(&mut output.notices) {
            build.notice_once(text, &notice);
        }
        let cx = PageCx {
            build,
            paths,
            pagename: page.docname,
            source: Some(page.source_path),
        };
        let addctx = document_context(&cx, &write, &output, sink)?;
        render_page(&cx, "page.html", &addctx, sink)
    }

    /// `post_process_images` (`:667-669`).
    fn image_pass(
        &self,
        page: &PageInput<'_>,
        imgpath: &str,
        copied: &mut BuilderImages,
        sink: &mut DiagnosticSink,
    ) -> ImagePlans {
        let build = self.build();
        post_process_images(
            page.doctree,
            &build.srcdir,
            &page.env.images,
            copied,
            imgpath,
            build.writer.html_scaled_image_link,
            sink,
        )
    }

    fn images(&self) -> MutexGuard<'_, BuilderImages> {
        self.images.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `finish` (`:675-683`).
    pub(crate) fn finish(
        &self,
        input: &FinishInput<'_>,
        sink: &mut DiagnosticSink,
    ) -> Result<(), HtmlError> {
        on_render_stack(|| self.finish_here(input, sink))
    }

    fn finish_here(
        &self,
        input: &FinishInput<'_>,
        sink: &mut DiagnosticSink,
    ) -> Result<(), HtmlError> {
        let links = self.domain_indices(input.env).into_iter();
        let domain_indices: Vec<_> = links.map(|link| (link, input.py_modindex)).collect();
        let (build, paths) = (self.shared(), self.paths());
        write_index_pages(build, paths, input.genindex, &domain_indices, sink)?;
        copy_image_files(build, &self.images(), sink)
    }

    /// What [`Self::prepare`] made.
    ///
    /// # Panics
    ///
    /// Before `prepare` has run to its end.
    pub(crate) fn build(&self) -> &HtmlBuild {
        self.shared()
    }

    /// [`Self::build`], to be shared with the functions of a page's context.
    pub(crate) fn shared(&self) -> &Arc<HtmlBuild> {
        self.build.get().expect("prepare has run")
    }

    /// The documents' files as [`Self::note_sources`] noted them. A call
    /// before it fixes a table without a file for the whole build.
    pub(crate) fn paths(&self) -> &Arc<DocPaths> {
        self.paths.get_or_init(|| Arc::new(self.no_paths()))
    }

    fn no_paths(&self) -> DocPaths {
        DocPaths::new(&self.dirs.srcdir, &self.first_suffix)
    }

    /// Notes every document of the build, once and before the first page:
    /// its docname, the absolute path of its source and the source table of
    /// its doctree.
    pub(crate) fn note_sources<'d>(
        &self,
        documents: impl Iterator<Item = (&'d str, &'d Path, &'d [String])>,
    ) {
        let mut paths = self.no_paths();
        for (docname, source_path, sources) in documents {
            paths.note(docname, source_path, sources);
        }
        assert!(
            self.paths.set(Arc::new(paths)).is_ok(),
            "note_sources runs once, before paths"
        );
    }
}

/// Whether `_traverse_toctree` (`SP/sphinx/environment/__init__.py:914-939`)
/// never returns from `root`: whether a depth-first walk of
/// `toctree_includes`, which skips an entry that names its own document,
/// meets a document that is on the walk's current path. The path is a stack
/// of its own: a chain of documents may be of any length. Sphinx itself ends
/// on a long chain without a cycle, at Python's recursion limit (a whole
/// build first fails at 479 documents), which is not modelled here.
fn toctree_cycle(toctree_includes: &BTreeMap<String, Vec<String>>, root: &str) -> bool {
    let entries_of = |docname: &str| toctree_includes.get(docname).into_iter().flatten();
    // The documents seen so far: whether each is on the current path.
    let mut on_path = HashMap::from([(root, true)]);
    // Each document of the current path with the entries still to walk.
    let mut path = vec![(root, entries_of(root))];
    while let Some((docname, entries)) = path.last_mut() {
        let docname = *docname;
        let Some(entry) = entries.next() else {
            on_path.insert(docname, false);
            path.pop();
            continue;
        };
        if entry == docname {
            continue;
        }
        match on_path.get(entry.as_str()) {
            Some(true) => return true,
            Some(false) => {}
            None => {
                on_path.insert(entry, true);
                path.push((entry, entries_of(entry)));
            }
        }
    }
    false
}

/// The fields of the environment [`HtmlBuild::toc_env`] holds.
fn toctree_side(env: &BuildEnvironment) -> BuildEnvironment {
    BuildEnvironment {
        root_doc: env.root_doc.clone(),
        all_docs: env.all_docs.clone(),
        metadata: env.metadata.clone(),
        titles: env.titles.clone(),
        longtitles: env.longtitles.clone(),
        tocs: env.tocs.clone(),
        toc_num_entries: env.toc_num_entries.clone(),
        toc_secnumbers: env.toc_secnumbers.clone(),
        toc_fignumbers: env.toc_fignumbers.clone(),
        toctree_includes: env.toctree_includes.clone(),
        files_to_rebuild: env.files_to_rebuild.clone(),
        glob_toctrees: env.glob_toctrees.clone(),
        numbered_toctrees: env.numbered_toctrees.clone(),
        ..BuildEnvironment::default()
    }
}

/// The URI of `_downloads` relative to the page of `docname` (`:656`).
pub(crate) fn dlpath(uris: UriPolicy, docname: &str) -> String {
    relative_uri(&uris.target_uri(docname), "_downloads")
}

/// `copy_download_files` (`:786-810`), in the order of the files' paths. A
/// file that cannot be copied is recorded with the text of this platform's
/// error, not Python's.
fn copy_download_files(
    build: &HtmlBuild,
    env: &BuildEnvironment,
    sink: &mut DiagnosticSink,
) -> Result<(), HtmlError> {
    if env.dlfiles.is_empty() {
        return Ok(());
    }
    let dir = build.outdir.join("_downloads");
    std::fs::create_dir_all(&dir).map_err(|error| {
        HtmlError::Config(ConfigError(format!(
            "sphinx-ultra cannot create {}: {error}",
            dir.display()
        )))
    })?;
    for (path, (_, destination)) in env.dlfiles.iter() {
        let relpath = format!("_downloads/{destination}");
        // The directory of the digest is there also when the copy fails.
        let digest = destination.split('/').next().unwrap_or_default();
        let copied = output_path(build, &format!("_downloads/{digest}"))
            .and_then(std::fs::create_dir_all)
            .and_then(|()| read(&build.srcdir.join(path)))
            .and_then(|bytes| copy_output(build, &relpath, &bytes));
        if let Err(error) = copied {
            let source = py_repr_str(&resolved_source(&build.srcdir, path));
            sink.push_next(Diagnostic {
                location: Location::None,
                severity: Severity::Warning,
                message: format!("cannot copy downloadable file _StrPath({source}): {error}"),
                category: Category::None,
            });
        }
    }
    Ok(())
}

/// The text of `builder.srcdir / path` in a Python repr. Sphinx resolves
/// `srcdir` at its start; a `Path` prints with `/` on every platform.
fn resolved_source(srcdir: &Path, path: &str) -> String {
    let srcdir = canonicalize_simplified(srcdir).unwrap_or_else(|_| srcdir.to_path_buf());
    // As `pathlib` joins them.
    let source: PathBuf = srcdir.join(path).components().collect();
    let source = source.display().to_string();
    if cfg!(windows) {
        source.replace('\\', "/")
    } else {
        source
    }
}

/// `copy_image_files` (`:762-784`). A file that cannot be copied is recorded
/// with the text of this platform's error, not Python's.
fn copy_image_files(
    build: &HtmlBuild,
    images: &BuilderImages,
    sink: &mut DiagnosticSink,
) -> Result<(), HtmlError> {
    if images.is_empty() {
        return Ok(());
    }
    let dir = build.outdir.join("_images");
    std::fs::create_dir_all(&dir).map_err(|error| {
        HtmlError::Config(ConfigError(format!(
            "sphinx-ultra cannot create {}: {error}",
            dir.display()
        )))
    })?;
    for (path, name) in images.iter() {
        // As `pathlib` joins them.
        let source: PathBuf = build.srcdir.join(path).components().collect();
        let copied =
            read(&source).and_then(|bytes| copy_output(build, &format!("_images/{name}"), &bytes));
        if let Err(error) = copied {
            sink.push_next(Diagnostic {
                location: Location::None,
                severity: Severity::Warning,
                message: format!("cannot copy image file '{}': {error}", source.display()),
                category: Category::None,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
fn clock() -> crate::pydate::FixedClock {
    let now = chrono::DateTime::parse_from_rfc3339("2030-06-01T12:00:00+00:00");
    crate::pydate::FixedClock(now.unwrap())
}

/// [`prepared_with`] over an empty environment.
#[cfg(test)]
pub(crate) fn prepared(
    config: &BuildConfig,
    dirs: BuildDirs,
) -> (HtmlWriteStep, Result<(), HtmlError>, Vec<Diagnostic>) {
    prepared_with(config, dirs, &BuildEnvironment::default(), &clock())
}

/// `init`, `prepare` and `copy_assets`, the first two of which must succeed:
/// the step, what `copy_assets` returned and the records of the two in
/// order.
#[cfg(test)]
pub(crate) fn prepared_with(
    config: &BuildConfig,
    dirs: BuildDirs,
    env: &BuildEnvironment,
    clock: &dyn Clock,
) -> (HtmlWriteStep, Result<(), HtmlError>, Vec<Diagnostic>) {
    let step = HtmlWriteStep::init(config, dirs).unwrap();
    let mut sink = DiagnosticSink::default();
    step.prepare(env, clock, &mut sink).unwrap();
    let mut records = sink.into_ordered();
    let mut sink = DiagnosticSink::default();
    let result = step.copy_assets(env, &mut sink);
    records.extend(sink.into_ordered());
    (step, result, records)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctree::{Node, Span};
    use crate::html::config::config_inited;
    use crate::html::context::{captured_case_config, test_config};
    use crate::html::jinja::capture::{capture, reference_file};
    use crate::html::jinja::globals::py_str_value;
    use crate::html::page::testing::{project_build, ProjectBuild, INDEXED};
    use crate::transforms::test_support::merge_project;

    /// A kind without a visitor below the document ends the write of the page
    /// before its file is made. The same document without the node is
    /// written.
    #[test]
    fn the_write_step_refuses_a_page_with_an_unvisited_kind() {
        let write = |kind: Option<&'static str>| {
            let source = "T\n=\n";
            let files: [(&str, &[u8]); 1] = [("index.rst", source.as_bytes())];
            let mut build = project_build("project = 'P'\n", &files, &[("index", source)]);
            let (_, doctree) = &mut build.project.doctrees[0];
            let node = kind.map(|kind| Node::elem(kind, Span::ZERO));
            doctree.root.children.extend(node);
            let search_index = Mutex::new(SphinxIndexBuilder::for_extensions(&[]));
            let source_path = build.dir.path().join("index.rst");
            let page = PageInput {
                docname: "index",
                source_path: &source_path,
                doctree: &build.project.doctrees[0].1,
                env: &build.project.env,
                title: "T",
                filename: "index.rst",
                search_index: &search_index,
            };
            let mut sink = DiagnosticSink::default();
            let result = build.step.write_doc(&page, &mut sink);
            assert_eq!(sink.into_ordered(), []);
            (result, at(&build.outdir(), "index.html").exists())
        };
        for (kind, reason) in [
            (
                "only",
                "OnlyNodeTransform removes it (src/transforms/post.rs)",
            ),
            ("nosuchkind", "no row in KINDS"),
        ] {
            let (result, page_exists) = write(Some(kind));
            let Err(HtmlError::Config(ConfigError(message))) = result else {
                panic!("{kind}: {result:?}");
            };
            assert_eq!(
                message,
                format!(
                    "sphinx-ultra internal error: a '{kind}' node reached the HTML writer ({reason})"
                )
            );
            assert!(!page_exists, "{kind}");
        }
        let (result, page_exists) = write(None);
        result.unwrap();
        assert!(page_exists);
    }

    /// What the entry points lend to the thread they render on.
    #[test]
    fn write_step_inputs_cross_threads() {
        fn sync<T: Sync>() {}
        fn send<T: Send>() {}
        sync::<HtmlWriteStep>();
        sync::<PageInput<'static>>();
        sync::<FinishInput<'static>>();
        sync::<BuildEnvironment>();
        send::<DiagnosticSink>();
        send::<HtmlError>();
    }

    /// A project with this `conf.py`: its directory, the configuration and
    /// the directories of its build, the output directory an empty one.
    fn project(conf_py: &str) -> (tempfile::TempDir, BuildConfig, BuildDirs) {
        let (dir, config) = test_config(conf_py, &[]);
        let outdir = dir.path().join("_out");
        std::fs::create_dir(&outdir).unwrap();
        let dirs = BuildDirs {
            srcdir: dir.path().to_path_buf(),
            confdir: dir.path().to_path_buf(),
            outdir,
        };
        (dir, config, dirs)
    }

    /// [`prepare_over`] an empty environment.
    fn prepare(step: &HtmlWriteStep) -> (Result<(), HtmlError>, Vec<Diagnostic>) {
        prepare_over(step, &BuildEnvironment::default())
    }

    /// `prepare` over `env`, with the records it leaves.
    fn prepare_over(
        step: &HtmlWriteStep,
        env: &BuildEnvironment,
    ) -> (Result<(), HtmlError>, Vec<Diagnostic>) {
        let mut sink = DiagnosticSink::default();
        let result = step.prepare(env, &clock(), &mut sink);
        (result, sink.into_ordered())
    }

    /// A `toctree_includes` with these entries.
    fn includes(entries: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        let owned = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        (entries.iter())
            .map(|(docname, names)| (docname.to_string(), owned(names)))
            .collect()
    }

    /// An environment that holds a root document and toctrees, and nothing
    /// else.
    fn env_of(root: &str, entries: &[(&str, &[&str])]) -> BuildEnvironment {
        BuildEnvironment {
            root_doc: root.to_string(),
            toctree_includes: includes(entries),
            ..BuildEnvironment::default()
        }
    }

    fn entries(dir: &Path) -> Vec<String> {
        let entries = std::fs::read_dir(dir).unwrap();
        entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    // oracle: Sphinx 9.1.0 with `html_last_updated_fmt = '%W'`, and with it
    // and `language = 'xx'`.
    #[test]
    fn prepare_returns_the_date_crashes_before_the_theme_record() {
        let options = "html_theme_options = {'nosuch': 1}\n";
        let (_dir, config, dirs) = project(options);
        let outdir = dirs.outdir.clone();
        let step = HtmlWriteStep::init(&config, dirs).unwrap();
        let (result, records) = prepare(&step);
        result.unwrap();
        let [record] = &records[..] else {
            panic!("one record: {records:?}");
        };
        assert_eq!(record.message, "unsupported theme option 'nosuch' given");
        assert_eq!(record.location, Location::None);
        assert_eq!(record.category, Category::None);
        assert_eq!(entries(&outdir), ["_sources"]);

        let (_dir, config, dirs) = project(&format!("{options}html_last_updated_fmt = '%W'\n"));
        let outdir = dirs.outdir.clone();
        let step = HtmlWriteStep::init(&config, dirs).unwrap();
        let (result, records) = prepare(&step);
        let Err(HtmlError::Crash(crash)) = result else {
            panic!("no crash: {result:?}");
        };
        assert_eq!(crash.message, "Invalid length for field: 'WW'");
        let messages: Vec<&str> = records.iter().map(|r| r.message.as_str()).collect();
        assert_eq!(messages, ["Invalid Babel locale: 'en'."]);
        assert!(entries(&outdir).is_empty());
    }

    // oracle: Sphinx 9.1.0; the chains hold more documents than
    // Python's recursion limit lets Sphinx walk.
    #[test]
    fn the_root_reaches_a_toctree_cycle() {
        type Entries<'a> = &'a [(&'a str, &'a [&'a str])];
        let rows: &[(Entries, &str, bool)] = &[
            (
                &[("index", &["a"]), ("a", &["b"]), ("b", &["a"])],
                "index",
                true,
            ),
            (&[("index", &["a"]), ("a", &["index"])], "index", true),
            (
                &[
                    ("index", &["a"]),
                    ("a", &["b"]),
                    ("b", &["c"]),
                    ("c", &["a"]),
                ],
                "index",
                true,
            ),
            (
                &[
                    ("index", &["a"]),
                    ("a", &["b"]),
                    ("b", &["c"]),
                    ("c", &["b"]),
                ],
                "index",
                true,
            ),
            (
                &[("contents", &["a"]), ("a", &["contents"])],
                "contents",
                true,
            ),
            // Behind a second entry.
            (
                &[("index", &["a"]), ("a", &["o", "b"]), ("b", &["index"])],
                "index",
                true,
            ),
            // A document that lists itself.
            (&[("index", &["index", "a"]), ("a", &["a"])], "index", false),
            // Out of the root's reach.
            (
                &[("index", &[]), ("a", &["b"]), ("b", &["a"])],
                "index",
                false,
            ),
            // A document with two parents.
            (
                &[
                    ("index", &["a", "b"]),
                    ("a", &["c"]),
                    ("b", &["c"]),
                    ("c", &["d"]),
                ],
                "index",
                false,
            ),
            (&[], "index", false),
            // The root of an environment no build has read.
            (&[("a", &["b"]), ("b", &["a"])], "", false),
        ];
        for (entries, root, expected) in rows {
            let found = toctree_cycle(&includes(entries), root);
            assert_eq!(found, *expected, "{root}: {entries:?}");
        }

        let mut chain: BTreeMap<String, Vec<String>> = (0..99_999)
            .map(|n| (format!("d{n}"), vec![format!("d{}", n + 1)]))
            .collect();
        assert!(!toctree_cycle(&chain, "d0"));
        chain.insert("d99999".to_string(), vec!["d50000".to_string()]);
        assert!(toctree_cycle(&chain, "d0"));
    }

    // oracle: Sphinx 9.1.0.
    #[test]
    fn prepare_ends_a_cyclic_project_before_the_theme_record() {
        let env = env_of("index", &[("index", &["a"]), ("a", &["b"]), ("b", &["a"])]);
        let options = "html_theme_options = {'nosuch': 1}\n";
        let (_dir, config, dirs) = project(options);
        let outdir = dirs.outdir.clone();
        let step = HtmlWriteStep::init(&config, dirs).unwrap();
        let (result, records) = prepare_over(&step, &env);
        let Err(HtmlError::Crash(crash)) = result else {
            panic!("no crash: {result:?}");
        };
        assert_eq!(crash, SphinxCrash::recursion_error());
        assert!(records.is_empty(), "{records:?}");
        assert!(entries(&outdir).is_empty());

        assert_eq!(crash.exception, "RecursionError");
        assert_eq!(crash.category, Some("Recursion error"));
        assert_eq!(crash.message, "maximum recursion depth exceeded");
        assert_eq!(crash.rendered_location, None);
        assert!(!crash.deliberate);
        assert_eq!(
            crash.report(),
            "\nRecursion error!\n\n    RecursionError: maximum recursion depth exceeded\n\n\
             Sphinx 9.1.0 crashes on this input; sphinx-ultra stops the build as it does.\n"
        );

        // The date crash comes first.
        let (_dir, config, dirs) = project(&format!("{options}html_last_updated_fmt = '%W'\n"));
        let step = HtmlWriteStep::init(&config, dirs).unwrap();
        let (result, records) = prepare_over(&step, &env);
        let Err(HtmlError::Crash(crash)) = result else {
            panic!("no crash: {result:?}");
        };
        assert_eq!(crash.message, "Invalid length for field: 'WW'");
        let messages: Vec<&str> = records.iter().map(|r| r.message.as_str()).collect();
        assert_eq!(messages, ["Invalid Babel locale: 'en'."]);
    }

    // oracle: Sphinx 9.1.0.
    #[test]
    fn prepare_collects_the_relations() {
        let (_dir, config, dirs) = project("");
        let step = HtmlWriteStep::init(&config, dirs).unwrap();
        let env = env_of("index", &[("index", &["a", "b"]), ("a", &["c"])]);
        prepare_over(&step, &env).0.unwrap();
        let relations = &step.build().relations;

        let relation = |parent: Option<&str>, prev: Option<&str>, next: Option<&str>| {
            let owned = |name: Option<&str>| name.map(str::to_string);
            (owned(parent), owned(prev), owned(next))
        };
        let expected = BTreeMap::from([
            ("index".to_string(), relation(None, None, Some("a"))),
            (
                "a".to_string(),
                relation(Some("index"), Some("index"), Some("c")),
            ),
            ("c".to_string(), relation(Some("a"), Some("a"), Some("b"))),
            ("b".to_string(), relation(Some("index"), Some("c"), None)),
        ]);
        assert_eq!(*relations, expected);
        assert_eq!(*relations, collect_relations(&env));
    }

    // oracle: Sphinx 9.1.0; the text after the last
    // colon is this platform's.
    #[test]
    fn image_files_are_copied_in_the_order_the_pages_met_them() {
        let (dir, config, dirs) = project("");
        let (srcdir, outdir) = (dir.path().to_path_buf(), dirs.outdir.clone());
        std::fs::write(srcdir.join("zeta.png"), "zeta").unwrap();
        std::fs::create_dir(srcdir.join("a")).unwrap();
        std::fs::write(srcdir.join("a").join("pic.png"), "pic").unwrap();
        let (step, copied, _) = prepared(&config, dirs);
        copied.unwrap();
        let copy = |images: &BuilderImages| {
            let mut sink = DiagnosticSink::default();
            copy_image_files(step.build(), images, &mut sink).unwrap();
            sink.into_ordered()
        };

        assert_eq!(copy(&BuilderImages::default()), []);
        assert!(!outdir.join("_images").exists());

        std::fs::create_dir_all(outdir.join("_images").join("zeta.png")).unwrap();
        let mut images = BuilderImages::default();
        images.insert("zeta.png", "zeta.png");
        images.insert("a/pic.png", "pic.png");
        images.insert("gone.png", "gone.png");
        let records = copy(&images);
        assert_eq!(records.len(), 2, "{records:?}");
        for (record, file) in records.iter().zip(["zeta.png", "gone.png"]) {
            let start = format!("cannot copy image file '{}': ", srcdir.join(file).display());
            assert!(record.message.starts_with(&start), "{}", record.message);
            assert_eq!(record.severity, Severity::Warning);
            assert_eq!(record.location, Location::None);
            assert_eq!(record.category, Category::None);
        }
        let pic = std::fs::read_to_string(outdir.join("_images").join("pic.png"));
        assert_eq!(pic.unwrap(), "pic");
    }

    // oracle: Sphinx 9.1.0; `pathlib` drops a `.` and writes the
    // platform's separator.
    #[test]
    fn an_image_that_cannot_be_copied_is_named_as_a_path() {
        let (dir, config, dirs) = project("");
        let srcdir = dir.path().to_path_buf();
        let (step, copied, _) = prepared(&config, dirs);
        copied.unwrap();
        let mut images = BuilderImages::default();
        images.insert(".", "");
        images.insert("sub/gone.png", "gone.png");
        let mut sink = DiagnosticSink::default();
        copy_image_files(step.build(), &images, &mut sink).unwrap();
        let records = sink.into_ordered();
        assert_eq!(records.len(), 2, "{records:?}");
        let gone = srcdir.join("sub").join("gone.png");
        for (record, path) in records.iter().zip([srcdir, gone]) {
            let start = format!("cannot copy image file '{}': ", path.display());
            assert!(record.message.starts_with(&start), "{}", record.message);
        }
    }

    // oracle: Sphinx 9.1.0.
    #[test]
    fn dlpath_counts_the_directories() {
        let uris = UriPolicy::new(BuilderKind::Html);
        for (docname, expected) in [
            ("index", "_downloads"),
            ("sp ace", "_downloads"),
            ("sub/deep", "../_downloads"),
            ("a/b/c", "../../_downloads"),
        ] {
            assert_eq!(dlpath(uris, docname), expected, "{docname}");
        }
    }

    // oracle: Sphinx 9.1.0. Sphinx copies
    // in the order the documents name the files; the text after the last
    // colon is this platform's.
    #[test]
    fn downloads_are_copied_by_their_digest() {
        const F: &str = "_downloads/8a7cbf1fec08be06692c97095048ab68/f.txt";
        const G: &str = "_downloads/feae585b0a17a20e9e41978e85bfc62f/g.txt";
        let (dir, config, dirs) = project("");
        let (srcdir, outdir) = (dir.path().to_path_buf(), dirs.outdir.clone());
        write_files(&srcdir, &[("f.txt", b"f\n"), ("sub/g.txt", b"g\n")]);
        for name in ["adir", "zdir"] {
            std::fs::create_dir(srcdir.join(name)).unwrap();
        }
        let mut env = BuildEnvironment::default();
        for file in ["zdir", "f.txt", "sub/g.txt", "adir"] {
            env.dlfiles.add_file("index", file);
        }
        let assert_copied = |records: &[Diagnostic]| {
            let source = canonicalize_simplified(&srcdir).unwrap();
            let source = source.display().to_string().replace('\\', "/");
            assert_eq!(records.len(), 2, "{records:?}");
            for (record, name) in records.iter().zip(["adir", "zdir"]) {
                let start = format!("cannot copy downloadable file _StrPath('{source}/{name}'): ");
                assert!(record.message.starts_with(&start), "{}", record.message);
                assert_eq!(record.severity, Severity::Warning);
                assert_eq!(record.location, Location::None);
                assert_eq!(record.category, Category::None);
            }
            let mut files = Vec::new();
            list_files(&outdir.join("_downloads"), "_downloads/", &mut files);
            assert_eq!(entries(&outdir.join("_downloads")).len(), 4);
            files.sort();
            let expected = [(F, b"f\n"), (G, b"g\n")];
            assert_eq!(
                files,
                expected.map(|(name, bytes)| (name.to_string(), bytes.to_vec()))
            );
        };
        let (step, result, records) = prepared_with(&config, dirs, &env, &clock());
        result.unwrap();
        assert_copied(&records);

        let copy = |env: &BuildEnvironment| {
            let mut sink = DiagnosticSink::default();
            let result = step.copy_assets(env, &mut sink);
            (result, sink.into_ordered())
        };
        let (result, records) = copy(&env);
        result.unwrap();
        assert_copied(&records);

        // A file where a directory of the copy goes is a record, one at
        // `_downloads` ends the build.
        let downloads = outdir.join("_downloads");
        std::fs::remove_dir_all(&downloads).unwrap();
        std::fs::create_dir(&downloads).unwrap();
        std::fs::write(at(&outdir, F).parent().unwrap(), "in the way").unwrap();
        let mut only_f = BuildEnvironment::default();
        only_f.dlfiles.add_file("index", "f.txt");
        let (result, records) = copy(&only_f);
        result.unwrap();
        assert_eq!(records.len(), 1, "{records:?}");
        let message = &records[0].message;
        assert!(message.contains("/f.txt'): "), "{message}");

        std::fs::remove_dir_all(&downloads).unwrap();
        std::fs::write(&downloads, "in the way").unwrap();
        let (result, records) = copy(&env);
        let Err(HtmlError::Config(ConfigError(message))) = result else {
            panic!("no error: {result:?}");
        };
        let start = format!("sphinx-ultra cannot create {}: ", downloads.display());
        assert!(message.starts_with(&start), "{message}");
        assert_eq!(records, []);

        std::fs::remove_file(&downloads).unwrap();
        copy(&BuildEnvironment::default()).0.unwrap();
        assert!(!downloads.exists());
    }

    /// The functions of a page's context read the documents and the toctrees
    /// from the copy, and nothing else.
    #[test]
    fn prepare_keeps_the_toctree_side_of_the_environment() {
        let read = merge_project(&[
            ("a", ":orphan:\n\nA\n=\n\n.. _label:\n\n.. index:: x\n"),
            (
                "index",
                "T\n=\n\n.. toctree::\n   :numbered:\n   :glob:\n\n   a*\n",
            ),
        ]);
        let mut env = read.env;
        env.root_doc = "index".to_string();
        let (_dir, mut config, dirs) = project("");
        config.tags = vec!["mine".to_string()];
        let step = HtmlWriteStep::init(&config, dirs).unwrap();
        step.prepare(&env, &clock(), &mut DiagnosticSink::default())
            .unwrap();
        let build = step.build();

        let mut expected = env.snapshot();
        for (key, value) in BuildEnvironment::default().snapshot().as_object().unwrap() {
            if [
                "version",
                "dependencies",
                "included",
                "reread_always",
                "std",
                "py_objects",
                "py_modules",
                "index_entries",
            ]
            .contains(&key.as_str())
            {
                expected[key] = value.clone();
            }
        }
        assert_eq!(build.toc_env.snapshot(), expected);
        assert_ne!(expected, env.snapshot());
        for tag in ["mine", "html", "format_html", "builder_html"] {
            assert_eq!(build.tags.eval_condition(tag), Ok(true), "{tag}");
        }
        assert_eq!(build.include_patterns, ["**"]);
    }

    #[test]
    fn note_sources_makes_the_table_of_the_documents() {
        let (dir, config, dirs) = project("source_suffix = ['.txt', '.rst']\n");
        let step = HtmlWriteStep::init(&config, dirs).unwrap();
        assert_eq!(step.paths().doc2path("a"), dir.path().join("a.txt"));

        let (dir, config, dirs) = project("source_suffix = ['.txt', '.rst']\n");
        let step = HtmlWriteStep::init(&config, dirs).unwrap();
        let file = dir.path().join("a.rst");
        let sources = ["one".to_string()];
        step.note_sources([("a", file.as_path(), &sources[..])].into_iter());
        assert_eq!(step.paths().doc2path("a"), file);
        assert_eq!(step.paths().sources("a"), Some(&sources[..]));
        assert_eq!(step.paths().doc2path("b"), dir.path().join("b.txt"));
    }

    /// `last_updated` takes the clock's date. With `SOURCE_DATE_EPOCH` in the
    /// environment of the tests it takes that date, whatever it is, and
    /// there is nothing to compare: `last_updated`'s own rows give the epoch
    /// as an argument.
    #[test]
    fn prepare_dates_the_build() {
        if std::env::var_os("SOURCE_DATE_EPOCH").is_some() {
            return;
        }
        let (_dir, config, dirs) = project("html_last_updated_fmt = '%Y'\n");
        let step = HtmlWriteStep::init(&config, dirs).unwrap();
        prepare(&step).0.unwrap();
        let global = &step.build().global;
        assert_eq!(py_str_value(global.get("last_updated").unwrap()), "2030");
    }

    // oracle: Sphinx 9.1.0, for the order, the texts and the empty theme
    // name; the bridge is this crate's own error.
    #[test]
    fn init_errors_come_in_sphinx_order() {
        let error = |conf_py: &str| {
            let (_dir, config, dirs) = project(conf_py);
            let result = HtmlWriteStep::init(&config, dirs);
            result
                .err()
                .unwrap_or_else(|| panic!("{conf_py}: no error"))
        };
        let crash = |conf_py: &str| match error(conf_py) {
            HtmlError::Crash(crash) => crash,
            HtmlError::Config(error) => panic!("{conf_py}: {error}"),
        };
        let config_error = |conf_py: &str| match error(conf_py) {
            HtmlError::Config(error) => error.to_string(),
            HtmlError::Crash(crash) => panic!("{conf_py}: {crash}"),
        };
        let lines = [
            "html_theme = ''\n",
            "template_bridge = 'no.such.Bridge'\n",
            "pygments_style = 'nosuchstyle'\n",
            "html_math_renderer = 'nosuch'\n",
        ];

        let theme = crash(&lines.concat());
        assert_eq!(theme.exception, "sphinx.errors.ThemeError");
        assert_eq!(theme.category, Some("Theme error"));
        assert!(theme.deliberate);
        assert_eq!(
            theme.message,
            "no theme named '' found (missing theme.toml?)"
        );
        assert_eq!(
            config_error(&lines[1..].concat()),
            "template_bridge is set to 'no.such.Bridge': sphinx-ultra renders pages with its \
             built-in template loader and cannot load a template bridge"
        );
        let style = crash(&lines[2..].concat());
        assert_eq!(style.exception, "pygments.util.ClassNotFound");
        assert_eq!(
            config_error(lines[3]),
            "Unknown math_renderer 'nosuch' is given."
        );
    }

    #[test]
    fn init_replaces_a_theme_that_is_not_built_in_and_drops_its_options() {
        let options = "html_theme_options = {'nosuch': 1, 'page_width': '1px'}\n";
        for (name, theme, kept) in [
            ("furo", "alabaster", 0),
            ("classic", "alabaster", 0),
            ("alabaster", "alabaster", 2),
            ("basic", "basic", 2),
        ] {
            let (_dir, config, dirs) = project(&format!("html_theme = '{name}'\n{options}"));
            let step = HtmlWriteStep::init(&config, dirs).unwrap();
            assert_eq!(step.theme.name, theme, "{name}");
            assert_eq!(step.config.html_theme, name);
            assert_eq!(step.config.html_theme_options.len(), kept, "{name}");
        }
    }

    /// What the `alabaster` theme writes in `_static/`.
    const THEME_FILES: [&str; 15] = [
        "alabaster.css",
        "base-stemmer.js",
        "basic.css",
        "custom.css",
        "doctools.js",
        "documentation_options.js",
        "english-stemmer.js",
        "file.png",
        "github-banner.svg",
        "language_data.js",
        "minus.png",
        "plus.png",
        "pygments.css",
        "searchtools.js",
        "sphinx_highlight.js",
    ];

    /// The files `copy_assets` writes for a captured case: the name below
    /// `_static/`, sorted, and the content of each.
    fn case_statics(case: &str) -> (tempfile::TempDir, HtmlWriteStep, Vec<(String, Vec<u8>)>) {
        let (config, srcdir) = captured_case_config(case);
        let out = tempfile::tempdir().unwrap();
        let dirs = BuildDirs {
            confdir: srcdir.clone(),
            srcdir,
            outdir: out.path().to_path_buf(),
        };
        let (step, result, mut records) = prepared(&config, dirs);
        result.unwrap_or_else(|error| panic!("{case}: {error:?}"));
        // `prepare`'s: `html_theme_options` has an option no theme knows.
        records.retain(|record| !record.message.starts_with("unsupported theme option"));
        assert!(records.is_empty(), "{case}: {records:?}");
        assert!(out.path().join("_sources").is_dir(), "{case}");
        let mut files = Vec::new();
        list_files(&out.path().join("_static"), "", &mut files);
        files.sort();
        (out, step, files)
    }

    fn list_files(dir: &Path, prefix: &str, files: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = format!("{prefix}{}", path.file_name().unwrap().to_str().unwrap());
            if path.is_dir() {
                list_files(&path, &format!("{name}/"), files);
            } else {
                files.push((name, std::fs::read(&path).unwrap()));
            }
        }
    }

    fn assert_equals_references(case: &str, files: &[(String, Vec<u8>)]) {
        for (name, bytes) in files {
            let expected = reference_file(case, &format!("_static/{name}"));
            assert!(*bytes == expected, "{case}: _static/{name} differs");
        }
    }

    // oracle: Sphinx 9.1.0, for the checksums.
    #[test]
    fn default_static_set_equals_oracle_blobs() {
        const ALABASTER_ONLY: [&str; 3] = ["alabaster.css", "custom.css", "github-banner.svg"];
        let checksum = |step: &HtmlWriteStep, name: &str| {
            let checksums = &step.build().checksums;
            checksums.of(&format!("_static/{name}")).unwrap()
        };

        let case = "core/docutils_snippets/docutils-0001";
        let (out, step, files) = case_statics(case);
        let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, THEME_FILES);
        assert_equals_references(case, &files);
        // Of the bytes written, not of what the disk holds by now.
        std::fs::remove_dir_all(out.path().join("_static")).unwrap();
        // The assets of a default page.
        for (name, expected) in [
            ("pygments.css", "5ecbeea2"),
            ("basic.css", "b08954a9"),
            ("alabaster.css", "27fed22d"),
            ("documentation_options.js", "5929fcd5"),
            ("doctools.js", "fd6eb6e6"),
            ("sphinx_highlight.js", "6ffebe34"),
        ] {
            assert_eq!(checksum(&step, name), expected, "{name}");
        }

        let case = "core/html_projects/html_last_updated";
        let (_out, step, files) = case_statics(case);
        let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        let basic = THEME_FILES.into_iter();
        let basic: Vec<&str> = basic.filter(|n| !ALABASTER_ONLY.contains(n)).collect();
        assert_eq!(names, basic);
        assert_equals_references(case, &files);
        assert_eq!(checksum(&step, "basic.css"), "29da98fa");
        assert_eq!(checksum(&step, "pygments.css"), "8e8a900e");
    }

    #[test]
    fn captured_cases_theme_static_files_equal_the_references() {
        let cases = capture().cases.iter().map(|case| case.case.as_str());
        let oracle: Vec<&str> = cases.filter(|case| case.starts_with("core/")).collect();
        assert_eq!(oracle.len(), 16);
        for case in oracle {
            let (_out, _step, files) = case_statics(case);
            assert!(files.len() >= 12, "{case}");
            assert_equals_references(case, &files);
        }
    }

    /// A file that cannot be written is a record, and the build goes on.
    #[test]
    fn a_static_file_that_cannot_be_written_is_a_record() {
        let (_dir, config, dirs) = project("");
        let blocked = dirs.outdir.join("_static");
        std::fs::write(&blocked, "").unwrap();
        let (_step, result, records) = prepared(&config, dirs);
        result.unwrap();
        let [record] = &records[..] else {
            panic!("one record: {records:?}");
        };
        let text = "cannot copy static file ";
        assert!(record.message.starts_with(text), "{}", record.message);
        assert_eq!(record.location, Location::None);
        assert_eq!(record.category, Category::None);
        assert!(blocked.is_file());
    }

    /// Every file below a directory, sorted: its path, with `/`, and its
    /// bytes.
    fn all_files(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut files = Vec::new();
        list_files(dir, "", &mut files);
        files.sort();
        files
    }

    /// The names of the files below `out` no theme writes, sorted.
    fn project_files(out: &Path) -> Vec<String> {
        let theme = THEME_FILES.map(|name| format!("_static/{name}"));
        let names = all_files(out).into_iter().map(|(name, _)| name);
        names.filter(|name| !theme.contains(name)).collect()
    }

    /// The file `path`, written with `/`, below `dir`.
    fn at(dir: &Path, path: &str) -> PathBuf {
        dir.join(path.split('/').collect::<PathBuf>())
    }

    fn write_files(dir: &Path, files: &[(&str, &[u8])]) {
        for (path, content) in files {
            let path = at(dir, path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
    }

    /// What `copy_assets` does with a project whose configuration and source
    /// directory are one: the project's directory, the output directory in
    /// it, the step, the result and the records.
    fn copied(
        conf_py: &str,
        files: &[(&str, &[u8])],
    ) -> (
        tempfile::TempDir,
        PathBuf,
        HtmlWriteStep,
        Result<(), HtmlError>,
        Vec<String>,
    ) {
        let (dir, config) = test_config(conf_py, files);
        let (outdir, step, result, records) = copy_from(dir.path(), &config);
        (dir, outdir, step, result, records)
    }

    /// [`copied`] for a project that is in `dir`.
    fn copy_from(
        dir: &Path,
        config: &BuildConfig,
    ) -> (PathBuf, HtmlWriteStep, Result<(), HtmlError>, Vec<String>) {
        let outdir = dir.join("_out");
        std::fs::create_dir_all(&outdir).unwrap();
        let dirs = BuildDirs {
            srcdir: dir.to_path_buf(),
            confdir: dir.to_path_buf(),
            outdir: outdir.clone(),
        };
        let (step, result, records) = prepared(config, dirs);
        let records = records.into_iter().map(|record| record.message).collect();
        (outdir, step, result, records)
    }

    /// [`copied`] for a project whose configuration directory, `conf`, is
    /// not its source directory, `src`: the output directory, after a copy
    /// without a record.
    fn copied_from_confdir(conf_py: &str, files: &[(&str, &[u8])]) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let [conf, src, out] = ["conf", "src", "out"].map(|name| dir.path().join(name));
        for dir in [&conf, &src, &out] {
            std::fs::create_dir(dir).unwrap();
        }
        write_files(dir.path(), files);
        std::fs::write(conf.join("conf.py"), conf_py).unwrap();
        let mut config = BuildConfig::from_conf_py(conf.join("conf.py")).unwrap();
        let end = config_inited(&mut config, &conf, &out, &clock());
        assert!(end.records.is_empty(), "{:?}", end.records);
        assert!(end.error.is_none() && end.crash.is_none());
        let dirs = BuildDirs {
            srcdir: src,
            confdir: conf,
            outdir: out.clone(),
        };
        let (_step, result, records) = prepared(&config, dirs);
        result.unwrap();
        assert!(records.is_empty(), "{records:?}");
        (dir, out)
    }

    #[test]
    fn html_static_files_case_copies_as_the_reference() {
        const PROJECT: [&str; 19] = [
            ".htaccess",
            "_static/deferred.js",
            "_static/early.css",
            "_static/extra.css",
            "_static/favicon.ico",
            "_static/late.css",
            "_static/logo.png",
            "_static/module.js",
            "_static/nested/deep.txt",
            "_static/print.css",
            "_static/rendered.css",
            "_static/site.css",
            "_static/site.js",
            "_static/skip-me.css",
            "downloads/data.csv",
            "nested/kept.txt",
            "robots.txt",
            "skip-me.txt",
            "verbatim.css_t",
        ];
        let case = "core/html_projects/html_static_files";
        let (out, _step, _) = case_statics(case);
        let files = all_files(out.path());
        // With the 12 of the `basic` theme.
        assert_eq!(files.len(), 31);
        assert_eq!(project_files(out.path()), PROJECT);
        for (name, bytes) in files {
            assert!(bytes == reference_file(case, &name), "{name} differs");
        }
        let rendered = std::fs::read(at(out.path(), "_static/rendered.css")).unwrap();
        assert_eq!(rendered.len(), 49);
        assert!(!rendered.ends_with(b"\n"));
    }

    #[test]
    fn html_theme_options_case_copies_as_the_reference() {
        let case = "core/html_projects/html_theme_options";
        let (_out, _step, files) = case_statics(case);
        // The 15 of the theme, one of which the project replaces.
        assert_eq!(files.len(), 17);
        assert_equals_references(case, &files);
        for (name, len) in [("custom.css", 87), ("logo.png", 228), ("touch.png", 116)] {
            let (_, bytes) = files.iter().find(|(found, _)| found == name).unwrap();
            assert_eq!(bytes.len(), len, "{name}");
        }
    }

    // oracle: Sphinx 9.1.0.
    #[test]
    fn entry_shapes_follow_sphinx() {
        let text = |out: &Path, name: &str| std::fs::read_to_string(at(out, name)).unwrap();

        // File entries, a dot file and one outside the directory among them.
        let (_dir, out) = copied_from_confdir(
            "project = 'P'\nhtml_static_path = ['.hidden.css', 'one.js', 'sub/tpl.css_t']\n\
             html_extra_path = ['.nojekyll', 'CNAME', '../LICENSE', 'x.txt_t']\n",
            &[
                ("conf/.hidden.css", b"h\n"),
                ("conf/one.js", b"1\n"),
                ("conf/sub/tpl.css_t", b"/* {{ project }} */\n"),
                ("conf/.nojekyll", b""),
                ("conf/CNAME", b"example.org\n"),
                ("LICENSE", b"L\n"),
                ("conf/x.txt_t", b"{{ project }}\n"),
            ],
        );
        assert_eq!(
            project_files(&out),
            [
                ".nojekyll",
                "CNAME",
                "LICENSE",
                "_static/.hidden.css",
                "_static/one.js",
                "_static/tpl.css",
                "x.txt_t",
            ]
        );
        assert_eq!(text(&out, "_static/tpl.css"), "/* P */");
        assert_eq!(text(&out, ".nojekyll"), "");
        assert_eq!(text(&out, "x.txt_t"), "{{ project }}\n");

        // What a pattern excludes, by its path below the entry.
        const NAMES: [&str; 7] = [
            "skip-me.x",
            "nested/omit.txt",
            "nested/keep.txt",
            ".hidden.txt",
            ".dir/in.txt",
            "gone.txt",
            "nested/gone.txt",
        ];
        let paths: Vec<String> = ["_static", "_extra"]
            .iter()
            .flat_map(|dir| NAMES.map(|name| format!("{dir}/{name}")))
            .collect();
        let files: Vec<(&str, &[u8])> = paths.iter().map(|p| (p.as_str(), &b"x\n"[..])).collect();
        let (_dir, out, _step, result, records) = copied(
            "exclude_patterns = ['skip-me.*', 'nested/omit.txt', '**/gone.txt']\n\
             html_static_path = ['_static']\nhtml_extra_path = ['_extra']\n",
            &files,
        );
        result.unwrap();
        assert_eq!(records, [""; 0]);
        assert_eq!(
            project_files(&out),
            [
                ".dir/in.txt",
                ".hidden.txt",
                "_static/nested/keep.txt",
                "_static/skip-me.x",
                "nested/keep.txt",
                "skip-me.x",
            ]
        );

        // The names of templates.
        let (dir, out, _step, result, records) = copied(
            "html_static_path = ['_static']\n",
            &[
                ("_static/UP.CSS_T", b"x{{ 1 }}"),
                ("_static/j.js.jinja", b"y{{ 2 }}"),
                ("_static/_t", b"z"),
            ],
        );
        result.unwrap();
        assert_eq!(project_files(&out), ["_static/UP.CSS", "_static/j.js"]);
        assert_eq!(text(&out, "_static/UP.CSS"), "x1");
        assert_eq!(text(&out, "_static/j.js"), "y2");
        assert_failed_copies(&records, &[&dir.path().join("_static")], "_t");

        // Every path is relative to the configuration directory.
        let (_dir, out) = copied_from_confdir(
            "html_static_path = ['st']\nhtml_extra_path = ['ex']\n\
             html_logo = 'img/logo.png'\nhtml_favicon = 'img/fav.ico'\n\
             templates_path = ['tpl']\n",
            &[
                ("conf/st/c.css", b"c\n"),
                ("conf/st/inc.css_t", b"{% include \"frag.txt\" %}"),
                ("conf/tpl/frag.txt", b"from conf\n"),
                ("conf/ex/robots.txt", b"r\n"),
                ("conf/img/logo.png", b"png"),
                ("conf/img/fav.ico", b"ico"),
                ("src/st/wrong.css", b"w\n"),
                ("src/ex/wrong.txt", b"w\n"),
                ("src/tpl/frag.txt", b"from src\n"),
            ],
        );
        assert_eq!(
            project_files(&out),
            [
                "_static/c.css",
                "_static/fav.ico",
                "_static/inc.css",
                "_static/logo.png",
                "robots.txt",
            ]
        );
        assert_eq!(text(&out, "_static/inc.css"), "from conf");
    }

    /// One record for the file `name` of each of `dirs`, in order. What
    /// follows the path is this crate's own text.
    fn assert_failed_copies(records: &[String], dirs: &[&Path], name: &str) {
        assert_eq!(records.len(), dirs.len(), "{records:?}");
        for (record, dir) in records.iter().zip(dirs) {
            let dir = canonicalize_simplified(dir).unwrap();
            // Sphinx joins the two with a `/` on Windows too.
            let text = format!(
                "Failed to copy a file in html_static_file: {}/{name}: ",
                dir.display()
            );
            assert!(record.starts_with(&text), "{record}\n{text}");
        }
    }

    // oracle: Sphinx 9.1.0.
    #[test]
    fn a_second_copy_replaces_files_and_keeps_them_writable() {
        let (dir, config) = test_config(
            "html_static_path = ['first', 'second']\nhtml_extra_path = ['ex']\n",
            &[
                ("first/shared.css", b"first{}\n"),
                ("first/basic.css", b"/* project basic.css */\n"),
                ("second/shared.css", b"second{}\n"),
                ("ex/robots.txt", b"one\n"),
            ],
        );
        let sources = ["first/shared.css", "second/shared.css", "ex/robots.txt"];
        let sources = sources.map(|path| at(dir.path(), path));
        let writable = std::fs::metadata(&sources[0]).unwrap().permissions();
        let mut read_only = writable.clone();
        read_only.set_readonly(true);
        let set = |permissions: &std::fs::Permissions| {
            for path in &sources {
                std::fs::set_permissions(path, permissions.clone()).unwrap();
            }
        };
        let copy = |shared: &str, robots: &str, checksum: &str| {
            set(&read_only);
            let (outdir, step, result, records) = copy_from(dir.path(), &config);
            result.unwrap();
            assert!(records.is_empty(), "{records:?}");
            for (name, content) in [
                ("_static/shared.css", shared),
                ("_static/basic.css", "/* project basic.css */\n"),
                ("robots.txt", robots),
            ] {
                let path = at(&outdir, name);
                assert_eq!(std::fs::read_to_string(&path).unwrap(), content, "{name}");
                let permissions = std::fs::metadata(&path).unwrap().permissions();
                assert!(!permissions.readonly(), "{name}");
            }
            let checksums = &step.build().checksums;
            assert_eq!(checksums.of("_static/shared.css").unwrap(), checksum);
            assert_eq!(checksums.of("_static/basic.css").unwrap(), "0f8eb5f7");
            set(&writable);
        };
        copy("second{}\n", "one\n", "44766efa");
        std::fs::write(&sources[1], "second-changed{}\n").unwrap();
        std::fs::write(&sources[2], "two\n").unwrap();
        copy("second-changed{}\n", "two\n", "6ebea61a");
    }

    // oracle: Sphinx 9.1.0; the errors that end the build are this crate's
    // own.
    #[test]
    fn static_template_failures_follow_c20() {
        let copy = |name: &str, template: &[u8]| {
            let path = format!("_static/{name}");
            let conf_py = "project = 'P'\nhtml_static_path = ['_static']\n\
                           templates_path = ['_templates']\n";
            let ok: (&str, &[u8]) = ("_static/ok.css", b"ok{}\n");
            let include: (&str, &[u8]) = ("_templates/frag.txt", b"\n{{ 1.5|round }}");
            copied(conf_py, &[ok, include, (&path, template)])
        };
        // Those Jinja2 has too, and a file it cannot read.
        for (name, template) in [
            ("broken.css_t", &b"{{ x"[..]),
            ("do.css_t", b"{% do x %}"),
            ("latin.css_t", b"/* caf\xe9 */\n"),
        ] {
            let (dir, out, _step, result, records) = copy(name, template);
            result.unwrap();
            assert_eq!(project_files(&out), ["_static/ok.css"], "{name}");
            assert_failed_copies(&records, &[&dir.path().join("_static")], name);
        }

        let config_error = |result: Result<(), HtmlError>| match result {
            Err(HtmlError::Config(error)) => error.0,
            other => panic!("no configuration error: {other:?}"),
        };
        let (_dir, out, _step, result, records) = copy("round.css_t", b"{{ 1.5|round }}");
        assert_eq!(
            config_error(result),
            "sphinx-ultra cannot render template '_static/round.css_t' (line 1): \
             round or pprint filter: round"
        );
        assert_eq!(records, [""; 0]);
        assert!(!at(&out, "_static/round.css").exists());

        let method = b"{{ project.startswith('P') }}";
        let (_dir, _out, _step, result, _) = copy("method.css_t", method);
        let error = config_error(result);
        let start = "sphinx-ultra cannot render template '_static/method.css_t'";
        assert!(error.starts_with(start), "{error}");
        assert!(error.contains("Python method or operator"), "{error}");

        // The line is one of the template that is included.
        let (_dir, _out, _step, result, _) = copy("inc.css_t", b"{% include 'frag.txt' %}");
        let error = config_error(result);
        let start = "sphinx-ultra cannot render template 'frag.txt' (line 2): round";
        assert!(error.starts_with(start), "{error}");

        // An entry of its own: Sphinx crashes with the exception.
        for (name, template) in [
            ("broken.css_t", &b"{{ x"[..]),
            ("latin.css_t", b"/* caf\xe9 */\n"),
            ("_t", b"z"),
        ] {
            let conf_py = format!("html_static_path = ['{name}']\n");
            let (_dir, _out, _step, result, records) = copied(&conf_py, &[(name, template)]);
            let error = config_error(result);
            assert!(error.contains(&format!("template '{name}'")), "{error}");
            assert_eq!(records, [""; 0]);
        }
    }

    // oracle: Sphinx 9.1.0.
    #[test]
    fn copy_failures_print_sphinx_fixed_text() {
        let (dir, out, _step, result, records) = copied(
            "html_static_path = ['a', 'b']\n",
            &[
                ("a/sub/in.txt", b"in\n"),
                ("b/sub", b"file\n"),
                ("b/z.txt", b"z\n"),
            ],
        );
        result.unwrap();
        assert_failed_copies(&records, &[&dir.path().join("b")], "sub");
        assert_eq!(project_files(&out), ["_static/sub/in.txt", "_static/z.txt"]);

        let (_dir, out, _step, result, records) = copied(
            "html_extra_path = ['a', 'b', 'c']\n",
            &[
                ("a/sub/in.txt", b"in\n"),
                ("b/sub", b"file\n"),
                ("c/late.txt", b"late\n"),
            ],
        );
        result.unwrap();
        assert_eq!(records.len(), 1, "{records:?}");
        assert!(
            records[0].starts_with("cannot copy extra file "),
            "{}",
            records[0]
        );
        assert_eq!(project_files(&out), ["sub/in.txt"]);

        // A directory that cannot be made is no failure of one file: the
        // later entries, the logo and the favicon are left out.
        let (_dir, out, _step, result, records) = copied(
            "html_static_path = ['b', 'a', 'c']\nhtml_logo = 'logo.png'\n",
            &[
                ("a/sub/in.txt", b"in\n"),
                ("b/sub", b"file\n"),
                ("c/late.txt", b"late\n"),
                ("logo.png", b"png"),
            ],
        );
        result.unwrap();
        assert_eq!(records.len(), 1, "{records:?}");
        assert!(
            records[0].starts_with("cannot copy static file "),
            "{}",
            records[0]
        );
        assert_eq!(project_files(&out), ["_static/sub"]);
    }

    /// A walk goes into a link to a directory and reads one to a file. A
    /// link to nothing is left out, a named pipe is a record, and a
    /// directory without files is made.
    // oracle: Sphinx 9.1.0.
    #[cfg(unix)]
    #[test]
    fn a_walk_follows_links_and_reads_no_pipe() {
        use std::os::unix::fs::symlink;

        let (dir, config) = test_config(
            "html_static_path = ['_static']\n",
            &[
                ("_static/a.txt", b"a\n"),
                ("real/r.txt", b"r\n"),
                ("f.txt", b"f\n"),
            ],
        );
        let statics = dir.path().join("_static");
        symlink("../real", statics.join("dirlink")).unwrap();
        symlink("../f.txt", statics.join("filelink.txt")).unwrap();
        symlink("nowhere", statics.join("broken")).unwrap();
        std::fs::create_dir_all(statics.join("empty").join("below")).unwrap();
        let pipe = std::process::Command::new("mkfifo")
            .arg(statics.join("pipe"))
            .status();
        assert!(pipe.unwrap().success());

        let (outdir, _step, result, records) = copy_from(dir.path(), &config);
        result.unwrap();
        assert_failed_copies(&records, &[&statics], "pipe");
        let expected = ["a.txt", "dirlink/r.txt", "filelink.txt"];
        assert_eq!(
            project_files(&outdir),
            expected.map(|name| format!("_static/{name}"))
        );
        assert!(at(&outdir, "_static/empty/below").is_dir());
        assert!(!at(&outdir, "_static/broken").exists());
    }

    /// An entry that is a file-system root is left out with a NOTICE; the
    /// entries after it, the logo and the favicon are copied. Sphinx copies
    /// the disk. The pattern leaves nothing
    /// for a walk, so that no disk is copied if this fails; it does not reach
    /// entries that are files.
    #[test]
    fn a_root_entry_is_not_copied() {
        for (key, target) in [("html_static_path", "_static/"), ("html_extra_path", "")] {
            let dir = tempfile::tempdir().unwrap();
            // Only the unix block below grows the list.
            #[cfg_attr(not(unix), allow(unused_mut, clippy::useless_vec))]
            let mut roots = vec!["/"];
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink("/", dir.path().join("disk")).unwrap();
                roots.extend(["disk", "/usr/.."]);
            }
            // Listed twice: one text is one NOTICE.
            let entries = [&roots[..], &roots[..], &["ok.txt"]].concat();
            let conf_py = format!(
                "{key} = {entries:?}\nexclude_patterns = ['**']\n\
                 html_logo = 'logo.png'\nhtml_favicon = 'fav.ico'\n"
            );
            write_files(
                dir.path(),
                &[
                    ("conf.py", conf_py.as_bytes()),
                    ("ok.txt", b"ok\n"),
                    ("logo.png", b"png"),
                    ("fav.ico", b"ico"),
                ],
            );
            let outdir = dir.path().join("_out");
            std::fs::create_dir(&outdir).unwrap();
            let mut config = BuildConfig::from_conf_py(dir.path().join("conf.py")).unwrap();
            let end = config_inited(&mut config, dir.path(), &outdir, &clock());
            assert!(end.records.is_empty(), "{:?}", end.records);
            let dirs = BuildDirs {
                srcdir: dir.path().to_path_buf(),
                confdir: dir.path().to_path_buf(),
                outdir: outdir.clone(),
            };
            let step = HtmlWriteStep::init(&config, dirs).unwrap();
            prepare(&step).0.unwrap();

            let notices = std::cell::RefCell::new(Vec::new());
            let notice = |text: &str| notices.borrow_mut().push(text.to_string());
            let mut sink = DiagnosticSink::default();
            copy_project_static(step.build(), &mut sink, &notice).unwrap();
            copy_extra_files(step.build(), &mut sink, &notice).unwrap();
            let records = sink.into_ordered();
            assert!(records.is_empty(), "{records:?}");
            let expected = roots.iter().map(|entry| {
                format!("{key} entry '{entry}' is a file-system root and is not copied")
            });
            assert_eq!(notices.into_inner(), Vec::from_iter(expected));
            let mut expected = ["_static/fav.ico", "_static/logo.png"]
                .map(String::from)
                .to_vec();
            expected.push(format!("{target}ok.txt"));
            expected.sort();
            assert_eq!(project_files(&outdir), expected, "{key}");
        }
    }

    /// Below an entry with `..`, the files of a link to a directory land
    /// under the link's name, and nothing outside the output directory. A
    /// divergence: Sphinx leaves `latest/` empty and writes the files of
    /// `link` to `site/other/` for `html_static_path`.
    #[cfg(unix)]
    #[test]
    fn a_link_below_an_entry_with_dots_stays_in_the_output_directory() {
        use std::os::unix::fs::symlink;

        for (key, target) in [("html_static_path", "_static/"), ("html_extra_path", "")] {
            let dir = tempfile::tempdir().unwrap();
            write_files(
                dir.path(),
                &[
                    (
                        "w/docs/conf.py",
                        format!("{key} = ['../shared']\n").as_bytes(),
                    ),
                    ("w/shared/a.txt", b"a\n"),
                    ("w/shared/v1/r.txt", b"r\n"),
                    ("other/n/q.txt", b"q\n"),
                    ("other/s.txt", b"s\n"),
                ],
            );
            let shared = at(dir.path(), "w/shared");
            symlink("v1", shared.join("latest")).unwrap();
            symlink("../../other", shared.join("link")).unwrap();
            let docs = at(dir.path(), "w/docs");
            let outdir = at(dir.path(), "site/out");
            std::fs::create_dir_all(&outdir).unwrap();
            let outside = || {
                let mut files = all_files(dir.path());
                files.retain(|(name, _)| !name.starts_with("site/out/"));
                files
            };
            let before = outside();

            let mut config = BuildConfig::from_conf_py(docs.join("conf.py")).unwrap();
            let end = config_inited(&mut config, &docs, &outdir, &clock());
            assert!(end.records.is_empty(), "{:?}", end.records);
            let dirs = BuildDirs {
                srcdir: docs.clone(),
                confdir: docs,
                outdir: outdir.clone(),
            };
            let (_step, result, records) = prepared(&config, dirs);
            result.unwrap();
            assert!(records.is_empty(), "{records:?}");
            let expected = [
                "a.txt",
                "latest/r.txt",
                "link/n/q.txt",
                "link/s.txt",
                "v1/r.txt",
            ];
            assert_eq!(
                project_files(&outdir),
                expected.map(|name| format!("{target}{name}")),
                "{key}"
            );
            assert!(outside() == before, "{key}: a file outside the output");
        }
    }

    /// A file and a directory whose names are not UTF-8 are a record each
    /// under `html_static_path`, and what comes after them is copied. Under
    /// `html_extra_path` the first of them ends the copy, as a file that
    /// cannot be copied does.
    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_utf8_is_a_failed_copy() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let (dir, config) = test_config(
            "html_static_path = ['a', 'b']\nhtml_logo = 'logo.png'\nhtml_favicon = 'fav.ico'\n",
            &[
                ("a/ok.txt", b"ok\n"),
                ("b/late.txt", b"late\n"),
                ("logo.png", b"png"),
                ("fav.ico", b"ico"),
            ],
        );
        let a = dir.path().join("a");
        let odd_dir = OsStr::from_bytes(b"dir\xff");
        let odd_file = OsStr::from_bytes(b"bad\xff.txt");
        if let Err(error) = std::fs::create_dir(a.join(odd_dir)) {
            eprintln!("skipped: the file system refuses the name: {error}");
            return;
        }
        std::fs::write(a.join(odd_dir).join("in.txt"), "in\n").unwrap();
        std::fs::write(a.join(odd_file), "bad\n").unwrap();

        let (outdir, _step, result, records) = copy_from(dir.path(), &config);
        result.unwrap();
        assert_eq!(records.len(), 2, "{records:?}");
        assert_failed_copies(&records[..1], &[&a], "dir\u{fffd}");
        assert_failed_copies(&records[1..], &[&a], "bad\u{fffd}.txt");
        assert_eq!(
            project_files(&outdir),
            [
                "_static/fav.ico",
                "_static/late.txt",
                "_static/logo.png",
                "_static/ok.txt",
            ]
        );

        for (odd, is_dir) in [(odd_dir, true), (odd_file, false)] {
            let (dir, config) = test_config(
                "html_extra_path = ['a', 'b']\n",
                &[
                    ("a/a.txt", b"a\n"),
                    ("a/sub/in.txt", b"in\n"),
                    ("b/late.txt", b"late\n"),
                ],
            );
            let odd = dir.path().join("a").join(odd);
            // The directories come first, then the files by name.
            let expected: &[&str] = if is_dir {
                std::fs::create_dir(&odd).unwrap();
                &[]
            } else {
                std::fs::write(&odd, "bad\n").unwrap();
                &["a.txt"]
            };
            let (outdir, _step, result, records) = copy_from(dir.path(), &config);
            result.unwrap();
            assert_eq!(records.len(), 1, "{records:?}");
            let start = "cannot copy extra file the file name ";
            assert!(records[0].starts_with(start), "{}", records[0]);
            assert_eq!(project_files(&outdir), expected);
        }
    }

    /// The project with this `conf.py`, these files and one document.
    fn indexed(conf_py: &str, files: &[(&str, &[u8])], document: &str) -> ProjectBuild {
        project_build(conf_py, files, &[("index", document)])
    }

    /// `finish`, with the records it leaves.
    fn finish(build: &ProjectBuild) -> (Result<(), HtmlError>, Vec<Diagnostic>) {
        let (genindex, py_modindex) = build.indices(&[]);
        let input = FinishInput {
            env: &build.project.env,
            genindex: &genindex,
            py_modindex: &py_modindex,
        };
        let mut sink = DiagnosticSink::default();
        let result = build.step.finish(&input, &mut sink);
        (result, sink.into_ordered())
    }

    const INDEX_PAGES: [&str; 3] = ["genindex.html", "py-modindex.html", "search.html"];

    fn is_page(path: &Path) -> bool {
        let text = std::fs::read_to_string(path).unwrap();
        text.starts_with("<!DOCTYPE html>")
    }

    // oracle: Sphinx 9.1.0. Sphinx
    // writes more pages under the last two options.
    #[test]
    fn finish_writes_the_pages_sphinx_writes() {
        let no_genindex = &INDEX_PAGES[1..];
        let no_modindex = &["genindex.html", "search.html"][..];
        let plain = "Root\n====\n\ntext\n";
        for (conf_py, document, expected) in [
            ("", INDEXED, &INDEX_PAGES[..]),
            ("html_use_index = False\n", INDEXED, no_genindex),
            ("html_domain_indices = False\n", INDEXED, no_modindex),
            ("html_domain_indices = []\n", INDEXED, no_modindex),
            (
                "html_domain_indices = ['nosuch-index']\n",
                INDEXED,
                no_modindex,
            ),
            (
                "html_domain_indices = ['py-modindex']\n",
                INDEXED,
                &INDEX_PAGES,
            ),
            (
                "html_domain_indices = ('py-modindex',)\n",
                INDEXED,
                &INDEX_PAGES,
            ),
            ("", plain, no_modindex),
            (
                "html_split_index = True\nhtml_use_opensearch = 'https://e.org'\n",
                INDEXED,
                &INDEX_PAGES,
            ),
        ] {
            let build = indexed(conf_py, &[], document);
            let (result, records) = finish(&build);
            result.unwrap();
            assert_eq!(records, [], "{conf_py}");
            let out = build.outdir();
            let mut pages = entries(&out);
            pages.retain(|name| name.ends_with(".html"));
            pages.sort();
            assert_eq!(pages, expected, "{conf_py}");
            for name in pages {
                assert!(is_page(&out.join(&name)), "{conf_py}{name}");
            }
            assert!(!out.join("_static").join("opensearch.xml").exists());
            if document == plain {
                let genindex = std::fs::read_to_string(out.join("genindex.html")).unwrap();
                assert!(genindex.contains("<div class=\"genindex-jumpbox\">"));
                assert!(!genindex.contains("<h2"), "{genindex}");
            }
        }
    }

    // oracle: Sphinx 9.1.0.
    #[test]
    fn index_pages_raise_their_records_in_page_order() {
        let layout = b"{% extends \"!layout.html\" %}\n\
            {% block footer %}{{ warning(\"tpl \" + pagename) }}{{ super() }}{% endblock %}\n";
        let build = indexed(
            "html_sidebars = {'**': ['searchbox.html'], '*': ['localtoc.html']}\n\
             templates_path = ['_templates']\n",
            &[("_templates/layout.html", layout)],
            INDEXED,
        );
        let (result, records) = finish(&build);
        result.unwrap();
        let expected = ["genindex", "py-modindex", "search"].map(|page| {
            [
                format!("page {page} matches two patterns in html_sidebars: '**' and '*'"),
                format!("in rendering {page}.html: tpl {page}"),
            ]
        });
        let messages: Vec<String> = records.into_iter().map(|record| record.message).collect();
        assert_eq!(messages, expected.concat());
    }

    // oracle: Sphinx 9.1.0.
    #[test]
    fn index_pages_replace_copied_files() {
        const EXTRA: &[u8] = b"EXTRA\n";
        for (option, kept) in [
            ("", None),
            ("html_use_index = False\n", Some("genindex.html")),
            ("html_domain_indices = False\n", Some("py-modindex.html")),
        ] {
            let build = indexed(
                &format!("html_extra_path = ['extra']\n{option}"),
                &[
                    ("extra/genindex.html", EXTRA),
                    ("extra/search.html", EXTRA),
                    ("extra/py-modindex.html", EXTRA),
                ],
                INDEXED,
            );
            let out = build.outdir();
            let read = || INDEX_PAGES.map(|name| std::fs::read(out.join(name)).unwrap());
            assert!(read().iter().all(|bytes| bytes == EXTRA));

            finish(&build).0.unwrap();
            let written = read();
            for (name, bytes) in INDEX_PAGES.iter().zip(&written) {
                if kept == Some(*name) {
                    assert_eq!(bytes, EXTRA, "{option}{name}");
                } else {
                    assert!(is_page(&out.join(name)), "{option}{name}");
                }
            }
            finish(&build).0.unwrap();
            assert!(read() == written, "{option}");
        }
    }

    // oracle: Sphinx 9.1.0.
    #[test]
    fn an_index_page_that_cannot_be_written_is_a_record() {
        let build = indexed("", &[], INDEXED);
        let out = build.outdir();
        let blocked = ["genindex.html", "search.html"].map(|name| out.join(name));
        for path in &blocked {
            std::fs::create_dir(path).unwrap();
        }
        let (result, records) = finish(&build);
        result.unwrap();
        assert_eq!(records.len(), 2, "{records:?}");
        for (record, path) in records.iter().zip(&blocked) {
            let path = canonicalize_simplified(path).unwrap();
            let expected = format!("error writing file {}: ", path.display());
            assert!(record.message.starts_with(&expected), "{}", record.message);
        }
        assert!(is_page(&out.join("py-modindex.html")));
    }

    // oracle: Sphinx 9.1.0.
    #[test]
    fn a_failed_index_page_ends_finish() {
        let build = indexed("html_css_files = ['']\n", &[], INDEXED);
        let (result, records) = finish(&build);
        let Err(HtmlError::Crash(crash)) = result else {
            panic!("no crash: {result:?}");
        };
        assert_eq!(
            crash.message,
            "An error happened in rendering the page genindex.\n    \
             Reason: IsADirectoryError(21, 'Is a directory')"
        );
        assert_eq!(crash.rendered_location, None);
        assert_eq!(records, []);
        assert!(!build.outdir().join("search.html").exists());
    }
}
