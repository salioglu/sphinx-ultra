#![allow(dead_code)] // 5b-T12b2: render_static is the first caller of the template layer outside tests

//! The template layer: Sphinx's Jinja2 templates, the vendored themes' and
//! the user's, rendered by minijinja.

pub(crate) mod preprocess;
