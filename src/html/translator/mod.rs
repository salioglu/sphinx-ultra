//! The body writer: the port of docutils' `html5_polyglot` translator and of
//! Sphinx's `HTML5Translator` over it, pinned against Sphinx 9.1.0 and
//! docutils 0.22.4.
#![allow(dead_code)] // 5b-T18b: HtmlWriteStep::write_doc is the first caller of translate

pub(crate) mod attrs;
pub(crate) mod escape;
pub(crate) mod kinds;
pub(crate) mod tag;
