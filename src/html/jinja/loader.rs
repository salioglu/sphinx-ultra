//! Where Sphinx finds a template: the loader chain of
//! `sphinx/jinja2glue.py:120-158`, `:166-198` and `:238-252`, over the
//! user's `templates_path` and the embedded themes.

use std::fs;
use std::path::{Path, PathBuf};

use super::preprocess::{block_macro_names, extends_target, Extends};
use super::{LoadError, TemplateSource, TemplateText};
use crate::html::theme::VENDORED_THEMES;
use crate::vendored;

pub(crate) struct SphinxLoader {
    templates_path: Vec<PathBuf>,
    theme_dirs: Vec<&'static str>,
}

impl SphinxLoader {
    /// `templates_path` holds absolute directories in configuration order,
    /// `theme_dirs` directories below `vendor/`, the theme before those it
    /// inherits from. A directory is first read when a template is looked up.
    pub(crate) fn new(templates_path: Vec<PathBuf>, theme_dirs: Vec<&'static str>) -> SphinxLoader {
        SphinxLoader {
            templates_path,
            theme_dirs,
        }
    }

    fn find(&self, name: &str) -> Result<Option<String>, LoadError> {
        let (templates_path, name) = match name.strip_prefix('!') {
            Some(name) => (&[][..], name),
            None => (self.templates_path.as_slice(), name),
        };
        let legacy = name.strip_suffix(".jinja").map(|stem| format!("{stem}_t"));
        let spellings = || [Some(name), legacy.as_deref()].into_iter().flatten();

        for dir in templates_path {
            for spelling in spellings() {
                let path = dir.join(spelling);
                if path.is_file() {
                    return read(&path).map(Some);
                }
            }
        }
        for dir in &self.theme_dirs {
            for spelling in spellings() {
                if let Some(text) = vendored::text(&format!("{dir}/{spelling}")) {
                    return Ok(Some(text.to_string()));
                }
            }
        }
        for dir in &self.theme_dirs {
            for spelling in spellings() {
                if let Some(text) = below_parent(dir, spelling) {
                    return Ok(Some(text.to_string()));
                }
            }
        }
        Ok(None)
    }
}

impl TemplateSource for SphinxLoader {
    fn load(&self, name: &str) -> Result<Option<TemplateText>, LoadError> {
        Ok(self.find(name)?.map(|text| TemplateText {
            block_macros: self.inherited_block_macros(name, &text),
            text,
        }))
    }

    /// Those of the nearest parent first.
    fn inherited_block_macros(&self, name: &str, text: &str) -> Vec<String> {
        let mut macros: Vec<String> = Vec::new();
        let mut visited = vec![name.to_string()];
        let mut target = extends_target(text);
        while let Extends::Literal(parent) = target {
            if visited.contains(&parent) {
                break;
            }
            // The render reports a parent that is missing or unreadable.
            let Ok(Some(text)) = self.find(&parent) else {
                break;
            };
            for name in block_macro_names(&text) {
                if !macros.contains(&name) {
                    macros.push(name);
                }
            }
            visited.push(parent);
            target = extends_target(&text);
        }
        macros
    }
}

fn read(path: &Path) -> Result<String, LoadError> {
    let failed = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
    let bytes = fs::read(path).map_err(|error| LoadError::Unreadable(failed(&error)))?;
    String::from_utf8(bytes).map_err(|error| LoadError::NotUtf8(failed(&error)))
}

/// The file `name` names from the parent of the theme directory `dir`. Sphinx
/// also searches the parents of the theme directories, which is how
/// alabaster's `{% extends "basic/layout.html" %}` finds its parent. A
/// template of a theme of Sphinx's that is not embedded (`classic/layout.html`)
/// or a name with `..` is not found here, where Sphinx finds it: a recorded
/// divergence, row 39 of the design's table of template constructs.
fn below_parent(dir: &str, name: &str) -> Option<&'static str> {
    let (theme, _) = VENDORED_THEMES.iter().find(|(_, path)| *path == dir)?;
    let name = name.strip_prefix(theme)?.strip_prefix('/')?;
    vendored::text(&format!("{dir}/{name}"))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::html::jinja::{CompatEnv, TemplateFailure, UNREACHABLE_BLOCK};

    const ALABASTER: &str = "alabaster-1.0.0";
    const BASIC: &str = "sphinx-9.1.0/themes/basic";

    fn write(dir: &Path, name: &str, contents: impl AsRef<[u8]>) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(name), contents).unwrap();
    }

    fn text(loader: &SphinxLoader, name: &str) -> Option<String> {
        loader.load(name).unwrap().map(|template| template.text)
    }

    #[test]
    fn loader_follows_sphinx_chain() {
        let root = tempfile::tempdir().unwrap();
        let [missing, first, second] =
            ["missing", "first", "second"].map(|name| root.path().join(name));
        write(&first, "layout.html", "first layout");
        write(&second, "layout.html", "second layout");
        write(&second, "only.html", "second only");
        write(&first, "legacy_t", "legacy");
        write(&first, "binary.html", b"\xFF\xFE\x00");
        write(&first.join("sub"), "inner.html", "inner");
        let templates_path = vec![missing, first.clone(), second];

        let loader = SphinxLoader::new(templates_path.clone(), vec![ALABASTER, BASIC]);
        let own = |text: &str| Some(text.to_string());
        let vendored = |path: &str| Some(vendored::text(path).unwrap().to_string());
        for (name, expected) in [
            ("layout.html", own("first layout")),
            ("only.html", own("second only")),
            ("sub/inner.html", own("inner")),
            ("legacy.jinja", own("legacy")),
            ("!layout.html", vendored("alabaster-1.0.0/layout.html")),
            ("relations.html", vendored("alabaster-1.0.0/relations.html")),
            (
                "!relations.html",
                vendored("alabaster-1.0.0/relations.html"),
            ),
            (
                "alabaster/layout.html",
                vendored("alabaster-1.0.0/layout.html"),
            ),
            (
                "basic/layout.html",
                vendored("sphinx-9.1.0/themes/basic/layout.html"),
            ),
            (
                "static/alabaster.css.jinja",
                vendored("alabaster-1.0.0/static/alabaster.css_t"),
            ),
            // Neither a path below `vendor/` nor the other way round of the
            // legacy suffix is a template name of Sphinx.
            ("sphinx-9.1.0/themes/basic/layout.html", None),
            ("static/basic.css_t", None),
            ("!only.html", None),
            ("nope.html", None),
            // Sphinx finds these two.
            ("classic/layout.html", None),
            ("../basic/searchfield.html", None),
        ] {
            assert_eq!(text(&loader, name), expected, "{name}");
        }
        let Err(LoadError::NotUtf8(error)) = loader.load("binary.html") else {
            panic!("no text is found in binary.html");
        };
        assert!(error.contains("invalid utf-8"), "{error}");

        write(&first, "legacy.jinja", "current");
        assert_eq!(text(&loader, "legacy.jinja"), own("current"));

        let loader = SphinxLoader::new(templates_path, vec![BASIC]);
        for name in ["relations.html", "!relations.html"] {
            let expected = vendored("sphinx-9.1.0/themes/basic/relations.html");
            assert_eq!(text(&loader, name), expected, "{name}");
        }
    }

    #[test]
    fn loader_collects_block_macros_of_a_literal_extends_chain() {
        let block_macros =
            |loader: &SphinxLoader, name: &str| loader.load(name).unwrap().unwrap().block_macros;

        let theme = SphinxLoader::new(Vec::new(), vec![ALABASTER, BASIC]);
        assert_eq!(block_macros(&theme, "page.html"), ["relbar", "sidebar"]);
        assert_eq!(
            block_macros(&theme, "basic/layout.html"),
            Vec::<String>::new()
        );

        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("first");
        for (name, contents) in [
            (
                "base.html",
                "{% macro box() %}[{% block inner %}base{% endblock %}]{% endmacro %}\
                 <{% block c %}{% endblock %}>",
            ),
            (
                "child.html",
                "{% extends \"base.html\" %}{% block c %}{{ box() }}{% endblock %}\
                 {% block inner %}child{% endblock %}",
            ),
            (
                "computed.html",
                "{% extends parent %}{% block c %}{{ box() }}{% endblock %}",
            ),
            ("itself.html", "{% extends \"itself.html\" %}"),
        ] {
            write(&first, name, contents);
        }
        let loader = || SphinxLoader::new(vec![first.clone()], vec![ALABASTER, BASIC]);
        assert_eq!(block_macros(&loader(), "child.html"), ["box"]);
        assert_eq!(
            block_macros(&loader(), "computed.html"),
            Vec::<String>::new()
        );
        assert_eq!(block_macros(&loader(), "itself.html"), Vec::<String>::new());

        let env = CompatEnv::new(Arc::new(loader()));
        let context = minijinja::context! { parent => "base.html" };
        let rendered = env.render("child.html", context.clone()).unwrap();
        assert_eq!(rendered.text, "<[child]>");
        let error = env.render("computed.html", context).unwrap_err();
        assert_eq!(error.kind, TemplateFailure::LayerOnly);
        assert_eq!(error.construct, UNREACHABLE_BLOCK);
        assert_eq!(
            (error.template.as_str(), error.line),
            ("computed.html", Some(1))
        );
    }
}
