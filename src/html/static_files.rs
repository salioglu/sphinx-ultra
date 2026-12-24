//! The files of `_static` and the extra files of the output directory
//! (`copy_static_files` and `copy_extra_files`,
//! `SP/sphinx/builders/html/__init__.py`).

// `TemplateError` is large, and a render costs far more than its move.
#![allow(clippy::result_large_err)]

use std::cell::RefCell;
use std::path::{Component, Path, PathBuf, MAIN_SEPARATOR};

use regex::Regex;

use super::config::{is_file_system_root, pygments_style, resolved, StyleChoice};
use super::context::Context;
use super::jinja::{TemplateError, TemplateFailure, STRING_TEMPLATE, UNREADABLE_TEMPLATE};
use super::{notice, HtmlBuild, HtmlError};
use crate::diagnostics::{Category, Diagnostic, DiagnosticSink, Location, Severity};
use crate::error::ConfigError;
use crate::matching::compile_pattern;
use crate::search::ENGLISH_STOPWORDS;
use crate::utils::{canonicalize_simplified, py_repr_str};
use crate::vendored;

/// The style sheet of the Pygments style, the search's stemmer files and the
/// static files of the theme and its parents, a parent's before those that
/// replace them. A style sheet or stemmer file that cannot be written ends
/// the copy with a record; a theme's file that cannot be written is a record
/// of its own, and the copy goes on.
pub(crate) fn copy_theme_static(
    build: &HtmlBuild,
    sink: &mut DiagnosticSink,
) -> Result<(), HtmlError> {
    // `init` has printed the notice of a fallback.
    let style = match pygments_style(build.config.pygments_style.as_deref(), &build.theme) {
        StyleChoice::Vendored(style) | StyleChoice::Fallback { style, .. } => style,
        StyleChoice::Crash(crash) => return Err(crash.into()),
    };
    let css = pygments_css(&style).expect("a chosen style is embedded");
    let context = static_context(&build.global);
    // The path of each file, its name in `_static` and, of a template, the
    // text.
    let mut theme_files = Vec::new();
    for dir in build.theme.dirs.iter().rev() {
        let dir = format!("{dir}/static/");
        for file in vendored::under(&dir) {
            let name = &file.path[dir.len()..];
            theme_files.push(match template_basename(name) {
                Some(name) => {
                    let source = vendored::text(file.path).expect("a template is UTF-8");
                    let text = render_static(build, file.path, source, &context, sink)?;
                    (file, name, Some(text))
                }
                None => (file, name, None),
            });
        }
    }

    let scripts = "sphinx-9.1.0/search/non-minified-js/";
    let written = write_output(build, "_static/pygments.css", css).and_then(|()| {
        vendored::under(scripts).try_for_each(|file| {
            let name = &file.path[scripts.len()..];
            copy_output(build, &format!("_static/{name}"), file.bytes)
        })
    });
    if let Err(error) = written {
        sink.push_next(warning(format!("cannot copy static file {error}")));
        return Ok(());
    }
    for (file, name, rendered) in theme_files {
        let relpath = format!("_static/{name}");
        let written = match rendered {
            Some(text) => write_output(build, &relpath, text.as_bytes()),
            None => copy_output(build, &relpath, file.bytes),
        };
        if let Err(error) = written {
            sink.push_next(warning(format!(
                "Failed to copy a file in the theme's 'static' directory: {}: {error}",
                file.path
            )));
        }
    }
    Ok(())
}

/// The context of the static templates: the global one, then the names of
/// `IndexBuilder.context_for_searchtool` for English
/// (`SP/sphinx/search/__init__.py:548-589`).
pub(crate) fn static_context(global: &Context) -> Context {
    let script = |name: &str| {
        let path = format!("sphinx-9.1.0/search/minified-js/{name}");
        vendored::text(&path).expect("the script is embedded")
    };
    let stemmer = [
        script("base-stemmer.js"),
        script("english-stemmer.js"),
        "window.Stemmer = EnglishStemmer;",
    ];
    // `json.dumps` of the sorted words, none of which has a character that
    // JSON escapes.
    let words: Vec<String> = ENGLISH_STOPWORDS
        .iter()
        .map(|word| format!("\"{word}\""))
        .collect();

    let mut context = global.clone();
    context.set("search_language_stemming_code", stemmer.join("\n").into());
    let words = format!("[{}]", words.join(", "));
    context.set("search_language_stop_words", words.into());
    context.set("search_scorer_tool", "".into());
    context.set("search_word_splitter_code", "".into());
    context
}

/// The name of the output of a template, `None` for a file that is copied:
/// `_template_basename` (`SP/sphinx/util/fileutil.py:24-34`).
pub(crate) fn template_basename(name: &str) -> Option<&str> {
    ["_t", ".jinja"].into_iter().find_map(|suffix| {
        let (stem, end) = name.split_at_checked(name.len().checked_sub(suffix.len())?)?;
        end.eq_ignore_ascii_case(suffix).then_some(stem)
    })
}

/// Writes the file `relpath` of the output directory, a path with `/`, and
/// records its checksum under that name.
pub(crate) fn write_output(build: &HtmlBuild, relpath: &str, bytes: &[u8]) -> std::io::Result<()> {
    let path = output_path(build, relpath)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, bytes)?;
    build.checksums.record(relpath, bytes);
    Ok(())
}

/// [`write_output`] for a file that is copied and not made: one that already
/// has these bytes is left alone (`copyfile`, `SP/sphinx/util/osutil.py`).
pub(crate) fn copy_output(build: &HtmlBuild, relpath: &str, bytes: &[u8]) -> std::io::Result<()> {
    let path = output_path(build, relpath)?;
    // As `filecmp.cmp`: the file is read only if the size is the same.
    let same_size = std::fs::metadata(&path)
        .is_ok_and(|found| found.is_file() && found.len() == bytes.len() as u64);
    if same_size && std::fs::read(&path)? == bytes {
        build.checksums.record(relpath, bytes);
        return Ok(());
    }
    write_output(build, relpath, bytes)
}

/// The file `relpath`, a path with `/`, of the output directory: an error if
/// it is not [`below_output`]. Every file a page, a copy or a setting names is
/// joined to the output directory here.
pub(super) fn output_path(build: &HtmlBuild, relpath: &str) -> std::io::Result<PathBuf> {
    Ok(build.outdir.join(below_output(relpath)?))
}

/// The path `relpath`, a path with `/`, below any directory. A component that
/// is neither a plain name nor `.` is an error: a `..`, a root and a prefix of
/// Windows each lead out of the directory the path is joined to. Sphinx
/// writes to such a path.
pub(super) fn below_output(relpath: &str) -> std::io::Result<PathBuf> {
    let is_plain = |path: &str| {
        let mut components = Path::new(path).components();
        components.all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
    };
    // Each name by itself too: only at the start of a path does Windows read
    // `C:` as a prefix, and joining the name `C:` starts a path.
    if is_plain(relpath) && relpath.split('/').all(is_plain) {
        return Ok(relpath.split('/').collect());
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        format!(
            "the path {} can lead out of the output directory, and sphinx-ultra writes only inside it",
            py_repr_str(relpath)
        ),
    ))
}

/// Renders `source`, the text of the static template `name`. What its
/// `warning()` calls say is recorded, and what renders with a documented
/// difference is a NOTICE, also when the render then fails.
pub(crate) fn render_static(
    build: &HtmlBuild,
    name: &str,
    source: &str,
    context: &Context,
    sink: &mut DiagnosticSink,
) -> Result<String, TemplateError> {
    let rendered = build.templates.render_string(source, context.to_value());
    let (text, warnings, notices) = match rendered {
        Ok(rendered) => (Ok(rendered.text), rendered.warnings, rendered.notices),
        Err(mut error) => {
            // Not one it includes, which the line is of.
            if error.template == STRING_TEMPLATE {
                error.template = name.to_string();
            }
            let warnings = std::mem::take(&mut error.warnings);
            let notices = std::mem::take(&mut error.notices);
            (Err(error), warnings, notices)
        }
    };
    for message in warnings {
        sink.push_next(warning(message));
    }
    for text in notices {
        build.notice_once(text, &notice);
    }
    text
}

/// A record with neither a location nor a type.
pub(super) fn warning(message: String) -> Diagnostic {
    Diagnostic {
        location: Location::None,
        severity: Severity::Warning,
        message,
        category: Category::None,
    }
}

/// The files of `html_static_path`, then the logo and the favicon. `notice`
/// is told of each directory that is left out for safety.
pub(crate) fn copy_project_static(
    build: &HtmlBuild,
    sink: &mut DiagnosticSink,
    notice: &dyn Fn(&str),
) -> Result<(), HtmlError> {
    let config = &build.config;
    let mut patterns = config.exclude_patterns.clone();
    patterns.push("**/.*".to_string());
    let copy = AssetCopy {
        build,
        confdir: resolved_confdir(build),
        outdir: resolved(&build.outdir),
        written: RefCell::new(vec![resolved(&build.outdir.join("_static"))]),
        key: "html_static_path",
        target: "_static/",
        excluded: matcher(&patterns)?,
        context: Some(static_context(&build.global)),
        notice,
    };
    let entries = &mut config.html_static_path.iter();
    let copied = entries
        .try_for_each(|entry| copy.copy_entry(entry, sink))
        .and_then(|()| {
            let images = [&config.html_logo, &config.html_favicon];
            let mut images = images.into_iter().flatten();
            images.try_for_each(|image| copy.copy_image(image))
        });
    match copied {
        Err(CopyError::Template(error)) => return Err(error.into()),
        Err(CopyError::Io(error)) => {
            sink.push_next(warning(format!("cannot copy static file {error}")));
        }
        Ok(()) => {}
    }
    Ok(())
}

/// The files of `html_extra_path`, none of which is a template. `notice` is
/// told of each directory that is left out for safety.
pub(crate) fn copy_extra_files(
    build: &HtmlBuild,
    sink: &mut DiagnosticSink,
    notice: &dyn Fn(&str),
) -> Result<(), HtmlError> {
    let config = &build.config;
    let copy = AssetCopy {
        build,
        confdir: resolved_confdir(build),
        outdir: resolved(&build.outdir),
        written: RefCell::new(vec![resolved(&build.outdir)]),
        key: "html_extra_path",
        target: "",
        excluded: matcher(&config.exclude_patterns)?,
        context: None,
        notice,
    };
    let entries = &mut config.html_extra_path.iter();
    match entries.try_for_each(|entry| copy.copy_entry(entry, sink)) {
        Err(CopyError::Template(error)) => return Err(error.into()),
        Err(CopyError::Io(error)) => {
            sink.push_next(warning(format!("cannot copy extra file {error}")));
        }
        Ok(()) => {}
    }
    Ok(())
}

/// The patterns of Sphinx's `Matcher` (`SP/sphinx/util/matching.py:69-85`):
/// one that starts with `**/` also matches without that start.
fn matcher(patterns: &[String]) -> Result<Vec<Regex>, ConfigError> {
    let expanded = patterns.iter().filter_map(|p| p.strip_prefix("**/"));
    let patterns = patterns.iter().map(String::as_str).chain(expanded);
    patterns
        .map(|pattern| {
            compile_pattern(pattern).map_err(|error| {
                ConfigError(format!(
                    "sphinx-ultra cannot read the exclude pattern {}: {error}",
                    py_repr_str(pattern)
                ))
            })
        })
        .collect()
}

/// The configuration directory as Sphinx prints it, resolved.
fn resolved_confdir(build: &HtmlBuild) -> PathBuf {
    canonicalize_simplified(&build.confdir).unwrap_or_else(|_| build.confdir.clone())
}

/// Why a file of the project is not copied.
enum CopyError {
    Io(std::io::Error),
    Template(TemplateError),
}

impl From<std::io::Error> for CopyError {
    fn from(error: std::io::Error) -> CopyError {
        CopyError::Io(error)
    }
}

/// `copy_asset` and `copy_asset_file` (`SP/sphinx/util/fileutil.py:37-175`)
/// for the entries of one setting.
struct AssetCopy<'a> {
    build: &'a HtmlBuild,
    confdir: PathBuf,
    /// The output directory, [`resolved`].
    outdir: PathBuf,
    /// The directories this copy writes into so far, [`resolved`]: the one
    /// `target` names, and each that a walk writes into outside those before
    /// it. They are outside `outdir` where the user made a link in it. Kept per
    /// setting: `html_static_path` and `html_extra_path` each have their own.
    written: RefCell<Vec<PathBuf>>,
    /// The name of the setting.
    key: &'static str,
    /// Where the files go: empty, or a path with `/` at its end.
    target: &'static str,
    /// What a walk leaves out, by its path below the entry: `./<name>` at
    /// the top.
    excluded: Vec<Regex>,
    /// What templates are rendered with; `None` copies them. Only with one
    /// is a file of a walk that cannot be copied a record of its own.
    context: Option<Context>,
    /// Told of each directory left out for safety.
    notice: &'a dyn Fn(&str),
}

impl AssetCopy<'_> {
    /// Copies an entry of the setting: a file, whatever its name, or the
    /// files below a directory. One that does not exist is no error. One that
    /// is the root of a file system is left out with a NOTICE; Sphinx copies
    /// the whole of it.
    fn copy_entry(&self, entry: &str, sink: &mut DiagnosticSink) -> Result<(), CopyError> {
        let source = self.source(entry);
        let real = resolved(&source);
        if is_file_system_root(&real) {
            self.tell(format!(
                "{} entry {} is a file-system root and is not copied",
                self.key,
                py_repr_str(entry)
            ));
            return Ok(());
        }
        if !source.exists() {
            return Ok(());
        }
        let destination = output_path(self.build, self.target)?;
        std::fs::create_dir_all(&destination)?;
        if source.is_file() {
            let name = utf8_name(&source)?;
            return self.copy_file(&source, &format!("{}{name}", self.target), sink);
        }
        let open = &mut vec![real];
        self.walk(entry, &source, ".", &resolved(&destination), open, sink)
    }

    /// A NOTICE, once in a build.
    fn tell(&self, text: String) {
        self.build.notice_once(text, self.notice);
    }

    /// Whether `dir`, [`resolved`], is a directory this copy writes into, or
    /// inside one.
    fn is_written(&self, dir: &Path) -> bool {
        let written = self.written.borrow();
        written.iter().any(|place| dir.starts_with(place))
    }

    /// Why a walk does not enter a directory, given its [`resolved`] path,
    /// that of the place its files go to and those of the directories the
    /// walk is inside: a build never copies a disk, nor the output directory
    /// or a directory into itself, and the copy of one setting never copies a
    /// directory that it writes into. Sphinx copies each of them, all but the
    /// disk until a path is too long for the file system. A directory that is
    /// the place its own files go to is copied: that adds no directory. The
    /// links come first, since a link to a directory around it is such a place
    /// too.
    ///
    /// [`Self::written`] is kept per setting. So where two links in the output
    /// cross between the settings, each leading the files of one into a
    /// directory the other copies, the directories still grow with every
    /// build, as they do in Sphinx 9.1.0 (17, 49, 61, 73, ... paths).
    fn refusal(&self, real: &Path, goes_to: &Path, open: &[PathBuf]) -> Option<&'static str> {
        if is_file_system_root(real) {
            Some("is a link to a file-system root and is not copied")
        } else if real.starts_with(&self.outdir) {
            Some("is the output directory and is not copied")
        } else if open.iter().any(|dir| dir == real) {
            Some("is a link to a directory that is being copied and is not followed")
        } else if real != goes_to && self.is_written(real) {
            Some("is where its files are copied to and is not copied")
        } else {
            None
        }
    }

    /// Copies `html_logo` or `html_favicon`, unless it is a URL.
    fn copy_image(&self, image: &str) -> Result<(), CopyError> {
        if image.is_empty() || image.contains("://") {
            return Ok(());
        }
        let source = self.source(image);
        let relpath = format!("{}{}", self.target, utf8_name(&source)?);
        Ok(copy_output(self.build, &relpath, &read(&source)?)?)
    }

    /// The path `pathlib` makes of the configuration directory and `entry`.
    fn source(&self, entry: &str) -> PathBuf {
        self.confdir.join(entry).components().collect()
    }

    /// Copies the files of `dir`, then those of its directories, links to
    /// directories among them; `reldir` is its path below the entry, `.` for
    /// the entry itself. Each kind goes in the order of the names, where
    /// Sphinx follows the file system's. A directory that cannot be read is
    /// left out, as `os.walk` does. One that [`Self::refusal`] has a reason
    /// for is left out with a NOTICE. `goes_to` is the [`resolved`] path of
    /// the place the files of `dir` go to. `open` holds those of the
    /// directories the walk is inside, `dir` the last.
    ///
    /// A name that is not UTF-8 is a failed copy: a record under
    /// `html_static_path`, whose `copy_asset` has an `onerror`, and the end
    /// of the copy under `html_extra_path`, whose has none
    /// (`SP/sphinx/builders/html/__init__.py:877-948`).
    ///
    /// Below an entry with `..` in it, Sphinx resolves a link to a directory
    /// before it takes its path (`_relative_path`,
    /// `SP/sphinx/util/osutil.py:173-189`), so the files are left out or land
    /// at the path of the link's target, which can be outside the output
    /// directory. Here they land under the link's name, as they do without
    /// the `..`.
    fn walk(
        &self,
        entry: &str,
        dir: &Path,
        reldir: &str,
        goes_to: &Path,
        open: &mut Vec<PathBuf>,
        sink: &mut DiagnosticSink,
    ) -> Result<(), CopyError> {
        if !self.is_written(goes_to) {
            self.written.borrow_mut().push(goes_to.to_path_buf());
        }
        let entries = std::fs::read_dir(dir).and_then(|entries| entries.collect());
        let mut entries: Vec<std::fs::DirEntry> = entries.unwrap_or_default();
        entries.sort_by_key(|entry| entry.file_name());
        entries.retain(|entry| {
            let name = entry.file_name();
            let path = format!("{reldir}/{}", name.to_string_lossy());
            !self.excluded.iter().any(|pattern| pattern.is_match(&path))
        });
        let (dirs, files): (Vec<PathBuf>, Vec<PathBuf>) = entries
            .iter()
            .map(|entry| entry.path())
            .partition(|path| path.is_dir());

        let below = |name: &str| match reldir {
            "." => name.to_string(),
            _ => format!("{reldir}/{name}"),
        };
        // `posixpath.join(root, filename)`: a `/` on Windows too.
        let failed = |path: &Path, error: String| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            warning(format!(
                "Failed to copy a file in html_static_file: {}/{name}: {error}",
                dir.display()
            ))
        };
        let mut subdirs = Vec::new();
        for path in dirs {
            let (name, reldir) = match utf8_name(&path) {
                Ok(name) => (name, below(name)),
                Err(error) if self.context.is_none() => return Err(error.into()),
                Err(error) => {
                    sink.push_next(failed(&path, error.to_string()));
                    continue;
                }
            };
            let real = resolved(&path);
            let target = output_path(self.build, &format!("{}{reldir}", self.target))?;
            // Only what exists can be a link.
            let goes_to = match target.symlink_metadata() {
                Ok(_) => resolved(&target),
                Err(_) => goes_to.join(name),
            };
            if let Some(refusal) = self.refusal(&real, &goes_to, open) {
                self.tell(format!(
                    "{} entry {}: {} {refusal}",
                    self.key,
                    py_repr_str(entry),
                    py_repr_str(&reldir)
                ));
                continue;
            }
            std::fs::create_dir_all(target)?;
            subdirs.push((path, reldir, goes_to, real));
        }
        for path in files {
            let relpath = match utf8_name(&path) {
                Ok(name) => format!("{}{}", self.target, below(name)),
                Err(error) if self.context.is_none() => return Err(error.into()),
                Err(error) => {
                    sink.push_next(failed(&path, error.to_string()));
                    continue;
                }
            };
            let error = match self.copy_file(&path, &relpath, sink) {
                Ok(()) => continue,
                Err(error) if self.context.is_none() => return Err(error),
                // Jinja2 renders it.
                Err(CopyError::Template(error)) if error.kind != TemplateFailure::Shared => {
                    return Err(CopyError::Template(error))
                }
                Err(CopyError::Template(error)) => error.message(),
                Err(CopyError::Io(error)) => error.to_string(),
            };
            sink.push_next(failed(&path, error));
        }
        for (path, reldir, goes_to, real) in subdirs {
            open.push(real);
            self.walk(entry, &path, &reldir, &goes_to, open, sink)?;
            open.pop();
        }
        Ok(())
    }

    /// Copies one file to `relpath` of the output directory, or renders it
    /// to that path without the suffix of a template. A link to nothing is
    /// no error.
    fn copy_file(
        &self,
        source: &Path,
        relpath: &str,
        sink: &mut DiagnosticSink,
    ) -> Result<(), CopyError> {
        if !source.exists() {
            return Ok(());
        }
        let (Some(context), Some(output)) = (&self.context, template_basename(relpath)) else {
            return Ok(copy_output(self.build, relpath, &read(source)?)?);
        };
        let unreadable = |detail: &str| {
            CopyError::Template(TemplateError {
                kind: TemplateFailure::Shared,
                template: self.template_name(source),
                line: None,
                construct: UNREADABLE_TEMPLATE.to_string(),
                detail: detail.to_string(),
                warnings: Vec::new(),
                notices: Vec::new(),
            })
        };
        if output.is_empty() || output.ends_with('/') {
            return Err(unreadable("its name is only the suffix"));
        }
        let text = String::from_utf8(read(source)?).map_err(|_| unreadable("invalid utf-8"))?;
        let name = self.template_name(source);
        let rendered =
            render_static(self.build, &name, &text, context, sink).map_err(CopyError::Template)?;
        Ok(write_output(self.build, output, rendered.as_bytes())?)
    }

    /// The path of a file below the configuration directory, with `/`.
    fn template_name(&self, source: &Path) -> String {
        let path = source.strip_prefix(&self.confdir).unwrap_or(source);
        path.display().to_string().replace(MAIN_SEPARATOR, "/")
    }
}

/// The name of a file. The paths of the output are text, so one that is not
/// UTF-8 is an error.
fn utf8_name(path: &Path) -> std::io::Result<&str> {
    let name = path.file_name().unwrap_or_default();
    name.to_str().ok_or_else(|| {
        let kind = std::io::ErrorKind::InvalidData;
        std::io::Error::new(kind, format!("the file name {name:?} is not UTF-8"))
    })
}

/// The bytes of a file. A named pipe is an error, as `shutil.copyfile`'s is:
/// the read would wait for a writer. So is any other file that is not a
/// regular one, a device among them, whose read need not end; Sphinx reads
/// it. Neither is opened. The error of a directory is the platform's.
pub(crate) fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    let found = std::fs::metadata(path)?;
    if found.is_file() || found.is_dir() {
        return std::fs::read(path);
    }
    #[cfg(unix)]
    let is_pipe = std::os::unix::fs::FileTypeExt::is_fifo(&found.file_type());
    #[cfg(not(unix))]
    let is_pipe = false;
    let kind = if is_pipe {
        "a named pipe"
    } else {
        "not a regular file"
    };
    let path = path.display();
    Err(std::io::Error::other(format!("`{path}` is {kind}")))
}

/// The embedded style sheet of a Pygments style, as
/// `PygmentsBridge.get_stylesheet` makes it: the empty name is `sphinx`
/// (`SP/sphinx/highlighting.py:121-130`).
pub(crate) fn pygments_css(style: &str) -> Option<&'static [u8]> {
    vendored::get(match style {
        "alabaster.support.Alabaster" => "pygments-2.21.0/styles/alabaster.css",
        "sphinx" | "" => "pygments-2.21.0/styles/sphinx.css",
        "none" => "pygments-2.21.0/styles/none.css",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::builder::{prepared, BuildDirs, HtmlWriteStep};
    use crate::html::context::{captured_global_context, context_mismatches, test_config};
    use crate::html::jinja::capture::capture;
    use crate::html::jinja::globals::py_str_value;

    #[test]
    fn a_path_below_the_output_holds_plain_names() {
        for path in [
            "",
            "index.html",
            "_sources/a/b.rst/src.txt",
            "_sources//a.txt",
            "./a",
            "a/./b",
            "_sources/a.rst../b",
            "_sources/...",
            "_static/",
        ] {
            let below = below_output(path).unwrap();
            assert_eq!(below, path.split('/').collect::<PathBuf>(), "{path}");
        }
        let refused = |path: &str| {
            let error = below_output(path).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{path}");
            let expected = format!(
                "the path {} can lead out of the output directory, and sphinx-ultra writes only \
                 inside it",
                py_repr_str(path)
            );
            assert_eq!(error.to_string(), expected);
        };
        for path in ["..", "../a", "a/..", "a/../b", "_images/..", "/a", "/"] {
            refused(path);
        }
        for path in [
            r"a\..\b",
            r"_images/a\..\..\..\b.png",
            "_sources/a.rst/C:/b",
            "_images/C:b.png",
            r"_images/\b.png",
            "C:/a",
        ] {
            if cfg!(windows) {
                refused(path);
            } else {
                assert!(below_output(path).is_ok(), "{path}");
            }
        }
    }

    /// An empty `conf.py`, with the theme's files written.
    fn default_build() -> (tempfile::TempDir, HtmlWriteStep) {
        let (dir, config) = test_config("", &[]);
        let outdir = dir.path().join("_out");
        std::fs::create_dir(&outdir).unwrap();
        let dirs = BuildDirs {
            srcdir: dir.path().to_path_buf(),
            confdir: dir.path().to_path_buf(),
            outdir,
        };
        let (step, result, _) = prepared(&config, dirs);
        result.unwrap();
        (dir, step)
    }

    // oracle: `S5b/t12b2/template_basename.out`; for `_t` Sphinx raises
    // `ValueError` (`with_name('')`), and no theme has such a file.
    #[test]
    fn template_basename_follows_sphinx() {
        for (name, expected) in [
            ("basic.css.jinja", Some("basic.css")),
            ("alabaster.css_t", Some("alabaster.css")),
            ("UP.CSS_T", Some("UP.CSS")),
            ("_t", Some("")),
            ("doctools.js", None),
            ("x.jinja2", None),
            // Two bytes, as many as `_t`, and one character.
            ("é", None),
            ("aé", None),
        ] {
            assert_eq!(template_basename(name), expected, "{name}");
        }
    }

    // oracle: `S5b/gaps/templates/out/capture1.json`.
    #[test]
    fn static_context_adds_the_search_keys() {
        let (_dir, step) = default_build();
        let context = static_context(&step.build().global);
        let keys: Vec<&str> = context.keys().collect();
        assert_eq!(
            keys[keys.len() - 4..],
            [
                "search_language_stemming_code",
                "search_language_stop_words",
                "search_scorer_tool",
                "search_word_splitter_code",
            ]
        );
        let text = |key: &str| py_str_value(context.get(key).unwrap());
        let stemmer = text("search_language_stemming_code");
        assert_eq!(stemmer.chars().count(), 11_797);
        assert!(stemmer.ends_with("window.Stemmer = EnglishStemmer;"));
        let stop_words = text("search_language_stop_words");
        assert_eq!(stop_words.chars().count(), 1_476);
        let first = r#"["a", "about", "above", "after", "again", "against", "all", "#;
        assert!(stop_words.starts_with(first), "{stop_words}");
        assert_eq!(text("search_scorer_tool"), "");
        assert_eq!(text("search_word_splitter_code"), "");
    }

    #[test]
    fn static_context_matches_captured() {
        let mut mismatches = Vec::new();
        for case in &capture().cases {
            let context = static_context(&captured_global_context(case));
            let found = context_mismatches(&context, &case.static_context).into_iter();
            mismatches.extend(found.map(|found| format!("{}: {found}", case.case)));
            if case.case == "core/docutils_snippets/docutils-0001" {
                assert_eq!(context.keys().count(), 157);
            }
        }
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    #[test]
    fn render_static_records_the_warnings_of_the_template() {
        let (_dir, step) = default_build();
        let mut context = Context::new();
        context.set("name", "x".into());
        let mut sink = DiagnosticSink::default();
        let source = "a{{ warning('first') }}{{ name }}{{ warning('second') }}\n";
        let text = render_static(step.build(), "x_t", source, &context, &mut sink).unwrap();
        assert_eq!(text, "ax");
        let expected = ["first", "second"].map(|message| warning(message.to_string()));
        assert_eq!(sink.into_ordered(), expected);

        let mut sink = DiagnosticSink::default();
        let source = "{{ warning('first') }}{{ warning('second') }}{{ nope() }}";
        let result = render_static(step.build(), "theme/x_t", source, &context, &mut sink);
        assert_eq!(result.unwrap_err().template, "theme/x_t");
        assert_eq!(sink.into_ordered(), expected);
    }

    /// Writes the theme's files again; the messages of the records.
    fn copy_again(step: &HtmlWriteStep) -> Vec<String> {
        let mut sink = DiagnosticSink::default();
        copy_theme_static(step.build(), &mut sink).unwrap();
        let records = sink.into_ordered().into_iter();
        records.map(|record| record.message).collect()
    }

    /// Puts a directory in the place of a static file and removes two files
    /// the theme's copy writes later.
    fn block(step: &HtmlWriteStep, name: &str) -> [PathBuf; 2] {
        let dir = step.build().outdir.join("_static");
        std::fs::remove_file(dir.join(name)).unwrap();
        std::fs::create_dir(dir.join(name)).unwrap();
        let later = ["searchtools.js", "alabaster.css"].map(|name| dir.join(name));
        for path in &later {
            std::fs::remove_file(path).unwrap();
        }
        later
    }

    // oracle: `S5b/t12b2/fix1/unwritable_after.out`, as for the next three.
    #[test]
    fn a_theme_file_that_cannot_be_written_does_not_stop_the_others() {
        for (name, source) in [
            ("basic.css", "basic.css.jinja"),
            ("doctools.js", "doctools.js"),
        ] {
            let (_dir, step) = default_build();
            let later = block(&step, name);
            let records = copy_again(&step);
            let [record] = &records[..] else {
                panic!("one record: {records:?}");
            };
            let text = format!(
                "Failed to copy a file in the theme's 'static' directory: \
                 sphinx-9.1.0/themes/basic/static/{source}: "
            );
            assert!(record.starts_with(&text), "{record}");
            assert!(later.iter().all(|path| path.is_file()), "{name}");
        }
    }

    #[test]
    fn a_style_sheet_or_stemmer_that_cannot_be_written_stops_the_copy() {
        for name in ["pygments.css", "base-stemmer.js"] {
            let (_dir, step) = default_build();
            let later = block(&step, name);
            let records = copy_again(&step);
            let [record] = &records[..] else {
                panic!("one record: {records:?}");
            };
            assert!(record.starts_with("cannot copy static file "), "{record}");
            assert!(!later.iter().any(|path| path.exists()), "{name}");
        }
    }

    /// A copied file that is already there is left alone, a rendered one is
    /// always written.
    #[test]
    fn an_unaltered_read_only_file_is_a_record_only_if_rendered() {
        let (_dir, step) = default_build();
        let dir = step.build().outdir.join("_static");
        let rendered = [
            "alabaster.css",
            "basic.css",
            "documentation_options.js",
            "language_data.js",
        ];
        let writable = std::fs::metadata(dir.join("basic.css"))
            .unwrap()
            .permissions();
        let mut read_only = writable.clone();
        read_only.set_readonly(true);
        let mut copied = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            if name != "pygments.css" && !rendered.contains(&name) {
                std::fs::set_permissions(&path, read_only.clone()).unwrap();
                copied.push(path);
            }
        }
        assert_eq!(copied.len(), 10);
        assert_eq!(copy_again(&step), [""; 0]);

        // A superuser can write a read-only file: there is nothing to see.
        let probe = std::fs::OpenOptions::new().append(true).open(&copied[0]);
        if probe.is_err() {
            let path = dir.join("basic.css");
            std::fs::set_permissions(&path, read_only).unwrap();
            let records = copy_again(&step);
            assert_eq!(records.len(), 1, "{records:?}");
            assert!(records[0].contains("basic.css.jinja: "), "{}", records[0]);
            copied.push(path);
        }
        // Windows does not delete a read-only file.
        for path in copied {
            std::fs::set_permissions(path, writable.clone()).unwrap();
        }
    }

    #[test]
    fn an_altered_file_is_written_again_and_every_checksum_recorded() {
        let (_dir, step) = default_build();
        let build = step.build();
        let path = build.outdir.join("_static").join("doctools.js");
        let bytes = std::fs::read(&path).unwrap();
        let mut altered = bytes.clone();
        altered[0] ^= 1;
        for content in [altered, b"old".to_vec()] {
            std::fs::write(&path, content).unwrap();
            assert_eq!(copy_again(&step), [""; 0]);
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }

        // The write that is skipped records the checksum too.
        build.checksums.record("_static/doctools.js", b"old");
        let old = build.checksums.of("_static/doctools.js").unwrap();
        assert_eq!(copy_again(&step), [""; 0]);
        assert_ne!(build.checksums.of("_static/doctools.js").unwrap(), old);
    }
}
