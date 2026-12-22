//! The HTML writer of `sphinx-build -b html`: the ports of Sphinx's
//! `StandaloneHTMLBuilder` and of the pieces it is built from, each pinned
//! against Sphinx 9.1.0.

pub(crate) mod assets;
pub(crate) mod config;
pub(crate) mod context;
pub(crate) mod entities;
pub(crate) mod jinja;
pub(crate) mod pytext;
pub(crate) mod theme;
pub(crate) mod uri;

/// Prints a NOTICE to stderr, which is outside the warning stream: `-w`
/// does not hold it and `-W` does not count it. A closed stderr loses it.
#[allow(dead_code)] // 5b-T12b
pub(crate) fn notice(text: &str) {
    use std::io::Write as _;
    let _ = std::io::stderr().write_all(format!("NOTICE: {text}\n").as_bytes());
}
