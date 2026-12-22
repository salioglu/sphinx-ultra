//! The files of `_static` and the extra files of the output directory
//! (`copy_static_files` and `copy_extra_files`,
//! `SP/sphinx/builders/html/__init__.py`).

use std::borrow::Cow;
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
/// replace them. A file that cannot be written ends the copy with a record.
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
    let mut files: Vec<(&str, Cow<'static, [u8]>)> = vec![("pygments.css", css.into())];
    let scripts = "sphinx-9.1.0/search/non-minified-js/";
    let context = static_context(&build.global);
    let theme_dirs = build.theme.dirs.iter().rev();
    let dirs = theme_dirs.map(|dir| format!("{dir}/static/"));
    for dir in std::iter::once(scripts.to_string()).chain(dirs) {
        for file in vendored::under(&dir) {
            let name = &file.path[dir.len()..];
            files.push(match template_basename(name) {
                Some(name) => {
                    let source = vendored::text(file.path).expect("a template is UTF-8");
                    let text = render_static(build, source, &context, sink)?;
                    (name, text.into_bytes().into())
                }
                None => (name, file.bytes.into()),
            });
        }
    }

    let mut files = files.iter();
    let written =
        files.try_for_each(|(name, bytes)| write_output(build, &format!("_static/{name}"), bytes));
    if let Err(error) = written {
        sink.push_next(warning(format!("cannot copy static file {error}")));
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
    let path = build.outdir.join(relpath.split('/').collect::<PathBuf>());
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, bytes)?;
    build.checksums.record(relpath, bytes);
    Ok(())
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
}
