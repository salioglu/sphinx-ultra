//! The HTML writer of `sphinx-build -b html`: the ports of Sphinx's
//! `StandaloneHTMLBuilder` and of the pieces it is built from, each pinned
//! against Sphinx 9.1.0.

pub(crate) mod assets;
pub(crate) mod builder;
pub(crate) mod config;
pub(crate) mod context;
pub(crate) mod entities;
pub(crate) mod jinja;
pub(crate) mod page;
pub(crate) mod pytext;
pub(crate) mod static_files;
pub(crate) mod theme;
pub(crate) mod translator;
pub(crate) mod uri;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use crate::env::BuildEnvironment;
use crate::error::ConfigError;
use crate::rst::{LogLocation, SphinxCrash};
use crate::transforms::tags::Tags;
use assets::{AssetLists, Checksums};
use config::{HtmlConfig, WriterConfig};
use context::Context;
use jinja::{CompatEnv, TemplateError};
use theme::Theme;
use uri::UriPolicy;

/// What ends an HTML build. It does not implement [`std::error::Error`]:
/// its conversion to [`anyhow::Error`] is the value inside, which `main`
/// looks for.
#[derive(Debug)]
pub(crate) enum HtmlError {
    /// An error or a crash Sphinx 9.1.0 has on this input.
    Crash(SphinxCrash),
    /// A `ConfigError` of Sphinx's once the configuration is loaded, or an
    /// error of this crate's own.
    Config(ConfigError),
}

impl From<SphinxCrash> for HtmlError {
    fn from(crash: SphinxCrash) -> HtmlError {
        HtmlError::Crash(crash)
    }
}

impl From<ConfigError> for HtmlError {
    fn from(error: ConfigError) -> HtmlError {
        HtmlError::Config(error)
    }
}

impl From<TemplateError> for HtmlError {
    fn from(error: TemplateError) -> HtmlError {
        HtmlError::Config(ConfigError(error.message()))
    }
}

impl From<HtmlError> for anyhow::Error {
    fn from(error: HtmlError) -> anyhow::Error {
        match error {
            HtmlError::Crash(crash) => crash.into(),
            HtmlError::Config(error) => error.into(),
        }
    }
}

/// `ThemeError(message)`, which Sphinx raises on purpose.
pub(crate) fn theme_error(message: String) -> SphinxCrash {
    SphinxCrash {
        category: Some("Theme error"),
        deliberate: true,
        ..SphinxCrash::python("sphinx.errors.ThemeError", message, LogLocation::None)
    }
}

/// What the render of every page reads, made once by
/// [`builder::HtmlWriteStep::prepare`].
pub(crate) struct HtmlBuild {
    pub(crate) config: HtmlConfig,
    #[allow(dead_code)] // 5b-T18b
    pub(crate) writer: WriterConfig,
    pub(crate) theme: Theme,
    pub(crate) templates: CompatEnv,
    pub(crate) uris: UriPolicy,
    pub(crate) assets: AssetLists,
    pub(crate) global: Context,
    pub(crate) checksums: Checksums,
    #[allow(dead_code)] // 5b-T18b
    pub(crate) srcdir: PathBuf,
    pub(crate) confdir: PathBuf,
    pub(crate) outdir: PathBuf,
    /// The `-t` tags and those of the HTML builder.
    #[allow(dead_code)] // 5b-T27
    pub(crate) tags: Tags,
    #[allow(dead_code)] // 5b-T28
    pub(crate) include_patterns: Vec<String>,
    /// What the environment knew of the documents and their toctrees when
    /// [`builder::HtmlWriteStep::prepare`] ran; its other fields are empty.
    /// The functions of a page's context read it: they outlive a borrow of
    /// the build's own.
    pub(crate) toc_env: BuildEnvironment,
    /// The NOTICE texts of the copies printed so far.
    pub(crate) notices: Mutex<HashSet<String>>,
}

impl HtmlBuild {
    /// Gives `text` to `notice`, unless this build has done so before.
    pub(crate) fn notice_once(&self, text: String, notice: &dyn Fn(&str)) {
        let mut printed = self.notices.lock().unwrap_or_else(PoisonError::into_inner);
        if !printed.contains(&text) {
            notice(&text);
            printed.insert(text);
        }
    }
}

/// Prints a NOTICE to stderr, which is outside the warning stream: `-w`
/// does not hold it and `-W` does not count it. A closed stderr loses it.
pub(crate) fn notice(text: &str) {
    let line = format!("NOTICE: {text}\n");
    // The test harness captures what the macro prints, and only that.
    #[cfg(test)]
    eprint!("{line}");
    #[cfg(not(test))]
    {
        use std::io::Write as _;
        let _ = std::io::stderr().write_all(line.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_errors_keep_their_report() {
        let crash = theme_error("x".into());
        assert_eq!(
            crash.report(),
            "\nTheme error!\n\n    sphinx.errors.ThemeError: x\n"
        );
        let error = anyhow::Error::from(HtmlError::Crash(crash.clone()));
        assert_eq!(error.downcast_ref::<SphinxCrash>(), Some(&crash));
        let error = anyhow::Error::from(HtmlError::Config(ConfigError("m".into())));
        let config_error = error.downcast_ref::<ConfigError>().unwrap();
        assert_eq!(config_error.to_string(), "m");
    }

    #[test]
    fn html_build_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<HtmlBuild>();
        assert_send_sync::<WriterConfig>();
    }
}
