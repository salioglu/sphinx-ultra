//! The write step of the HTML builder: what `StandaloneHTMLBuilder` does at
//! its `init`, before it writes the first page, for each page and after the
//! last (`SP/sphinx/builders/html/__init__.py`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use super::assets::{asset_lists, Checksums};
use super::config::{math_renderer, pygments_style, DomainIndices, HtmlConfig, StyleChoice};
use super::context::{global_context, last_updated, DateCrash, DomainIndexLink, GlobalInputs};
use super::jinja::loader::SphinxLoader;
use super::jinja::CompatEnv;
use super::pytext::PyLiteral;
use super::static_files::{copy_extra_files, copy_project_static, copy_theme_static};
use super::theme::{load_theme, no_theme_message, theme_not_rendered, Theme, ThemeLookup};
use super::uri::UriPolicy;
use super::{notice, theme_error, HtmlBuild, HtmlError};
use crate::builder::BuilderKind;
use crate::config::{literal_of_json, BuildConfig};
use crate::diagnostics::{Category, Diagnostic, DiagnosticSink, Location, Severity};
use crate::doctree::Doctree;
use crate::env::genindex::IndexGroup;
use crate::env::py_domain::{generate_modindex, PyModindex};
use crate::env::BuildEnvironment;
use crate::error::ConfigError;
use crate::pydate::Clock;
use crate::read::ReadSettings;
use crate::utils::py_repr_str;

pub(crate) struct BuildDirs {
    pub(crate) srcdir: PathBuf,
    /// The directory the paths of the configuration are relative to.
    pub(crate) confdir: PathBuf,
    pub(crate) outdir: PathBuf,
}

/// A document to write.
#[allow(dead_code)] // 5b-T16b
pub(crate) struct PageInput<'a> {
    pub(crate) docname: &'a str,
    pub(crate) source_path: &'a Path,
    /// Resolved for this builder.
    pub(crate) doctree: &'a Doctree,
    pub(crate) env: &'a BuildEnvironment,
}

/// What the pages after the documents are made of.
#[allow(dead_code)] // 5b-T17
pub(crate) struct FinishInput<'a> {
    pub(crate) env: &'a BuildEnvironment,
    pub(crate) genindex: &'a [IndexGroup],
    pub(crate) py_modindex: &'a PyModindex,
}

/// The entry points of one HTML build, called in the order they stand here.
pub(crate) struct HtmlWriteStep {
    config: HtmlConfig,
    dirs: BuildDirs,
    theme: Theme,
    modindex_common_prefix: Vec<String>,
    build: OnceLock<HtmlBuild>,
}

impl HtmlWriteStep {
    /// `StandaloneHTMLBuilder.init` (`:162-185`): the theme, the template
    /// bridge, the Pygments style, then the math renderer, the first error
    /// ending the build. It reads the configuration only.
    pub(crate) fn init(config: &BuildConfig, dirs: BuildDirs) -> Result<HtmlWriteStep, HtmlError> {
        let view = HtmlConfig::new(config, &dirs.confdir);
        let value = |name: &str| config.conf_values.get(name).map(literal_of_json);

        let name = &view.html_theme;
        let lookup = load_theme(name);
        if !matches!(lookup, ThemeLookup::Found(_)) {
            notice(&theme_not_rendered(name));
        }
        let theme = match lookup {
            ThemeLookup::Found(theme) => theme,
            ThemeLookup::Unknown => return Err(theme_error(no_theme_message(name)).into()),
            ThemeLookup::NotPorted => {
                return Err(HtmlError::Config(ConfigError(format!(
                    "html_theme {} is a theme Sphinx 9.1.0 ships that sphinx-ultra has not \
                     ported: sphinx-ultra renders 'alabaster' and 'basic'",
                    py_repr_str(name)
                ))))
            }
        };
        if value("html_theme_path").is_some_and(|path| path.is_truthy()) {
            notice(&format!(
                "html_theme_path is not read by sphinx-ultra: the theme {} is built in",
                py_repr_str(&theme.name)
            ));
        }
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
        if let Some(text) = renderer.map_err(ConfigError)? {
            notice(&text);
        }
        Ok(HtmlWriteStep {
            config: view,
            dirs,
            theme,
            modindex_common_prefix: config.modindex_common_prefix.clone(),
            build: OnceLock::new(),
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
            theme: self.theme.clone(),
            theme_options,
            templates: CompatEnv::new(Arc::new(loader)),
            uris: UriPolicy::new(BuilderKind::Html),
            assets,
            global,
            checksums: Checksums::new(outdir),
            srcdir: srcdir.clone(),
            confdir: confdir.clone(),
            outdir: outdir.clone(),
            config,
        };
        assert!(self.build.set(build).is_ok(), "prepare runs once");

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
        let build = self.build();
        copy_download_files(build, env, sink)?;
        copy_theme_static(build, sink)?;
        copy_project_static(build, sink)?;
        copy_extra_files(build, sink)
    }

    /// `write_doc` (`:650-665`).
    pub(crate) fn write_doc(
        &self,
        _page: &PageInput<'_>,
        _sink: &mut DiagnosticSink,
    ) -> Result<(), HtmlError> {
        // 5b-T18b
        Ok(())
    }

    /// `finish` (`:675-683`).
    pub(crate) fn finish(
        &self,
        _input: &FinishInput<'_>,
        _sink: &mut DiagnosticSink,
    ) -> Result<(), HtmlError> {
        // 5b-T17
        Ok(())
    }

    /// What [`Self::prepare`] made.
    ///
    /// # Panics
    ///
    /// Before `prepare` has run to its end.
    pub(crate) fn build(&self) -> &HtmlBuild {
        self.build.get().expect("prepare has run")
    }
}

/// `copy_download_files` (`:786-810`).
fn copy_download_files(
    _build: &HtmlBuild,
    _env: &BuildEnvironment,
    _sink: &mut DiagnosticSink,
) -> Result<(), HtmlError> {
    // 5b-T26
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::context::test_config;
    use crate::html::jinja::globals::py_str_value;
    use crate::html::theme::SPHINX_ONLY_THEMES;
    use crate::pydate::FixedClock;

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

    fn clock() -> FixedClock {
        FixedClock(chrono::DateTime::parse_from_rfc3339("2030-06-01T12:00:00+00:00").unwrap())
    }

    /// `prepare` over an empty environment, with the records it leaves.
    fn prepare(step: &HtmlWriteStep) -> (Result<(), HtmlError>, Vec<Diagnostic>) {
        let mut sink = DiagnosticSink::default();
        let result = step.prepare(&BuildEnvironment::default(), &clock(), &mut sink);
        (result, sink.into_ordered())
    }

    fn entries(dir: &Path) -> Vec<String> {
        let entries = std::fs::read_dir(dir).unwrap();
        entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    // oracle: `S5b/design/revision_probe.out` ("last_updated %W", "language
    // xx + last_updated").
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

    /// `last_updated` takes the date of `SOURCE_DATE_EPOCH` where the
    /// variable is set, and the clock's where it is not.
    #[test]
    fn prepare_dates_the_build() {
        let (_dir, config, dirs) = project("html_last_updated_fmt = '%Y'\n");
        let step = HtmlWriteStep::init(&config, dirs).unwrap();
        prepare(&step).0.unwrap();
        let expected = match std::env::var("SOURCE_DATE_EPOCH") {
            Err(_) => "2030".to_string(),
            Ok(epoch) => chrono::DateTime::from_timestamp(epoch.parse().unwrap(), 0)
                .unwrap()
                .format("%Y")
                .to_string(),
        };
        let global = &step.build().global;
        assert_eq!(py_str_value(global.get("last_updated").unwrap()), expected);
    }

    // oracle: the order and the texts, `S5b/plan5b1/probes/ws_init_probe.out`;
    // the bridge and the unported themes are this crate's own errors.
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
            "html_theme = 'nosuchtheme'\n",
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
            "no theme named 'nosuchtheme' found (missing theme.toml?)"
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

        for name in SPHINX_ONLY_THEMES {
            assert_eq!(
                config_error(&format!("html_theme = '{name}'\n")),
                format!(
                    "html_theme '{name}' is a theme Sphinx 9.1.0 ships that sphinx-ultra has not \
                     ported: sphinx-ultra renders 'alabaster' and 'basic'"
                )
            );
        }
    }
}
