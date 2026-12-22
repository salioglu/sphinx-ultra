#![allow(dead_code)] // 5b-T12b: wired by this task's second commit

//! The files of `_static` and the extra files of the output directory
//! (`copy_static_files` and `copy_extra_files`,
//! `SP/sphinx/builders/html/__init__.py`).

use super::{HtmlBuild, HtmlError};
use crate::diagnostics::DiagnosticSink;
use crate::vendored;

/// The style sheet of the Pygments style, the search's stemmer files and the
/// static files of the theme.
pub(crate) fn copy_theme_static(
    _build: &HtmlBuild,
    _sink: &mut DiagnosticSink,
) -> Result<(), HtmlError> {
    // 5b-T12b2
    Ok(())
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
