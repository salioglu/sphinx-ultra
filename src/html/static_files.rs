//! The files of `_static` and the extra files of the output directory
//! (`copy_static_files` and `copy_extra_files`,
//! `SP/sphinx/builders/html/__init__.py`).

use std::path::PathBuf;

use super::config::{pygments_style, StyleChoice};
use super::context::Context;
use super::jinja::TemplateError;
use super::{notice, HtmlBuild, HtmlError};
use crate::diagnostics::{Category, Diagnostic, DiagnosticSink, Location, Severity};
use crate::search::ENGLISH_STOPWORDS;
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
                    let text = render_static(build, source, &context, sink)?;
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
    let path = output_path(build, relpath);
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
    let path = output_path(build, relpath);
    // As `filecmp.cmp`: the file is read only if the size is the same.
    let same_size = std::fs::metadata(&path)
        .is_ok_and(|found| found.is_file() && found.len() == bytes.len() as u64);
    if same_size && std::fs::read(&path)? == bytes {
        build.checksums.record(relpath, bytes);
        return Ok(());
    }
    write_output(build, relpath, bytes)
}

fn output_path(build: &HtmlBuild, relpath: &str) -> PathBuf {
    build.outdir.join(relpath.split('/').collect::<PathBuf>())
}

/// Renders the text of a static template. What its `warning()` calls say is
/// recorded, and what renders with a documented difference is a NOTICE.
pub(crate) fn render_static(
    build: &HtmlBuild,
    source: &str,
    context: &Context,
    sink: &mut DiagnosticSink,
) -> Result<String, TemplateError> {
    let rendered = build.templates.render_string(source, context.to_value())?;
    for message in rendered.warnings {
        sink.push_next(warning(message));
    }
    for text in &rendered.notices {
        notice(text);
    }
    Ok(rendered.text)
}

/// A record with neither a location nor a type.
fn warning(message: String) -> Diagnostic {
    Diagnostic {
        location: Location::None,
        severity: Severity::Warning,
        message,
        category: Category::None,
    }
}

/// The files of `html_static_path`, then the logo and the favicon.
pub(crate) fn copy_project_static(
    _build: &HtmlBuild,
    _sink: &mut DiagnosticSink,
) -> Result<(), HtmlError> {
    // 5b-T12c
    Ok(())
}

/// The files of `html_extra_path`.
pub(crate) fn copy_extra_files(
    _build: &HtmlBuild,
    _sink: &mut DiagnosticSink,
) -> Result<(), HtmlError> {
    // 5b-T12c
    Ok(())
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
        let text = render_static(step.build(), source, &context, &mut sink).unwrap();
        assert_eq!(text, "ax");
        let expected = ["first", "second"].map(|message| warning(message.to_string()));
        assert_eq!(sink.into_ordered(), expected);

        let mut sink = DiagnosticSink::default();
        let error = render_static(step.build(), "{% if %}", &context, &mut sink).unwrap_err();
        assert_eq!(error.template, "<string>");
        assert!(sink.into_ordered().is_empty());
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
