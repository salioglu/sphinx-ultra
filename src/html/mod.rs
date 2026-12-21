//! The HTML writer of `sphinx-build -b html`: the ports of Sphinx's
//! `StandaloneHTMLBuilder` and of the pieces it is built from, each pinned
//! against Sphinx 9.1.0.

pub(crate) mod entities;
pub(crate) mod jinja;
pub(crate) mod pytext;
pub(crate) mod theme;
pub(crate) mod uri;
