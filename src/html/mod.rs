//! The HTML writer of `sphinx-build -b html`: the ports of Sphinx's
//! `StandaloneHTMLBuilder` and of the pieces it is built from, each pinned
//! against Sphinx 9.1.0.

pub(crate) mod assets;
pub(crate) mod builder;
pub(crate) mod config;
pub(crate) mod context;
pub(crate) mod entities;
pub(crate) mod imagesize;
pub(crate) mod indices;
pub(crate) mod jinja;
pub(crate) mod mime;
pub(crate) mod page;
pub(crate) mod pytext;
pub(crate) mod static_files;
pub(crate) mod theme;
pub(crate) mod translator;
pub(crate) mod uri;

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use crate::env::toctree::Relation;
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

/// Sphinx's `ThemeError` around a failed page render
/// (`SP/sphinx/builders/html/__init__.py:1234-1238`), whose message has two
/// lines: the second is indented as [`SphinxCrash::report`] indents the
/// first. It wraps an exception Sphinx does not expect.
pub(crate) fn render_error(pagename: &str, reason: &str) -> SphinxCrash {
    let message =
        format!("An error happened in rendering the page {pagename}.\n    Reason: {reason}");
    SphinxCrash {
        category: Some("Theme error"),
        ..SphinxCrash::python("sphinx.errors.ThemeError", message, LogLocation::None)
    }
}

/// What the render of every page reads, made once by
/// [`builder::HtmlWriteStep::prepare`].
pub(crate) struct HtmlBuild {
    pub(crate) config: HtmlConfig,
    pub(crate) writer: WriterConfig,
    pub(crate) theme: Theme,
    /// The configured `html_theme` when it is not built in and the build
    /// renders with [`theme::FALLBACK_THEME`].
    pub(crate) unbuilt_theme: Option<String>,
    pub(crate) templates: CompatEnv,
    pub(crate) uris: UriPolicy,
    pub(crate) assets: AssetLists,
    /// Whether Sphinx's math renderer for this build is not MathJax
    /// ([`config::math_renderer`]). Math is written for MathJax all the
    /// same.
    pub(crate) other_math_renderer: bool,
    pub(crate) global: Context,
    pub(crate) checksums: Checksums,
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
    /// `env.collect_relations()` (`SP/sphinx/builders/html/__init__.py:492`):
    /// the parent, the previous and the next document of every document the
    /// root document reaches through toctrees. The others have no entry.
    #[allow(dead_code)] // 5b-T28
    pub(crate) relations: BTreeMap<String, Relation>,
    /// The NOTICE texts of the copies and the pages printed so far.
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

/// The stack a template render and a doctree walk run on.
pub(crate) const RENDER_STACK: usize = 16 * 1024 * 1024;

/// Runs `body` on a thread of its own with a stack of [`RENDER_STACK`] and
/// returns what it returns; a panic of `body` goes on in the caller. If the
/// thread cannot be started, `body` runs on the calling thread.
pub(crate) fn on_render_stack<T: Send>(body: impl FnOnce() -> T + Send) -> T {
    // Stays here when no thread takes it.
    let mut body = Some(body);
    let returned = std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .name("html-render".to_string())
            .stack_size(RENDER_STACK);
        let thread = thread.spawn_scoped(scope, || body.take().map(|body| body()));
        thread.ok().map(|thread| thread.join())
    });
    match returned {
        Some(Ok(value)) => value,
        Some(Err(panic)) => std::panic::resume_unwind(panic),
        None => body.take().map(|body| body()),
    }
    .expect("the body runs once")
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
    fn on_render_stack_returns_and_borrows() {
        let mut text = String::from("a");
        let len = on_render_stack(|| {
            text.push('b');
            text.len()
        });
        assert_eq!((len, text.as_str()), (2, "ab"));

        // A thread of 2 MiB overflows.
        #[inline(never)]
        fn recurse(depth: usize) -> usize {
            let local = [1u8; 512];
            let below = if depth == 0 { 0 } else { recurse(depth - 1) };
            below + usize::from(std::hint::black_box(&local)[depth % 512])
        }
        assert_eq!(on_render_stack(|| recurse(20_000)), 20_001);

        let panic = std::panic::catch_unwind(|| on_render_stack(|| panic!("boom")));
        assert_eq!(panic.unwrap_err().downcast_ref::<&str>(), Some(&"boom"));
    }

    #[test]
    fn html_build_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<HtmlBuild>();
        assert_send_sync::<WriterConfig>();
    }
}
