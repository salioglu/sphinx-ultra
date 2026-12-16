//! The parse options of a case of the sphinx snippet corpus
//! (`tools/gen_sphinx_fixture.py`), shared by its two consumers,
//! tests/sphinx_doctree_differential.rs and
//! tests/sphinx_smartquotes_differential.rs: the case read as the snippet
//! harness reads it (`<snippet>`, Sphinx mode, docname `index`), under the
//! configuration its `conf` dict — the confoverrides the generator applied
//! for the case — sets.
//!
//! Every key maps through the crate's own mappers, onto the py-domain
//! configuration ([`PySigConfig::apply_conf_key`]) or the read
//! configuration ([`ReadConfig::apply_conf_key`]), or is one of two named
//! lists: the keys only the HTML writer reads ([`WRITE_ONLY_CONF_KEYS`],
//! accepted and mapped onto nothing) and the keys the read settings take
//! from the build configuration ([`READ_SETTINGS_CONF_KEYS`], handed over
//! by [`snippet_conf_values`]). A key none of them knows is an error, so a
//! generator-side conf addition fails here instead of silently parsing
//! under defaults (serde ignores unknown struct fields).
//!
//! [`KNOWN_SNIPPET_READ_GAPS`] lists the cases whose read is not Sphinx's
//! yet; both consumers apply it.

use std::collections::BTreeMap;

use sphinx_ultra::py::PySigConfig;
use sphinx_ultra::rst::{ParseOptions, ReadConfig};

/// The conf keys of the snippet corpus that only the HTML writer reads: accepted, mapped onto nothing.
const WRITE_ONLY_CONF_KEYS: [&str; 16] = [
    "copyright",
    "highlight_options",
    "html_baseurl",
    "html_codeblock_linenos_style",
    "html_compact_lists",
    "html_favicon",
    "html_logo",
    "html_permalinks",
    "html_show_copyright",
    "html_show_sourcelink",
    "html_show_sphinx",
    "html_sidebars",
    "html_theme",
    "html_theme_options",
    "html_title",
    "pygments_style",
];
/// The conf keys `ReadSettings::from_config` reads from `BuildConfig::conf_values`. Empty until 5b-T1d.
const READ_SETTINGS_CONF_KEYS: &[&str] = &[];

/// The entries of `conf` whose key is in READ_SETTINGS_CONF_KEYS.
pub fn snippet_conf_values(
    conf: &BTreeMap<String, serde_json::Value>,
) -> BTreeMap<String, serde_json::Value> {
    conf.iter()
        .filter(|(key, _)| READ_SETTINGS_CONF_KEYS.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// Cases of sphinx_doctree_differential.json whose read is not Sphinx's yet: (case, "<cause>: <owner>").
#[rustfmt::skip]
pub const KNOWN_SNIPPET_READ_GAPS: &[(&str, &str)] = &[
    ("sx_writer.compact_lists_off_refonly", "RefOnlyBulletListTransform inert: 5b-T1d"),
    ("sx_writer.permalinks_off", "toctree self entry dropped without a document set: 5b-T1c"),
];

/// The parse options of a snippet case whose `conf` is `conf`, or the
/// error naming the first key (or value shape) no mapper understands and
/// neither list names.
pub fn snippet_parse_options(
    conf: &BTreeMap<String, serde_json::Value>,
) -> Result<ParseOptions, String> {
    let mut py = PySigConfig::default();
    let mut read = ReadConfig::default();
    for (key, value) in conf {
        if !py.apply_conf_key(key, value)?
            && !read.apply_conf_key(key, value)?
            && !WRITE_ONLY_CONF_KEYS.contains(&key.as_str())
            && !READ_SETTINGS_CONF_KEYS.contains(&key.as_str())
        {
            return Err(format!(
                "unmapped conf key {key:?}: teach tests/support/fixture_conf.rs about it \
                 (and the parse layer, if it reads it)"
            ));
        }
    }
    Ok(ParseOptions {
        source_path: "<snippet>".into(),
        sphinx: true,
        docname: "index".into(),
        py,
        read,
        ..ParseOptions::default()
    })
}
