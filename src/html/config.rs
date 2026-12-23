//! The configuration as the HTML writer reads it: [`HtmlConfig`], one view
//! of what `conf.py`, a `-D` or a configuration file set with Sphinx's
//! default for the rest, and [`CLASSIFICATION`], what this crate does with
//! each configuration value the HTML builder has. The defaults are pinned
//! against Sphinx 9.1.0 (`tests/fixtures/html_config_units.json`).

use std::path::{Path, PathBuf};

use super::pytext::{py_repr, py_str, PyLiteral};
use super::static_files::pygments_css;
use super::theme::Theme;
use crate::config::{literal_of_json, BuildConfig, ConfigInited, Setting};
use crate::pydate::Clock;
use crate::python_config::python_type_name;
use crate::rst::{LogLocation, SphinxCrash};
use crate::utils::{py_repr_str, resolve_path};
use crate::vendored;

/// What this crate does with a configuration value of Sphinx's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Support {
    /// The HTML writer follows it: a field of [`HtmlConfig`] holds it.
    Implemented,
    /// Accepted and ignored, with a NOTICE when it is set.
    Unsupported,
    /// A value other than the default is to end the build.
    BuildError,
    /// The read and resolve phases follow it, from [`BuildConfig`].
    ReadSide,
    /// Accepted: Sphinx's HTML builder does not read it either.
    Accepted,
    /// Left out with the domain or the theme that reads it.
    OutOfScope,
}

/// A row of [`CLASSIFICATION`].
pub(crate) struct ConfKey {
    pub(crate) name: &'static str,
    pub(crate) support: Support,
    /// Who prints the value's NOTICE, if it has one.
    pub(crate) notice_owner: Option<NoticeOwner>,
}

/// Who prints the NOTICE of a configuration value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoticeOwner {
    /// The configuration view, [`notices`].
    View,
    /// The write step's `init`, in [`super::builder`].
    Init,
}

const fn row(name: &'static str, support: Support, notice_owner: Option<NoticeOwner>) -> ConfKey {
    ConfKey {
        name,
        support,
        notice_owner,
    }
}

use NoticeOwner::{Init, View};
use Support::{Accepted, BuildError, Implemented, OutOfScope, ReadSide, Unsupported};

/// Every configuration value of the HTML builder's path.
pub(crate) const CLASSIFICATION: &[ConfKey] = &[
    row("html_theme", Implemented, None),
    row("html_theme_path", Unsupported, Some(Init)),
    row("html_theme_options", Implemented, None),
    row("html_title", Implemented, None),
    row("html_short_title", Implemented, None),
    row("html_style", Implemented, None),
    row("html_logo", Implemented, None),
    row("html_favicon", Implemented, None),
    row("html_css_files", Implemented, None),
    row("html_js_files", Implemented, None),
    row("html_static_path", Implemented, None),
    row("html_extra_path", Implemented, None),
    row("html_last_updated_fmt", Implemented, None),
    row("html_last_updated_use_utc", Implemented, None),
    row("html_sidebars", Implemented, None),
    row("html_additional_pages", Unsupported, Some(View)),
    row("html_domain_indices", Implemented, None),
    row("html_permalinks", Implemented, None),
    row("html_permalinks_icon", Implemented, None),
    row("html_use_index", Implemented, None),
    row("html_split_index", Unsupported, Some(View)),
    row("html_copy_source", Implemented, None),
    row("html_show_sourcelink", Implemented, None),
    row("html_sourcelink_suffix", Implemented, None),
    row("html_use_opensearch", Unsupported, Some(View)),
    row("html_file_suffix", Unsupported, Some(View)),
    row("html_link_suffix", Unsupported, Some(View)),
    row("html_show_copyright", Implemented, None),
    row("html_show_search_summary", Implemented, None),
    row("html_show_sphinx", Implemented, None),
    row("html_context", Implemented, Some(View)),
    row("html_output_encoding", Implemented, Some(Init)),
    row("html_compact_lists", Implemented, None),
    row("html_secnumber_suffix", Implemented, None),
    row("html_search_language", Unsupported, Some(View)),
    row("html_search_options", Unsupported, Some(View)),
    row("html_search_scorer", Unsupported, Some(View)),
    row("html_scaled_image_link", Implemented, None),
    row("html_baseurl", Implemented, None),
    row("html_codeblock_linenos_style", Implemented, None),
    row("html_math_renderer", Implemented, Some(Init)),
    row("html4_writer", BuildError, None),
    row("mathjax_path", Implemented, None),
    row("mathjax_options", Implemented, None),
    row("mathjax_inline", Implemented, None),
    row("mathjax_display", Implemented, None),
    row("mathjax_config", Unsupported, Some(View)),
    row("mathjax2_config", Unsupported, Some(View)),
    row("mathjax3_config", Implemented, None),
    row("mathjax4_config", Implemented, None),
    row("mathjax_config_path", Unsupported, Some(View)),
    row("project", Implemented, None),
    row("author", Accepted, None),
    row("project_copyright", Implemented, None),
    row("copyright", Implemented, None),
    row("version", Implemented, None),
    row("release", Implemented, None),
    row("language", Implemented, Some(View)),
    row("today", ReadSide, None),
    row("today_fmt", ReadSide, None),
    row("templates_path", Implemented, None),
    row("template_bridge", BuildError, None),
    row("pygments_style", Implemented, Some(Init)),
    row("highlight_language", ReadSide, None),
    row("highlight_options", Implemented, None),
    row("root_doc", Implemented, None),
    row("numfig", Implemented, None),
    row("numfig_format", Implemented, None),
    row("numfig_secnum_depth", ReadSide, None),
    row("math_number_all", ReadSide, None),
    row("math_eqref_format", ReadSide, None),
    row("math_numfig", Implemented, None),
    row("math_numsep", Implemented, None),
    row("smartquotes", ReadSide, None),
    row("smartquotes_action", ReadSide, None),
    row("smartquotes_excludes", ReadSide, None),
    row("trim_doctest_flags", ReadSide, None),
    row("trim_footnote_reference_space", Unsupported, Some(View)),
    row("strip_signature_backslash", ReadSide, None),
    row("add_function_parentheses", ReadSide, None),
    row("show_authors", Unsupported, Some(View)),
    row("toc_object_entries", ReadSide, None),
    row("toc_object_entries_show_parents", ReadSide, None),
    row("option_emphasise_placeholders", Unsupported, Some(View)),
    row("python_use_unqualified_type_names", ReadSide, None),
    row("python_maximum_signature_line_length", ReadSide, None),
    row(
        "python_trailing_comma_in_multi_line_signatures",
        ReadSide,
        None,
    ),
    row("python_display_short_literal_types", ReadSide, None),
    row("maximum_signature_line_length", ReadSide, None),
    row("c_maximum_signature_line_length", OutOfScope, None),
    row("cpp_maximum_signature_line_length", OutOfScope, None),
    row("javascript_maximum_signature_line_length", OutOfScope, None),
    // The further names section 3.3 of the design gives in prose.
    row("exclude_patterns", Implemented, None),
    row("locale_dirs", Unsupported, Some(View)),
    row("modindex_common_prefix", ReadSide, None),
    row("master_doc", Implemented, None),
    row("add_module_names", ReadSide, None),
    row("manpages_url", ReadSide, None),
    row("pygments_dark_style", OutOfScope, None),
];

/// The row of `name`.
pub(crate) fn classified(name: &str) -> Option<&'static ConfKey> {
    CLASSIFICATION.iter().find(|row| row.name == name)
}

/// Sphinx's default for a value of [`CLASSIFICATION`] or of the `html`
/// rebuild category (`Sphinx.add_config_value`, `Config.config_values`):
/// `numfig_format` with the entries `init_numfig_format` adds. `None` for a
/// default Sphinx computes from other values, and for any other name.
pub(crate) fn default_of(name: &str) -> Option<PyLiteral> {
    let text = |value: &str| PyLiteral::Str(value.to_string());
    let list = |items: &[&str]| PyLiteral::List(items.iter().map(|item| text(item)).collect());
    let dict = |items: &[(&str, PyLiteral)]| {
        PyLiteral::Dict(
            items
                .iter()
                .map(|(key, value)| (key.to_string(), value.clone()))
                .collect(),
        )
    };
    Some(match name {
        "html_theme" => text("alabaster"),
        "html_permalinks_icon" => text("¶"),
        "html_sourcelink_suffix" => text(".txt"),
        "html_output_encoding" => text("utf-8"),
        "html_secnumber_suffix" => text(". "),
        "html_codeblock_linenos_style" => text("inline"),
        "mathjax_path" => text("https://cdn.jsdelivr.net/npm/mathjax@4/tex-mml-chtml.js"),
        "project" => text("Project name not set"),
        "author" => text("Author name not set"),
        "language" => text("en"),
        "highlight_language" => text("default"),
        "math_numsep" => text("."),
        "smartquotes_action" => text("qDe"),
        "toc_object_entries_show_parents" => text("domain"),
        "master_doc" => text("index"),
        "qthelp_theme" => text("nonav"),
        "html_use_opensearch"
        | "html_search_scorer"
        | "html_baseurl"
        | "mathjax_config_path"
        | "project_copyright"
        | "version"
        | "release"
        | "today" => text(""),
        "html_domain_indices"
        | "html_permalinks"
        | "html_use_index"
        | "html_copy_source"
        | "html_show_sourcelink"
        | "html_show_copyright"
        | "html_show_search_summary"
        | "html_show_sphinx"
        | "html_compact_lists"
        | "html_scaled_image_link"
        | "math_numfig"
        | "smartquotes"
        | "trim_doctest_flags"
        | "add_function_parentheses"
        | "toc_object_entries"
        | "python_trailing_comma_in_multi_line_signatures"
        | "add_module_names" => PyLiteral::Bool(true),
        "html_last_updated_use_utc"
        | "html_split_index"
        | "html4_writer"
        | "numfig"
        | "math_number_all"
        | "trim_footnote_reference_space"
        | "strip_signature_backslash"
        | "show_authors"
        | "option_emphasise_placeholders"
        | "python_use_unqualified_type_names"
        | "python_display_short_literal_types" => PyLiteral::Bool(false),
        "numfig_secnum_depth" => PyLiteral::Int(1),
        "html_style"
        | "html_logo"
        | "html_favicon"
        | "html_last_updated_fmt"
        | "html_file_suffix"
        | "html_link_suffix"
        | "html_search_language"
        | "html_math_renderer"
        | "mathjax_config"
        | "mathjax3_config"
        | "mathjax4_config"
        | "today_fmt"
        | "template_bridge"
        | "pygments_style"
        | "math_eqref_format"
        | "python_maximum_signature_line_length"
        | "maximum_signature_line_length"
        | "c_maximum_signature_line_length"
        | "cpp_maximum_signature_line_length"
        | "javascript_maximum_signature_line_length"
        | "manpages_url"
        | "htmlhelp_file_suffix"
        | "htmlhelp_link_suffix"
        | "qthelp_namespace" => PyLiteral::None,
        "html_theme_path"
        | "html_css_files"
        | "html_js_files"
        | "html_static_path"
        | "html_extra_path"
        | "templates_path"
        | "exclude_patterns"
        | "modindex_common_prefix" => list(&[]),
        "mathjax_inline" => list(&["\\(", "\\)"]),
        "mathjax_display" => list(&["\\[", "\\]"]),
        "locale_dirs" => list(&["locales"]),
        "html_theme_options"
        | "html_sidebars"
        | "html_additional_pages"
        | "html_context"
        | "html_search_options"
        | "mathjax_options"
        | "highlight_options"
        | "qthelp_theme_options" => dict(&[]),
        "numfig_format" => dict(&[
            ("section", text("Section %s")),
            ("figure", text("Fig. %s")),
            ("table", text("Table %s")),
            ("code-block", text("Listing %s")),
        ]),
        "smartquotes_excludes" => dict(&[
            ("languages", list(&["ja", "zh_CN", "zh_TW"])),
            ("builders", list(&["man", "text"])),
        ]),
        _ => return None,
    })
}

/// `copyright` after Sphinx's rewrites: one line, or several.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Copyright {
    Str(String),
    Tuple(Vec<String>),
}

/// `html_domain_indices`: every index, none, or those of the names given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DomainIndices {
    All,
    None,
    Named(Vec<String>),
}

/// The configuration values the HTML writer follows, each field named as
/// its value and holding Sphinx's default when the value is not set or has
/// a type the writer cannot use (the titles, `has_source`, `mathjax_path`,
/// `mathjax_options` and a false `html_last_updated_fmt` are read as Sphinx
/// reads them). The typed fields of [`BuildConfig`] are not read: they have
/// defaults of their own.
#[derive(Debug, Clone)]
pub(crate) struct HtmlConfig {
    /// The directory the paths below are relative to.
    #[allow(dead_code)] // read by the tests of this file
    pub(crate) confdir: PathBuf,
    pub(crate) project: String,
    pub(crate) version: String,
    pub(crate) release: String,
    /// `project_copyright` too, which is this value.
    pub(crate) copyright: Copyright,
    pub(crate) language: String,
    /// `master_doc` too, which is this value.
    pub(crate) root_doc: String,
    pub(crate) templates_path: Vec<String>,
    pub(crate) exclude_patterns: Vec<String>,
    pub(crate) pygments_style: Option<String>,
    pub(crate) highlight_options: Option<PyLiteral>,
    #[allow(dead_code)] // read by the table test of this file; the writer reads BuildConfig's
    pub(crate) numfig: bool,
    /// The configured entries over the default ones.
    pub(crate) numfig_format: Vec<(String, PyLiteral)>,
    #[allow(dead_code)] // read by the table test of this file; the writer reads BuildConfig's
    pub(crate) math_numfig: bool,
    #[allow(dead_code)] // read by the table test of this file; the writer reads BuildConfig's
    pub(crate) math_numsep: String,
    pub(crate) html_theme: String,
    pub(crate) html_theme_options: Vec<(String, PyLiteral)>,
    pub(crate) html_context: Vec<(String, PyLiteral)>,
    #[allow(dead_code)] // read by the tests of this file
    pub(crate) html_title: String,
    #[allow(dead_code)] // read by the tests of this file
    pub(crate) html_short_title: String,
    /// `html_title` as a template sees it: a value of another type is that
    /// value, and `html_title` its text.
    pub(crate) docstitle: PyLiteral,
    /// `html_short_title`, likewise.
    pub(crate) shorttitle: PyLiteral,
    /// A `str` is one entry.
    pub(crate) html_style: Option<Vec<String>>,
    pub(crate) html_logo: Option<String>,
    pub(crate) html_favicon: Option<String>,
    /// The entries as written.
    pub(crate) html_css_files: Vec<PyLiteral>,
    /// The entries as written.
    pub(crate) html_js_files: Vec<PyLiteral>,
    pub(crate) html_static_path: Vec<String>,
    pub(crate) html_extra_path: Vec<String>,
    pub(crate) html_last_updated_fmt: Option<String>,
    pub(crate) html_last_updated_use_utc: bool,
    /// The patterns whose value is a list of names, in the dict's order.
    pub(crate) html_sidebars: Vec<(String, Vec<String>)>,
    pub(crate) html_domain_indices: DomainIndices,
    pub(crate) html_permalinks: bool,
    pub(crate) html_permalinks_icon: String,
    pub(crate) html_use_index: bool,
    pub(crate) html_copy_source: bool,
    /// `html_copy_source` as a template sees it: the value given.
    pub(crate) has_source: PyLiteral,
    pub(crate) html_show_sourcelink: bool,
    pub(crate) html_sourcelink_suffix: String,
    pub(crate) html_show_copyright: bool,
    pub(crate) html_show_search_summary: bool,
    pub(crate) html_show_sphinx: bool,
    pub(crate) html_output_encoding: String,
    pub(crate) html_compact_lists: bool,
    pub(crate) html_scaled_image_link: bool,
    pub(crate) html_secnumber_suffix: String,
    pub(crate) html_baseurl: String,
    pub(crate) html_codeblock_linenos_style: String,
    pub(crate) html_math_renderer: Option<String>,
    /// The value given, of any type, as the next one is.
    pub(crate) mathjax_path: PyLiteral,
    pub(crate) mathjax_options: PyLiteral,
    pub(crate) mathjax_inline: Vec<String>,
    pub(crate) mathjax_display: Vec<String>,
    pub(crate) mathjax3_config: Option<PyLiteral>,
    pub(crate) mathjax4_config: Option<PyLiteral>,
}

impl HtmlConfig {
    pub(crate) fn new(config: &BuildConfig, confdir: &Path) -> HtmlConfig {
        let values = Values(config);
        let docstitle = values
            .literal("html_title")
            .unwrap_or_else(|| PyLiteral::Str(default_title(config)));
        let shorttitle = values
            .literal("html_short_title")
            .unwrap_or_else(|| docstitle.clone());
        HtmlConfig {
            confdir: confdir.to_path_buf(),
            project: project(config),
            version: version(config),
            release: release(config),
            copyright: match values.literal("copyright") {
                Some(PyLiteral::Str(line)) => Copyright::Str(line),
                Some(lines) => {
                    texts(&lines).map_or_else(|| Copyright::Str(String::new()), Copyright::Tuple)
                }
                None => Copyright::Str(String::new()),
            },
            language: values.text("language"),
            root_doc: values
                .optional_text("master_doc")
                .or_else(|| values.optional_text("root_doc"))
                .unwrap_or_else(|| default_text("master_doc")),
            templates_path: values.texts("templates_path"),
            exclude_patterns: values.texts("exclude_patterns"),
            pygments_style: values.optional_text("pygments_style"),
            highlight_options: values.optional_literal("highlight_options"),
            numfig: values.flag("numfig"),
            numfig_format: {
                let mut formats = items(default_of("numfig_format")).unwrap_or_default();
                for (figtype, format) in items(values.literal("numfig_format")).unwrap_or_default()
                {
                    match formats.iter_mut().find(|(known, _)| *known == figtype) {
                        Some((_, known)) => *known = format,
                        None => formats.push((figtype, format)),
                    }
                }
                formats
            },
            math_numfig: values.flag("math_numfig"),
            math_numsep: values.text("math_numsep"),
            html_theme: values.text("html_theme"),
            html_theme_options: values.dict("html_theme_options"),
            html_context: values.dict("html_context"),
            html_title: py_str(&docstitle),
            html_short_title: py_str(&shorttitle),
            docstitle,
            shorttitle,
            html_style: match values.literal("html_style") {
                Some(PyLiteral::Str(file)) => Some(vec![file]),
                files => files.as_ref().and_then(texts),
            },
            html_logo: values.optional_text("html_logo"),
            html_favicon: values.optional_text("html_favicon"),
            html_css_files: values.entries("html_css_files"),
            html_js_files: values.entries("html_js_files"),
            html_static_path: values.texts("html_static_path"),
            html_extra_path: values.texts("html_extra_path"),
            html_last_updated_fmt: match values.optional_literal("html_last_updated_fmt") {
                Some(PyLiteral::Str(format)) => Some(format),
                // `format_date(fmt or _('%b %d, %Y'))`
                Some(value) if !value.is_truthy() => Some(String::new()),
                _ => None,
            },
            html_last_updated_use_utc: values.flag("html_last_updated_use_utc"),
            html_sidebars: values
                .dict("html_sidebars")
                .into_iter()
                .filter_map(|(pattern, names)| Some((pattern, texts(&names)?)))
                .collect(),
            html_domain_indices: match values.literal("html_domain_indices") {
                None => DomainIndices::All,
                Some(value) => domain_indices(value),
            },
            html_permalinks: values.flag("html_permalinks"),
            html_permalinks_icon: values.text("html_permalinks_icon"),
            html_use_index: values.flag("html_use_index"),
            html_copy_source: values.flag("html_copy_source"),
            has_source: values
                .literal("html_copy_source")
                .unwrap_or(PyLiteral::Bool(true)),
            html_show_sourcelink: values.flag("html_show_sourcelink"),
            html_sourcelink_suffix: values.text("html_sourcelink_suffix"),
            html_show_copyright: values.flag("html_show_copyright"),
            html_show_search_summary: values.flag("html_show_search_summary"),
            html_show_sphinx: values.flag("html_show_sphinx"),
            html_output_encoding: values.text("html_output_encoding"),
            html_compact_lists: values.flag("html_compact_lists"),
            html_scaled_image_link: values.flag("html_scaled_image_link"),
            html_secnumber_suffix: values.text("html_secnumber_suffix"),
            html_baseurl: values.text("html_baseurl"),
            html_codeblock_linenos_style: values.text("html_codeblock_linenos_style"),
            html_math_renderer: values.optional_text("html_math_renderer"),
            mathjax_path: values.value("mathjax_path"),
            mathjax_options: values.value("mathjax_options"),
            mathjax_inline: values.texts("mathjax_inline"),
            mathjax_display: values.texts("mathjax_display"),
            mathjax3_config: values.optional_literal("mathjax3_config"),
            mathjax4_config: values.optional_literal("mathjax4_config"),
        }
    }
}

/// What the body writer reads of the configuration. Built once per build,
/// read-only.
///
/// `numfig`, `math_numfig` and `math_numsep` are the typed fields of
/// [`BuildConfig`], which the numbering and the resolver read: a number in a
/// page and the reference to it come from one value.
#[derive(Debug, Clone)]
pub(crate) struct WriterConfig {
    pub(crate) html_permalinks: bool,
    pub(crate) html_permalinks_icon: String,
    #[allow(dead_code)] // 5b-T26
    pub(crate) html_secnumber_suffix: String,
    /// docutils' setting `compact_lists` of a page.
    pub(crate) html_compact_lists: bool,
    #[allow(dead_code)] // 5b-T25a
    pub(crate) html_scaled_image_link: bool,
    #[allow(dead_code)] // 5b-T38
    pub(crate) html_codeblock_linenos_style: String,
    /// By language: the items of the configured dict.
    #[allow(dead_code)] // 5b-T38
    pub(crate) highlight_options: Vec<(String, PyLiteral)>,
    pub(crate) numfig: bool,
    /// The configured entries over the default ones. An entry may be `None`.
    #[allow(dead_code)] // 5b-T26
    pub(crate) numfig_format: Vec<(String, PyLiteral)>,
    pub(crate) math_numfig: bool,
    pub(crate) math_numsep: String,
    pub(crate) mathjax_inline: Vec<String>,
    pub(crate) mathjax_display: Vec<String>,
}

impl WriterConfig {
    pub(crate) fn new(config: &HtmlConfig, build: &BuildConfig) -> WriterConfig {
        WriterConfig {
            html_permalinks: config.html_permalinks,
            html_permalinks_icon: config.html_permalinks_icon.clone(),
            html_secnumber_suffix: config.html_secnumber_suffix.clone(),
            html_compact_lists: config.html_compact_lists,
            html_scaled_image_link: config.html_scaled_image_link,
            html_codeblock_linenos_style: config.html_codeblock_linenos_style.clone(),
            highlight_options: items(config.highlight_options.clone()).unwrap_or_default(),
            numfig: build.numfig,
            numfig_format: config.numfig_format.clone(),
            math_numfig: build.math_numfig,
            math_numsep: build.math_numsep.clone(),
            mathjax_inline: config.mathjax_inline.clone(),
            mathjax_display: config.mathjax_display.clone(),
        }
    }

    /// `config.highlight_options.get(language, {})`; `None` is the empty
    /// dict.
    #[allow(dead_code)] // 5b-T38
    pub(crate) fn highlight_options_of(&self, language: &str) -> Option<&PyLiteral> {
        self.highlight_options
            .iter()
            .find(|(key, _)| key == language)
            .map(|(_, options)| options)
    }
}

/// `project`: the one source of the project's name. A value that is no
/// `str` reads as the default, here and for the next two.
pub(crate) fn project(config: &BuildConfig) -> String {
    Values(config).text("project")
}

/// `version`: the one source of the project's version.
pub(crate) fn version(config: &BuildConfig) -> String {
    Values(config).text("version")
}

/// `release`: the one source of the project's release.
pub(crate) fn release(config: &BuildConfig) -> String {
    Values(config).text("release")
}

/// `html_title`'s default, `'%s %s documentation' % (project, release)`.
pub(crate) fn default_title(config: &BuildConfig) -> String {
    format!("{} {} documentation", project(config), release(config))
}

/// The configured values, read by the type a field has: a value of another
/// type is no value.
struct Values<'a>(&'a BuildConfig);

impl Values<'_> {
    /// The value set for `name`, with its dict order and its Python types
    /// where [`BuildConfig::conf_literals`] keeps them.
    fn literal(&self, name: &str) -> Option<PyLiteral> {
        let Values(config) = self;
        config
            .conf_literals
            .get(name)
            .cloned()
            .or_else(|| config.conf_values.get(name).map(literal_of_json))
    }

    /// The value set for `name`, of any type, or its default.
    fn value(&self, name: &str) -> PyLiteral {
        let value = self.literal(name).or_else(|| default_of(name));
        value.unwrap_or(PyLiteral::None)
    }

    /// The value set for `name`, `None` for Python's `None` too.
    fn optional_literal(&self, name: &str) -> Option<PyLiteral> {
        self.literal(name).filter(|value| *value != PyLiteral::None)
    }

    fn optional_text(&self, name: &str) -> Option<String> {
        match self.literal(name) {
            Some(PyLiteral::Str(value)) => Some(value),
            _ => None,
        }
    }

    fn text(&self, name: &str) -> String {
        self.optional_text(name)
            .unwrap_or_else(|| default_text(name))
    }

    /// Any value, by its truth.
    fn flag(&self, name: &str) -> bool {
        self.literal(name)
            .or_else(|| default_of(name))
            .is_some_and(|value| value.is_truthy())
    }

    /// The items of a list or a tuple, as written.
    fn entries(&self, name: &str) -> Vec<PyLiteral> {
        match self.literal(name) {
            Some(PyLiteral::List(items) | PyLiteral::Tuple(items)) => items,
            _ => Vec::new(),
        }
    }

    /// A list or a tuple of `str`.
    fn texts(&self, name: &str) -> Vec<String> {
        self.literal(name)
            .as_ref()
            .and_then(texts)
            .or_else(|| default_of(name).as_ref().and_then(texts))
            .unwrap_or_default()
    }

    /// The items of a dict whose default is empty.
    fn dict(&self, name: &str) -> Vec<(String, PyLiteral)> {
        items(self.literal(name)).unwrap_or_default()
    }
}

fn default_text(name: &str) -> String {
    match default_of(name) {
        Some(PyLiteral::Str(value)) => value,
        _ => String::new(),
    }
}

/// The items of a list or a tuple of `str`; `None` for any other value.
fn texts(value: &PyLiteral) -> Option<Vec<String>> {
    let (PyLiteral::List(items) | PyLiteral::Tuple(items)) = value else {
        return None;
    };
    items
        .iter()
        .map(|item| match item {
            PyLiteral::Str(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// `html_domain_indices` as Sphinx selects by it: `True` takes every index,
/// a collection those its `str` items (a dict's keys) name, and a `str` or a
/// false value none. A true number, on which Sphinx crashes, reads as
/// `True`.
fn domain_indices(value: PyLiteral) -> DomainIndices {
    let names: Vec<String> = match value {
        PyLiteral::List(items) | PyLiteral::Tuple(items) => items
            .into_iter()
            .filter_map(|item| match item {
                PyLiteral::Str(name) => Some(name),
                _ => None,
            })
            .collect(),
        PyLiteral::Dict(items) => items.into_iter().map(|(name, _)| name).collect(),
        PyLiteral::Str(_) => Vec::new(),
        value if value.is_truthy() => return DomainIndices::All,
        _ => Vec::new(),
    };
    if names.is_empty() {
        DomainIndices::None
    } else {
        DomainIndices::Named(names)
    }
}

/// The items of a dict; `None` for any other value.
fn items(value: Option<PyLiteral>) -> Option<Vec<(String, PyLiteral)>> {
    match value {
        Some(PyLiteral::Dict(items)) => Some(items),
        _ => None,
    }
}

/// The settings with two names. `check_confval_types` reads the first of a
/// pair first, and what either `-D` or `conf.py` gives it, the second takes
/// too (`Config.__setattr__`, `SP/sphinx/config.py:434-444`): the first name
/// wins however it is set, a `conf.py` value of it over a `-D` of the second
/// too (`S5b/t10c/two_names.out`).
pub(crate) const ALIASES: [(&str, &str); 2] = [
    ("project_copyright", "copyright"),
    ("master_doc", "root_doc"),
];

/// The NOTICE lines of a configuration, without their prefix, the overrides
/// in: one for each value of [`BuildConfig::unevaluated_html_keys`] no
/// whole override sets (an entry of a dict, from a dotted `-D` or a `-A`,
/// is not the dict `conf.py` gives) and that Sphinx reads (not one its
/// setting's other name wins over, [`ALIASES`]), then one for each value of
/// [`CLASSIFICATION`] this module answers for that is set to something this
/// crate does not support, in table order, then one for each key of
/// [`BuildConfig::native_table_keys`]. `native` words the first for the
/// native subcommand, which takes no `-D`.
pub(crate) fn notices(config: &BuildConfig, native: bool) -> Vec<String> {
    let is_set = |name: &str| config.conf_values.contains_key(name);
    let values = Values(config);
    let ignored = |name: &str| format!("{name} is not supported by sphinx-ultra and is ignored");
    let mut lines = Vec::new();
    for (key, place) in &config.unevaluated_html_keys {
        if config.raw_under_overrides.contains_key(key) {
            continue;
        }
        if ALIASES
            .iter()
            .any(|(winner, name)| name == key && is_set(winner))
        {
            continue;
        }
        let (entries, set, entry) = if config
            .conf_values
            .get(key)
            .is_some_and(serde_json::Value::is_object)
        {
            // Its `conf.py` value is not there: these are the entries the
            // command line gives, whatever the default is.
            let entries = " with the entries the command line gives";
            (entries, "the others", ".<name>")
        } else if matches!(default_of(key), Some(PyLiteral::Dict(_))) {
            ("", "its entries", ".<name>")
        } else {
            ("", "the value", "")
        };
        let form = if native {
            format!(
                "`sphinx-ultra SOURCEDIR OUTPUTDIR -D {key}{entry}=<value>` (`sphinx-ultra build` \
                 takes no -D)"
            )
        } else {
            format!("-D {key}{entry}=<value>")
        };
        let used = match ALIASES.iter().find(|(winner, _)| winner == key) {
            Some((_, name)) if entries.is_empty() && is_set(name) => format!("the value of {name}"),
            _ => "Sphinx's default".to_string(),
        };
        lines.push(format!(
            "{place}: sphinx-ultra cannot evaluate {key}; the build uses {used} for \
             it{entries}; set {set} with {form}"
        ));
    }
    for row in CLASSIFICATION {
        if row.notice_owner != Some(View) {
            continue;
        }
        let name = row.name;
        let Some(value) = values.literal(name) else {
            continue;
        };
        match name {
            "language" => {
                if let PyLiteral::Str(language) = &value {
                    if language != "en" {
                        lines.push(format!(
                            "language '{language}' is not translated by sphinx-ultra: interface \
                             strings, the search language and dates stay English"
                        ));
                    }
                }
            }
            "html_context" => lines.extend(
                ["css_files", "script_files"]
                    .into_iter()
                    .filter(|key| value.get(key).is_some())
                    .map(|key| ignored(&format!("html_context['{key}']"))),
            ),
            _ => {
                // A false value uses no feature, but an empty `locale_dirs`
                // changes what Sphinx reads, and the two suffixes are used
                // unless they are `None`. (`mathjax2_config`, whose default
                // is `mathjax_config`, has none in the table.)
                let any_value = matches!(
                    name,
                    "locale_dirs" | "html_file_suffix" | "html_link_suffix"
                );
                let changed =
                    default_of(name).is_none_or(|default| value.to_json() != default.to_json());
                if changed && (any_value || value.is_truthy()) {
                    lines.push(ignored(name));
                }
            }
        }
    }
    lines.extend(
        config
            .native_table_keys
            .iter()
            .map(|key| format!("{key} is not read by sphinx-ultra")),
    );
    lines
}

/// Sphinx's `config-inited` handlers that read the HTML builder's values,
/// in the order they run: `evaluate_copyright_placeholders` (795), then the
/// ones `sphinx.builders.html` registers at 800
/// (`SP/sphinx/builders/html/__init__.py:1536-1543`), then
/// `convert_highlight_options` and `init_numfig_format`, which print
/// nothing. A handler that ends
/// Sphinx's build ends the sequence, after the records logged before it.
pub(crate) fn config_inited(
    config: &mut BuildConfig,
    confdir: &Path,
    outdir: &Path,
    clock: &dyn Clock,
) -> ConfigInited {
    let mut end = ConfigInited {
        records: Vec::new(),
        error: None,
        crash: None,
    };
    if let Err(crash) = copyright_placeholders(config, clock) {
        end.crash = Some(crash);
        return end;
    }
    convert_asset_lists(config);
    end.records.extend(css_file_records(config));
    end.records.extend(js_file_records(config));
    for validate in [validate_extra_path, validate_static_path] {
        let (records, crash) = validate(config, confdir, outdir);
        end.records.extend(records);
        if crash.is_some() {
            end.crash = crash;
            return end;
        }
    }
    end.records
        .extend(config.validate_html_logo_and_favicon(confdir));
    if let Some(message) = sidebars_string_error(config).or_else(|| html4_error(config)) {
        end.error = Some(anyhow::anyhow!(message));
        return end;
    }
    convert_highlight_options(config);
    init_numfig_format(config);
    end
}

/// The value of `copyright`, which `project_copyright` is another name of
/// and wins over ([`BuildConfig::literal_key`]); `None` when neither is set.
fn copyright_value(config: &BuildConfig) -> Option<PyLiteral> {
    config.conf_literals.get("copyright").cloned().or_else(|| {
        ["project_copyright", "copyright"]
            .into_iter()
            .find_map(|name| config.conf_values.get(name))
            .map(literal_of_json)
    })
}

/// Sets `copyright` under both its names. A value of a type that is not
/// known ([`BuildConfig::conf_types`]) stays one.
fn set_copyright(config: &mut BuildConfig, value: PyLiteral) {
    let names = ["copyright", "project_copyright"];
    let known = copyright_type(config).is_some();
    for name in names {
        config.set_conf_literal(name, value.clone());
        if !known {
            config.conf_types.remove(name);
        }
    }
}

/// The Python type of [`copyright_value`], when it is known.
fn copyright_type(config: &BuildConfig) -> Option<&'static str> {
    let name = match config.conf_values.contains_key("project_copyright") {
        true => "project_copyright",
        false => "copyright",
    };
    config.conf_types.get(name).copied()
}

/// `evaluate_copyright_placeholders` (`SP/sphinx/config.py:695-708`): each
/// `%Y` of `copyright` becomes the current year. A value that is neither a
/// `str` nor lines of `str` crashes Sphinx, with the exception Python
/// raises first; a dict, which Sphinx reads as its keys, is left alone.
fn copyright_placeholders(config: &mut BuildConfig, clock: &dyn Clock) -> Result<(), SphinxCrash> {
    const PLACEHOLDER: &str = "%Y";
    let Some(mut value) = copyright_value(config) else {
        return Ok(());
    };
    let raised = |cause: String| {
        SphinxCrash::extension_error(
            "Extension error (sphinx.config)",
            "evaluate_copyright_placeholders",
            "config-inited",
            &cause,
        )
    };
    let year = chrono::Datelike::year(&clock.now()).to_string();
    match &mut value {
        PyLiteral::Str(line) => *line = line.replace(PLACEHOLDER, &year),
        PyLiteral::List(lines) | PyLiteral::Tuple(lines) => {
            // `any('%Y' in line for line in value)`
            let mut found = false;
            for line in lines.iter() {
                found = match line {
                    PyLiteral::Str(text) => text.contains(PLACEHOLDER),
                    PyLiteral::List(items) | PyLiteral::Tuple(items) => items
                        .iter()
                        .any(|item| matches!(item, PyLiteral::Str(text) if text == PLACEHOLDER)),
                    PyLiteral::Dict(_) => line.get(PLACEHOLDER).is_some(),
                    scalar => {
                        return Err(raised(format!(
                            "argument of type '{}' is not iterable",
                            scalar.type_name()
                        )))
                    }
                };
                if found {
                    break;
                }
            }
            if found {
                for line in lines {
                    let PyLiteral::Str(text) = line else {
                        return Err(raised(format!(
                            "'{}' object has no attribute 'replace'",
                            line.type_name()
                        )));
                    };
                    *text = text.replace(PLACEHOLDER, &year);
                }
            }
        }
        PyLiteral::Dict(_) => return Ok(()),
        scalar => {
            return Err(raised(format!(
                "'{}' object is not iterable",
                scalar.type_name()
            )))
        }
    }
    set_copyright(config, value);
    Ok(())
}

/// What `convert_epub_css_files`, `convert_html_css_files` and
/// `convert_html_js_files` iterate a value that is no list as: the
/// characters of a `str`, the ints of a `bytes`, the keys of a dict, the
/// items of a tuple. Each setting is a list from then on. A value Python
/// cannot iterate, on which Sphinx crashes, stays as it is.
fn convert_asset_lists(config: &mut BuildConfig) {
    for name in ["epub_css_files", "html_css_files", "html_js_files"] {
        let is_bytes = config.conf_types.get(name) == Some(&"bytes");
        let entries = match Values(config).literal(name) {
            Some(PyLiteral::Str(bytes)) if is_bytes => bytes
                .chars()
                .map(|byte| PyLiteral::Int(u32::from(byte).into()))
                .collect(),
            Some(PyLiteral::Str(text)) => text.chars().map(|c| PyLiteral::Str(c.into())).collect(),
            Some(PyLiteral::Dict(items)) => items
                .into_iter()
                .map(|(key, _)| PyLiteral::Str(key))
                .collect(),
            Some(PyLiteral::Tuple(items)) => items,
            _ => continue,
        };
        config.set_conf_literal(name, PyLiteral::List(entries));
    }
}

/// An entry of `html_css_files` or `html_js_files` as Sphinx's handlers
/// unpack it (`SP/sphinx/builders/html/__init__.py:1295-1326`): the name
/// and the attributes. `None` for one they drop: neither a `str` nor a pair,
/// which a dict of two names is too.
pub(crate) fn asset_entry(entry: &PyLiteral) -> Option<(PyLiteral, PyLiteral)> {
    match entry {
        PyLiteral::Str(_) => Some((entry.clone(), PyLiteral::Dict(Vec::new()))),
        PyLiteral::List(items) | PyLiteral::Tuple(items) => match items.as_slice() {
            [filename, attributes] => Some((filename.clone(), attributes.clone())),
            _ => None,
        },
        PyLiteral::Dict(items) => match items.as_slice() {
            [(first, _), (second, _)] => {
                let name = |name: &String| PyLiteral::Str(name.clone());
                Some((name(first), name(second)))
            }
            _ => None,
        },
        _ => None,
    }
}

/// One record for each entry of `entries` that [`asset_entry`] drops.
fn dropped_assets(kind: &str, entries: &[PyLiteral]) -> Vec<String> {
    entries
        .iter()
        .filter(|entry| asset_entry(entry).is_none())
        .map(|entry| format!("invalid {kind}: {}, ignored", py_repr(entry)))
        .collect()
}

/// `convert_epub_css_files` (`SP/sphinx/builders/epub3.py:270-284`), then
/// `convert_html_css_files`: the records of the entries they drop. The
/// first runs in every build, over `epub_css_files`, whose default is
/// `html_css_files`; no record names an entry of a value this crate does
/// not know ([`BuildConfig::epub_css_files_setting`]).
fn css_file_records(config: &BuildConfig) -> Vec<String> {
    let values = Values(config);
    let html = values.entries("html_css_files");
    let mut records = match config.epub_css_files_setting {
        Setting::Unset => dropped_assets("css_file", &html),
        Setting::Known => dropped_assets("css_file", &values.entries("epub_css_files")),
        Setting::Unknown => Vec::new(),
    };
    records.extend(dropped_assets("css_file", &html));
    records
}

/// `convert_html_js_files`: the records of the entries it drops.
fn js_file_records(config: &BuildConfig) -> Vec<String> {
    dropped_assets("js_file", &Values(config).entries("html_js_files"))
}

/// `validate_html_extra_path`: the records of the entries it drops, and the
/// crash on one that is no path.
fn validate_extra_path(
    config: &mut BuildConfig,
    confdir: &Path,
    outdir: &Path,
) -> (Vec<String>, Option<SphinxCrash>) {
    let handler = "validate_html_extra_path";
    validate_path_list(config, "html_extra_path", handler, confdir, outdir)
}

/// `validate_html_static_path`: the records of the entries it drops, and
/// the crash on one that is no path.
fn validate_static_path(
    config: &mut BuildConfig,
    confdir: &Path,
    outdir: &Path,
) -> (Vec<String>, Option<SphinxCrash>) {
    let handler = "validate_html_static_path";
    validate_path_list(config, "html_static_path", handler, confdir, outdir)
}

/// The two validators (`SP/sphinx/builders/html/__init__.py:1364-1401`):
/// of the entries Python iterates the value `key` is set to as, those that
/// exist outside the output directory stay, as a list. A dict's keys come
/// sorted, where Sphinx has them as written.
///
/// An entry that is a file-system root stays, as in Sphinx: discovery leaves
/// out what the list names. The copy refuses it
/// ([`super::static_files::copy_project_static`]).
fn validate_path_list(
    config: &mut BuildConfig,
    key: &'static str,
    handler: &str,
    confdir: &Path,
    outdir: &Path,
) -> (Vec<String>, Option<SphinxCrash>) {
    use serde_json::Value;

    let Some(value) = config.conf_values.get(key) else {
        return (Vec::new(), None);
    };
    let raised = |cause: String| {
        let category = "Extension error (sphinx.builders.html)";
        SphinxCrash::extension_error(category, handler, "config-inited", &cause)
    };
    let type_name = config.discovery_types.get(key).copied();
    let type_name = type_name.unwrap_or_else(|| python_type_name(value));
    // Each entry, or the type of one that is no `str`.
    let entries: Vec<Result<String, &str>> = match value {
        // A `bytes` holds ints.
        Value::String(bytes) if type_name == "bytes" => {
            bytes.chars().take(1).map(|_| Err("int")).collect()
        }
        Value::String(text) => text.chars().map(|c| Ok(c.to_string())).collect(),
        Value::Array(items) => {
            let entry = |item: &Value| match item {
                Value::String(entry) => Ok(entry.clone()),
                other => Err(python_type_name(other)),
            };
            items.iter().map(entry).collect()
        }
        Value::Object(items) => items.keys().cloned().map(Ok).collect(),
        _ => {
            let cause = format!("'{type_name}' object is not iterable");
            return (Vec::new(), Some(raised(cause)));
        }
    };

    let outdir = resolved(outdir);
    let mut records = Vec::new();
    let mut kept = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(name) => {
                let cause = format!("unsupported operand type(s) for /: '_StrPath' and '{name}'");
                return (records, Some(raised(cause)));
            }
        };
        let path = resolved(&confdir.join(&entry));
        // Sphinx has made the output directory by now
        // (`SP/sphinx/application.py:304-306`), and with it its parents.
        let problem = if !path.exists() && !outdir.starts_with(&path) {
            "does not exist"
        } else if path.starts_with(&outdir) {
            "is placed inside outdir"
        } else {
            kept.push(entry);
            continue;
        };
        records.push(format!("{key} entry {} {problem}", py_repr_str(&entry)));
    }
    config.set_validated_path_list(key, kept);
    (records, None)
}

/// `Path.resolve()`, which a path need not exist for.
pub(super) fn resolved(path: &Path) -> PathBuf {
    match std::path::absolute(path) {
        Ok(path) => resolve_path(&path),
        Err(_) => resolve_path(path),
    }
}

/// Whether a [`resolved`] path is the root of a file system, which is never
/// copied.
pub(super) fn is_file_system_root(resolved: &Path) -> bool {
    resolved.parent().is_none()
}

/// `error_on_html_sidebars_string_values`
/// (`SP/sphinx/builders/html/__init__.py:1425-1441`): the `ConfigError` of
/// an `html_sidebars` with a pattern whose value is a `str`.
fn sidebars_string_error(config: &BuildConfig) -> Option<String> {
    let mut fixed = Values(config).dict("html_sidebars");
    let mut patterns = Vec::new();
    for (pattern, names) in &mut fixed {
        if matches!(names, PyLiteral::Str(_)) {
            patterns.push(crate::utils::py_repr_str(pattern));
            *names = PyLiteral::List(vec![names.clone()]);
        }
    }
    if patterns.is_empty() {
        return None;
    }
    Some(format!(
        "Values in 'html_sidebars' must be a list of strings. At least one pattern has a string \
         value: {}. Change to `html_sidebars = {}`.",
        patterns.join(", "),
        py_repr(&PyLiteral::Dict(fixed))
    ))
}

/// `error_on_html_4` (`SP/sphinx/builders/html/__init__.py:1444-1451`): the
/// `ConfigError` of a true `html4_writer`.
fn html4_error(config: &BuildConfig) -> Option<String> {
    Values(config).flag("html4_writer").then(|| {
        "HTML 4 is no longer supported by Sphinx. (\"html4_writer=True\" detected in \
         configuration options)"
            .to_string()
    })
}

/// `convert_highlight_options` (`SP/sphinx/config.py:670-679`): the options
/// of one lexer, given without its language, are those of
/// `highlight_language`.
fn convert_highlight_options(config: &mut BuildConfig) {
    let values = Values(config);
    let options = values.dict("highlight_options");
    if options
        .iter()
        .all(|(_, value)| matches!(value, PyLiteral::Dict(_)))
    {
        return;
    }
    let language = values.text("highlight_language");
    let converted = PyLiteral::Dict(vec![(language, PyLiteral::Dict(options))]);
    config.set_conf_literal("highlight_options", converted);
}

/// The type `init_numfig_format` (`SP/sphinx/config.py:682-692`) leaves
/// `numfig_format` with: `dict.update` takes any empty sequence, and one of
/// pairs, which this crate does not read, and Sphinx reports neither. It
/// crashes on any other value that is no dict.
fn init_numfig_format(config: &mut BuildConfig) {
    let name = "numfig_format";
    let Some(value) = Values(config).literal(name) else {
        return;
    };
    let is_pair = |item: &PyLiteral| match item {
        PyLiteral::Str(text) => text.chars().count() == 2,
        PyLiteral::List(items) | PyLiteral::Tuple(items) => items.len() == 2,
        PyLiteral::Dict(items) => items.len() == 2,
        _ => false,
    };
    match value {
        PyLiteral::Str(text) if text.is_empty() => {
            config.set_conf_literal(name, PyLiteral::Dict(Vec::new()));
        }
        PyLiteral::List(items) | PyLiteral::Tuple(items) if items.is_empty() => {
            config.set_conf_literal(name, PyLiteral::Dict(Vec::new()));
        }
        PyLiteral::List(items) | PyLiteral::Tuple(items) if items.iter().all(is_pair) => {
            config.conf_types.remove(name);
        }
        _ => {}
    }
}

/// `correct_copyright_year` (`SP/sphinx/config.py:711-774`) under `epoch`,
/// the value of `SOURCE_DATE_EPOCH`: when its year is a past one, the
/// current year at the start of a line of `copyright`, or at the end of a
/// range there, becomes that year. Then `check_confval_types`' own rewrite
/// of `copyright` (`:817-818`), a list into a tuple. The correction sets
/// `epub_copyright`, whose default is `copyright`, to what it makes of the
/// list, which the type check then reports: it takes a `str`. Only an
/// `epub_copyright` known to be unset is ([`BuildConfig::epub_copyright_set`]),
/// and only over a `copyright` known to be a list.
pub(crate) fn correct_copyright_year(
    config: &mut BuildConfig,
    epoch: Option<&str>,
    clock: &dyn Clock,
) {
    let Some(mut value) = copyright_value(config) else {
        return;
    };
    if matches!(value, PyLiteral::Dict(_)) {
        return;
    }
    let current = i64::from(chrono::Datelike::year(&clock.now()));
    let replacement = epoch
        .and_then(|epoch| {
            let (negative, digits) = crate::pyformat::int(epoch).ok()?;
            let seconds: i64 = digits.parse().ok()?;
            (seconds != 0).then_some(if negative { -seconds } else { seconds })
        })
        .map(crate::source_date_epoch::civil_year)
        .filter(|year| *year < current);
    if let Some(replacement) = replacement {
        let (current, replacement) = (current.to_string(), replacement.to_string());
        let correct = |line: &mut PyLiteral| {
            if let PyLiteral::Str(text) = line {
                *text = substitute_copyright_year(text, &current, &replacement);
            }
        };
        match &mut value {
            PyLiteral::List(lines) | PyLiteral::Tuple(lines) => lines.iter_mut().for_each(correct),
            line => correct(line),
        }
        if copyright_type(config) == Some("list") && !config.epub_copyright_set {
            config
                .conf_types
                .insert("epub_copyright".to_string(), "list");
        }
    }
    if let PyLiteral::List(lines) = value {
        value = PyLiteral::Tuple(lines);
    }
    set_copyright(config, value);
}

/// `_substitute_copyright_year` (`SP/sphinx/config.py:742-774`): `YYYY` or
/// `YYYY-YYYY` at the start of `line`, then its end, a space or a comma.
fn substitute_copyright_year(line: &str, current: &str, replacement: &str) -> String {
    let characters: Vec<char> = line.chars().collect();
    let slice =
        |start: usize, end: usize| -> String { characters.iter().take(end).skip(start).collect() };
    let ends_at = |index: usize| matches!(characters.get(index), None | Some(' ' | ','));
    let first = slice(0, 4);
    if characters.len() < 4 || !crate::search::is_digit_word(&first) {
        return line.to_string();
    }
    if first == current && ends_at(4) {
        return format!("{replacement}{}", slice(4, characters.len()));
    }
    if characters.get(4) == Some(&'-') && slice(5, 9) == current && ends_at(9) {
        return format!("{first}-{replacement}{}", slice(9, characters.len()));
    }
    line.to_string()
}

/// The style sheet a build writes as `pygments.css`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StyleChoice {
    /// A style whose sheet is embedded ([`pygments_css`]).
    Vendored(String),
    /// A style Sphinx may know and this crate has no sheet of: the theme's
    /// style in its place, and the NOTICE that says so.
    Fallback { notice: String, style: String },
    /// A name on which Sphinx crashes.
    Crash(SphinxCrash),
}

/// The modules of `pygments.styles` that hold no style of the name
/// `get_style_by_name` looks for in them, each with the start of that name
/// (`name.title()`).
#[rustfmt::skip]
const NO_STYLE_MODULES: [(&str, &str); 10] = [ // Pygments 2.21.0; S5b/plan5b1/probes/ws_init_probe.out
    ("_mapping", "_Mapping"),
    ("gh_dark", "Gh_Dark"),
    ("gruvbox", "Gruvbox"),
    ("night_owl", "Night_Owl"),
    ("onedark", "Onedark"),
    ("paraiso_dark", "Paraiso_Dark"),
    ("paraiso_light", "Paraiso_Light"),
    ("solarized", "Solarized"),
    ("stata_dark", "Stata_Dark"),
    ("stata_light", "Stata_Light"),
];

/// The style of `init_highlighter`
/// (`SP/sphinx/builders/html/__init__.py:237-246`): the one configured, else
/// the theme's, else `none`, looked up as `PygmentsBridge.get_style`
/// (`SP/sphinx/highlighting.py:121-130`) and `get_style_by_name`
/// (`SP/pygments/styles/__init__.py:24-53`) do.
pub(crate) fn pygments_style(configured: Option<&str>, theme: &Theme) -> StyleChoice {
    let theme_style = theme.pygments_style_default.as_deref().unwrap_or("none");
    let name = configured.unwrap_or(theme_style);
    if pygments_css(name).is_some() {
        return StyleChoice::Vendored(name.to_string());
    }
    // A dotted name is a class Sphinx imports, which this crate cannot look
    // for: one that does not exist falls back too.
    if name.contains('.') || vendored::pygments_style_names().any(|style| style == name) {
        return StyleChoice::Fallback {
            notice: format!(
                "pygments_style {} is not supported by sphinx-ultra: the style {} is used",
                py_repr_str(name),
                py_repr_str(theme_style)
            ),
            style: theme_style.to_string(),
        };
    }
    let message = match NO_STYLE_MODULES.iter().find(|(module, _)| *module == name) {
        Some((_, class)) => format!("Could not find style class '{class}Style' in style module."),
        None => format!(
            "Could not find style module {}.",
            py_repr_str(&format!("pygments.styles.{name}"))
        ),
    };
    let exception = "pygments.util.ClassNotFound";
    StyleChoice::Crash(SphinxCrash::python(exception, message, LogLocation::None))
}

/// The renderer of `math_renderer_name`
/// (`SP/sphinx/builders/html/__init__.py:311-327`): the one configured, else
/// `imgmath` where its extension is loaded, else `mathjax`. `Ok(Some)` is the
/// NOTICE of a renderer this crate writes as MathJax, `Err` the text of the
/// `ConfigError` for a name no loaded extension registers; those of
/// extensions outside Sphinx are among them.
pub(crate) fn math_renderer(
    configured: Option<&str>,
    extensions: &[String],
) -> Result<Option<String>, String> {
    let imgmath = extensions.iter().any(|name| name == "sphinx.ext.imgmath");
    let default = if imgmath { "imgmath" } else { "mathjax" };
    let name = configured.unwrap_or(default);
    match name {
        "mathjax" => Ok(None),
        "imgmath" if imgmath => Ok(Some(format!(
            "html_math_renderer {} is not supported by sphinx-ultra: math is written for MathJax",
            py_repr_str(name)
        ))),
        _ => Err(format!(
            "Unknown math_renderer {} is given.",
            py_repr_str(name)
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_literals::{d, i, l, s, t};
    use crate::html::assets::asset_lists;
    use crate::html::theme::load_theme;
    use crate::pydate::FixedClock;

    fn from_conf(conf_py: &str) -> BuildConfig {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("conf.py");
        std::fs::write(&path, conf_py).unwrap();
        BuildConfig::from_conf_py(&path).unwrap()
    }

    fn view(conf_py: &str) -> HtmlConfig {
        HtmlConfig::new(&from_conf(conf_py), Path::new("conf"))
    }

    /// The rows of a section of the fixture.
    fn unit_rows(section: &str) -> Vec<serde_json::Value> {
        let units: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/html_config_units.json"))
                .unwrap();
        units[section].as_array().unwrap().clone()
    }

    /// The year the fixture is generated for.
    fn clock_in_2030() -> FixedClock {
        FixedClock(chrono::DateTime::parse_from_rfc3339("2030-06-15T12:00:00+00:00").unwrap())
    }

    /// A configuration with `copyright` set as `conf.py` sets it.
    fn with_copyright(value: PyLiteral) -> BuildConfig {
        let mut config = BuildConfig::default();
        config.set_conf_literal("copyright", value);
        config
    }

    /// [`config_inited`] over directories no step of a test looks into.
    fn inited(config: &mut BuildConfig) -> ConfigInited {
        let dir = Path::new("no-such-directory");
        config_inited(config, dir, dir, &clock_in_2030())
    }

    /// The rows of the fixture's section `defaults`: the name, the default
    /// and whether Sphinx computes it from other values.
    fn defaults() -> Vec<(String, PyLiteral, bool)> {
        let rows = unit_rows("defaults");
        assert_eq!(rows.len(), 98);
        rows.iter()
            .map(|row| {
                (
                    row["name"].as_str().unwrap().to_string(),
                    PyLiteral::from_py_json(&row["default"]).unwrap(),
                    row["computed"].as_bool().unwrap(),
                )
            })
            .collect()
    }

    /// The field that holds `name`, as Python holds it; `None` for a name
    /// with no field.
    fn field_literal(config: &HtmlConfig, name: &str) -> Option<PyLiteral> {
        let text = |value: &str| PyLiteral::Str(value.to_string());
        let optional = |value: &Option<String>| value.as_deref().map_or(PyLiteral::None, s);
        let texts = |values: &[String]| PyLiteral::List(values.iter().map(|v| s(v)).collect());
        let dict = |items: &[(String, PyLiteral)]| PyLiteral::Dict(items.to_vec());
        let literal = |value: &Option<PyLiteral>| value.clone().unwrap_or(PyLiteral::None);
        let flag = PyLiteral::Bool;
        let c = config;
        Some(match name {
            "project" => text(&c.project),
            "version" => text(&c.version),
            "release" => text(&c.release),
            "copyright" | "project_copyright" => match &c.copyright {
                Copyright::Str(value) => text(value),
                Copyright::Tuple(lines) => {
                    PyLiteral::Tuple(lines.iter().map(|line| s(line)).collect())
                }
            },
            "language" => text(&c.language),
            "root_doc" | "master_doc" => text(&c.root_doc),
            "templates_path" => texts(&c.templates_path),
            "exclude_patterns" => texts(&c.exclude_patterns),
            "pygments_style" => optional(&c.pygments_style),
            "highlight_options" => literal(&c.highlight_options),
            "numfig" => flag(c.numfig),
            "numfig_format" => dict(&c.numfig_format),
            "math_numfig" => flag(c.math_numfig),
            "math_numsep" => text(&c.math_numsep),
            "html_theme" => text(&c.html_theme),
            "html_theme_options" => dict(&c.html_theme_options),
            "html_context" => dict(&c.html_context),
            "html_title" => text(&c.html_title),
            "html_short_title" => text(&c.html_short_title),
            "html_style" => match &c.html_style {
                Some(files) => texts(files),
                None => PyLiteral::None,
            },
            "html_logo" => optional(&c.html_logo),
            "html_favicon" => optional(&c.html_favicon),
            "html_css_files" => PyLiteral::List(c.html_css_files.clone()),
            "html_js_files" => PyLiteral::List(c.html_js_files.clone()),
            "html_static_path" => texts(&c.html_static_path),
            "html_extra_path" => texts(&c.html_extra_path),
            "html_last_updated_fmt" => optional(&c.html_last_updated_fmt),
            "html_last_updated_use_utc" => flag(c.html_last_updated_use_utc),
            "html_sidebars" => PyLiteral::Dict(
                c.html_sidebars
                    .iter()
                    .map(|(pattern, names)| (pattern.clone(), texts(names)))
                    .collect(),
            ),
            "html_domain_indices" => match &c.html_domain_indices {
                DomainIndices::All => flag(true),
                DomainIndices::None => flag(false),
                DomainIndices::Named(names) => texts(names),
            },
            "html_permalinks" => flag(c.html_permalinks),
            "html_permalinks_icon" => text(&c.html_permalinks_icon),
            "html_use_index" => flag(c.html_use_index),
            "html_copy_source" => flag(c.html_copy_source),
            "html_show_sourcelink" => flag(c.html_show_sourcelink),
            "html_sourcelink_suffix" => text(&c.html_sourcelink_suffix),
            "html_show_copyright" => flag(c.html_show_copyright),
            "html_show_search_summary" => flag(c.html_show_search_summary),
            "html_show_sphinx" => flag(c.html_show_sphinx),
            "html_output_encoding" => text(&c.html_output_encoding),
            "html_compact_lists" => flag(c.html_compact_lists),
            "html_scaled_image_link" => flag(c.html_scaled_image_link),
            "html_secnumber_suffix" => text(&c.html_secnumber_suffix),
            "html_baseurl" => text(&c.html_baseurl),
            "html_codeblock_linenos_style" => text(&c.html_codeblock_linenos_style),
            "html_math_renderer" => optional(&c.html_math_renderer),
            "mathjax_path" => c.mathjax_path.clone(),
            "mathjax_options" => c.mathjax_options.clone(),
            "mathjax_inline" => texts(&c.mathjax_inline),
            "mathjax_display" => texts(&c.mathjax_display),
            "mathjax3_config" => literal(&c.mathjax3_config),
            "mathjax4_config" => literal(&c.mathjax4_config),
            _ => return None,
        })
    }

    #[test]
    fn html_config_defaults_match_sphinx() {
        let config = view("");
        assert_eq!(config.confdir, Path::new("conf"));
        let mut compared = 0;
        for (name, default, _) in defaults() {
            if classified(&name).unwrap().support != Support::Implemented {
                continue;
            }
            let expected = match name.as_str() {
                // Unset, it adds no lexer option.
                "highlight_options" => PyLiteral::None,
                _ => default,
            };
            assert_eq!(field_literal(&config, &name), Some(expected), "{name}");
            compared += 1;
        }
        assert_eq!(compared, 54);

        assert_eq!(config.project, "Project name not set");
        assert_eq!(config.html_title, "Project name not set  documentation");
        assert_eq!(config.html_short_title, config.html_title);
        let config = view("release = '1.0'\n");
        assert_eq!(config.html_title, "Project name not set 1.0 documentation");
        assert_eq!(config.html_short_title, config.html_title);
        // The global context strips the line break, not the configuration.
        let config = view("release = '1.0\\r\\n'\n");
        assert_eq!(config.release, "1.0\r\n");
        assert_eq!(
            config.html_title,
            "Project name not set 1.0\r\n documentation"
        );
        let config = view("html_title = 'T'\n");
        assert_eq!(config.html_short_title, "T");
    }

    #[test]
    fn default_of_matches_the_registry() {
        for (name, default, computed) in defaults() {
            let expected = (!computed).then_some(default);
            assert_eq!(default_of(&name), expected, "{name}");
        }
        assert_eq!(default_of("pygments_dark_style"), None);
    }

    #[test]
    fn classification_covers_every_value() {
        let names: Vec<&str> = CLASSIFICATION.iter().map(|row| row.name).collect();
        assert_eq!(names.len(), 99);
        let unique: std::collections::BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(unique.len(), 99);
        let further = [
            "exclude_patterns",
            "locale_dirs",
            "modindex_common_prefix",
            "master_doc",
            "add_module_names",
            "manpages_url",
            "pygments_dark_style",
        ];
        let registered: Vec<String> = defaults()
            .into_iter()
            .map(|(name, _, _)| name)
            .filter(|name| !further.contains(&name.as_str()))
            .collect();
        assert_eq!(names[..92], registered);
        assert_eq!(names[92..], further);

        let supported = |support: Support| {
            CLASSIFICATION
                .iter()
                .filter(|row| row.support == support)
                .count()
        };
        assert_eq!(supported(Support::Implemented), 54);
        assert_eq!(supported(Support::Unsupported), 16);
        assert_eq!(supported(Support::BuildError), 2);
        assert_eq!(supported(Support::ReadSide), 22);
        assert_eq!(supported(Support::Accepted), 1);
        assert_eq!(supported(Support::OutOfScope), 4);
        let owned = |owner: Option<NoticeOwner>| {
            CLASSIFICATION
                .iter()
                .filter(|row| row.notice_owner == owner)
                .count()
        };
        assert_eq!(owned(Some(View)), 17);
        assert_eq!(owned(Some(Init)), 4);
        assert_eq!(owned(None), 78);

        let config = view("");
        for row in CLASSIFICATION {
            assert_eq!(
                field_literal(&config, row.name).is_some(),
                row.support == Support::Implemented,
                "{}",
                row.name
            );
        }
    }

    #[test]
    fn a_value_of_the_wrong_type_reads_as_the_default() {
        assert_eq!(view("html_title = 5\n").html_title, "5");
        assert!(view("html_static_path = 'x'\n").html_static_path.is_empty());
        assert!(view("html_static_path = ['x', 5]\n")
            .html_static_path
            .is_empty());
        assert!(!view("html_permalinks = 0\n").html_permalinks);
        let style = |conf_py: &str| view(conf_py).html_style;
        assert_eq!(
            style("html_style = 'a.css'\n"),
            Some(vec!["a.css".to_string()])
        );
        assert_eq!(style("html_style = []\n"), Some(vec![]));
        assert_eq!(style("html_style = 5\n"), None);
        assert_eq!(
            view("html_css_files = [('print.css', {'media': 'print'})]\n").html_css_files,
            [t([s("print.css"), d([("media", s("print"))])])]
        );
        // `config_inited`, which has not run, makes a list of it.
        assert!(view("html_css_files = 'a.css'\n").html_css_files.is_empty());
        assert!(view("html_context = [1]\n").html_context.is_empty());
        assert_eq!(
            view("copyright = ['a', 'b']\n").copyright,
            Copyright::Tuple(vec!["a".to_string(), "b".to_string()])
        );
        assert_eq!(view("master_doc = 'contents'\n").root_doc, "contents");
        assert_eq!(
            view("root_doc = 'a'\nmaster_doc = 'b'\n").root_doc,
            "b".to_string()
        );
        assert_eq!(view("language = None\n").language, "en");
        assert_eq!(
            view("html_sidebars = {'a': ['x.html'], 'b': 'y.html'}\n").html_sidebars,
            [("a".to_string(), vec!["x.html".to_string()])]
        );
        assert_eq!(
            view("numfig_format = {'figure': 'F %s', 'x': None}\n").numfig_format,
            [
                ("section".to_string(), s("Section %s")),
                ("figure".to_string(), s("F %s")),
                ("table".to_string(), s("Table %s")),
                ("code-block".to_string(), s("Listing %s")),
                ("x".to_string(), PyLiteral::None),
            ]
        );
        assert_eq!(
            view("mathjax3_config = {'b': [1], 'a': 2}\n").mathjax3_config,
            Some(d([("b", l([i(1)])), ("a", i(2))]))
        );
        // The hook of MathJax reads these two as they are.
        assert_eq!(view("mathjax_path = None\n").mathjax_path, PyLiteral::None);
        assert_eq!(view("mathjax_options = 'ab'\n").mathjax_options, s("ab"));
    }

    /// The links of an asset list of another type are those of the list
    /// Sphinx makes of it (`S5b/plan5b2/probes/p01_view_values.out`).
    #[test]
    fn asset_lists_of_another_type_convert_as_in_sphinx() {
        for (setting, kind, times) in [
            ("html_css_files", "css_file", 2),
            ("html_js_files", "js_file", 1),
        ] {
            let read = |value: &str| {
                let mut config = from_conf(&format!("{setting} = {value}\n"));
                let records = inited(&mut config).records;
                let view = HtmlConfig::new(&config, Path::new("conf"));
                let links = asset_lists(&view, &load_theme("alabaster").unwrap());
                let entries = match setting {
                    "html_css_files" => view.html_css_files,
                    _ => view.html_js_files,
                };
                (entries, records, links)
            };
            for (value, list) in [
                ("'ab'", "['a', 'b']"),
                ("'a.css'", "['a', '.', 'c', 's', 's']"),
                ("{'a.css': 1, 'b.css': 2}", "['a.css', 'b.css']"),
                ("('a.css',)", "['a.css']"),
            ] {
                let (entries, records, links) = read(value);
                let (expected, _, expected_links) = read(list);
                assert!(!entries.is_empty(), "{setting} = {value}");
                assert_eq!(entries, expected, "{setting} = {value}");
                assert_eq!(links, expected_links, "{setting} = {value}");
                assert_eq!(records, [""; 0], "{setting} = {value}");
            }
            let (entries, records, links) = read("b'ab'");
            assert_eq!(
                entries,
                [PyLiteral::Int(97), PyLiteral::Int(98)],
                "{setting}"
            );
            let dropped = [97, 98].map(|byte| format!("invalid {kind}: {byte}, ignored"));
            assert_eq!(records, vec![dropped; times].concat(), "{setting}");
            assert_eq!(links, read("[]").2, "{setting}: neither is linked");
            assert_ne!(links, read("['a', 'b']").2, "{setting}");
        }
    }

    // oracle: `S5b/plan5b2/probes/p01_view_values.out`.
    #[test]
    fn the_view_holds_a_title_of_another_type() {
        let default = "Project name not set  documentation";
        for (conf_py, docstitle, shorttitle) in [
            ("", s(default), s(default)),
            ("html_title = 'T'\n", s("T"), s("T")),
            ("html_title = 5\n", i(5), i(5)),
            ("html_title = None\n", PyLiteral::None, PyLiteral::None),
            ("html_title = ()\n", t([]), t([])),
            (
                "html_title = [1, 'a']\n",
                l([i(1), s("a")]),
                l([i(1), s("a")]),
            ),
            ("html_short_title = 5\n", s(default), i(5)),
            ("html_short_title = None\n", s(default), PyLiteral::None),
            ("html_title = 5\nhtml_short_title = 'S'\n", i(5), s("S")),
            // The reader's limit: Sphinx holds the `bytes`.
            ("html_title = b'x'\n", s("x"), s("x")),
        ] {
            let view = view(conf_py);
            assert_eq!(view.html_title, py_str(&docstitle), "{conf_py}");
            assert_eq!(view.html_short_title, py_str(&shorttitle), "{conf_py}");
            assert_eq!(view.docstitle, docstitle, "{conf_py}");
            assert_eq!(view.shorttitle, shorttitle, "{conf_py}");
        }
        assert_eq!(view("html_title = 5\n").html_title, "5");
        let title = view("html_title = [1, 'a']\n").html_title;
        assert_eq!(title, "[1, 'a']");
    }

    /// A false value that is not `None` takes `format_date`'s default
    /// (`S5b/plan5b2/probes/p01_view_values.out`). A true one of another
    /// type, on which Sphinx fails, reads as no value.
    #[test]
    fn a_false_last_updated_format_is_the_default_format() {
        for value in ["0", "False", "[]", "()", "{}", "0.0", "''"] {
            let view = view(&format!("html_last_updated_fmt = {value}\n"));
            assert_eq!(view.html_last_updated_fmt.as_deref(), Some(""), "{value}");
        }
        for conf_py in [
            "",
            "html_last_updated_fmt = None\n",
            "html_last_updated_fmt = 5\n",
        ] {
            assert_eq!(view(conf_py).html_last_updated_fmt, None, "{conf_py}");
        }
        let view = view("html_last_updated_fmt = '%Y'\n");
        assert_eq!(view.html_last_updated_fmt.as_deref(), Some("%Y"));
    }

    // oracle: `S5b/plan5b2/probes/p01_view_values.out`.
    #[test]
    fn has_source_is_the_value_given() {
        for (conf_py, given, truth) in [
            ("", PyLiteral::Bool(true), true),
            ("html_copy_source = False\n", PyLiteral::Bool(false), false),
            ("html_copy_source = 1\n", i(1), true),
            ("html_copy_source = 0\n", i(0), false),
            ("html_copy_source = None\n", PyLiteral::None, false),
            ("html_copy_source = 'x'\n", s("x"), true),
            ("html_copy_source = []\n", l([]), false),
        ] {
            let view = view(conf_py);
            assert_eq!(view.has_source, given, "{conf_py}");
            assert_eq!(view.html_copy_source, truth, "{conf_py}");
        }
    }

    /// The indices Sphinx 9.1.0 builds for a project with one Python module
    /// (`S5b/t10b/domain_indices_truthiness.out`).
    #[test]
    fn html_domain_indices_names_what_sphinx_builds() {
        let named =
            |names: &[&str]| DomainIndices::Named(names.iter().map(|n| n.to_string()).collect());
        let modindex = || named(&["py-modindex"]);
        for (value, expected) in [
            ("''", DomainIndices::None),
            ("0", DomainIndices::None),
            ("[]", DomainIndices::None),
            ("()", DomainIndices::None),
            ("None", DomainIndices::None),
            ("False", DomainIndices::None),
            ("{}", DomainIndices::None),
            ("True", DomainIndices::All),
            ("'x'", DomainIndices::None),
            ("'py-modindex'", DomainIndices::None),
            ("['py-modindex']", modindex()),
            ("('py-modindex',)", modindex()),
            ("['nope']", named(&["nope"])),
            ("[1]", DomainIndices::None),
            ("['py-modindex', 1]", modindex()),
            ("{'py-modindex': 1}", modindex()),
        ] {
            let indices = view(&format!("html_domain_indices = {value}\n")).html_domain_indices;
            assert_eq!(indices, expected, "{value}");
        }
        for (value, expected) in [
            ("", DomainIndices::None),
            ("0", DomainIndices::None),
            ("1", DomainIndices::All),
            ("x", DomainIndices::None),
            ("py-modindex", DomainIndices::None),
        ] {
            let mut config = from_conf("");
            config.apply_override("html_domain_indices", value).unwrap();
            let indices = HtmlConfig::new(&config, Path::new("conf")).html_domain_indices;
            assert_eq!(indices, expected, "-D {value}");
        }
    }

    /// `convert_overrides` (`SP/sphinx/config.py:366-374`): a value whose
    /// one type is `bool` takes `0` and `1` from a `-D` and nothing else.
    /// `html_domain_indices` has other types too.
    #[test]
    fn every_bool_value_takes_sphinxs_override_grammar() {
        let mut strict = 0;
        for (name, default, _) in defaults() {
            if !matches!(default, PyLiteral::Bool(_)) || name == "html_domain_indices" {
                continue;
            }
            strict += 1;
            for value in ["x", "true", "False", "", "a,b"] {
                let error = BuildConfig::default()
                    .apply_override(&name, value)
                    .unwrap_err()
                    .to_string();
                assert_eq!(error, format!("'{name}' must be '0' or '1', got '{value}'"));
            }
            for (value, held) in [("0", false), ("1", true)] {
                let mut config = BuildConfig::default();
                assert_eq!(config.apply_override(&name, value).unwrap(), None);
                assert_eq!(config.conf_values[&name], serde_json::json!(held), "{name}");
            }
        }
        assert_eq!(strict, 27);
    }

    #[test]
    fn dropped_values_read_as_defaults() {
        let config = view(
            "import os, datetime\nproject = 'RF1'\n\
             copyright = f'{datetime.date.today().year}, Org'\n\
             html_theme_options = dict(page_width='940px')\n\
             html_static_path = [os.path.join(os.path.dirname(__file__), '_static')]\n",
        );
        assert_eq!(config.project, "RF1");
        assert_eq!(config.copyright, Copyright::Str(String::new()));
        assert!(config.html_static_path.is_empty());
        assert!(config.html_theme_options.is_empty());
    }

    #[test]
    fn css_and_js_records_match_sphinx() {
        let rows = unit_rows("asset_records");
        assert_eq!(rows.len(), 7);
        for row in &rows {
            let config = from_conf(row["conf"].as_str().unwrap());
            let mut records = css_file_records(&config);
            records.extend(js_file_records(&config));
            assert_eq!(serde_json::json!(records), row["records"], "{row}");
        }
    }

    /// The entries of `html_css_files` are read for `epub_css_files` too
    /// only when that is known to be unset, and those of an `epub_css_files`
    /// of its own only when its value is known: Sphinx 9.1.0 over the same
    /// inputs, `S5b/t11/fix1/probe.out`.
    #[test]
    fn a_set_epub_css_files_is_not_html_css_files() {
        const RECORD: &str = "invalid css_file: 1, ignored";
        const EPUB_RECORD: &str = "invalid css_file: 9.5, ignored";
        let twice = [RECORD, RECORD];
        let once = [RECORD];
        let html = "html_css_files = [1]\n";
        for (conf_py, expected) in [
            ("", &twice[..]),
            ("# epub_css_files = []\n", &twice),
            ("my_epub_css_files = [str(5)]\n", &twice),
            ("def f():\n    epub_css_files = [str(5)]\n", &twice),
            ("epub_css_files = []\n", &once),
            ("epub_css_files = [str(5)]\n", &once),
            ("if True:\n    epub_css_files = [str(5)]\n", &once),
            ("epub_css_files = [9.5]\nepub_css_files = [str(5)]\n", &once),
            (
                "epub_css_files = [str(5)]\nepub_css_files = [9.5]\n",
                &[EPUB_RECORD, RECORD],
            ),
            (
                "epub_css_files = [['a=b.css']]\n",
                &["invalid css_file: ['a=b.css'], ignored", RECORD],
            ),
            ("x = epub_css_files = [9.5]\nx.clear()\n", &once),
        ] {
            let config = from_conf(&format!("{html}{conf_py}"));
            assert_eq!(css_file_records(&config), expected, "{conf_py}");
        }
        for (conf_py, key, value) in [
            ("", "epub_css_files", "x"),
            ("", "epub_css_files", ""),
            ("", "epub_css_files.a", "x"),
            ("epub_css_files = [9.5]\n", "epub_css_files", "x"),
        ] {
            let mut config = from_conf(&format!("{html}{conf_py}"));
            config.apply_override(key, value).unwrap();
            // Another override's round trip keeps what the first set.
            config.apply_override("html_title", "T").unwrap();
            assert_eq!(css_file_records(&config), once, "-D {key}={value}");
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sphinx-ultra.yaml");
        // No entry of a YAML `html_css_files` is invalid: a number reads as
        // its text, and anything else is refused.
        for (yaml, expected) in [
            ("html_title: T\n", Setting::Unset),
            ("epub_css_files:\n", Setting::Unset),
            ("epub_css_files: [a.css]\n", Setting::Unknown),
        ] {
            std::fs::write(&path, yaml).unwrap();
            let config = BuildConfig::from_file(&path).unwrap();
            assert_eq!(config.epub_css_files_setting, expected, "{yaml}");
        }
    }

    /// Two names of a dict are a pair, as Python unpacks it; a value that is
    /// no list has no entries (`S5b/t11/shapes.out`).
    #[test]
    fn asset_entries_unpack_as_in_python() {
        let pair = Some((s("a"), s("b")));
        assert_eq!(asset_entry(&s("ab")), Some((s("ab"), d([]))));
        assert_eq!(asset_entry(&l([s("a"), s("b")])), pair);
        assert_eq!(asset_entry(&t([s("a"), s("b")])), pair);
        assert_eq!(asset_entry(&d([("a", i(1)), ("b", i(2))])), pair);
        assert_eq!(asset_entry(&d([("a", i(1))])), None);
        assert_eq!(asset_entry(&PyLiteral::None), None);
        for value in ["'ab'", "{'a': 1}", "None", "5"] {
            let config = from_conf(&format!("html_css_files = {value}\n"));
            assert_eq!(css_file_records(&config), [""; 0], "{value}");
        }
    }

    #[test]
    fn copyright_rewrites_match_sphinx() {
        let rows = unit_rows("copyright");
        assert_eq!(rows.len(), 289);
        let mut mismatches = Vec::new();
        for row in &rows {
            let literal = |key: &str| PyLiteral::from_py_json(&row[key]).unwrap();
            let mut config = if row["input"]["unset"] == true {
                BuildConfig::default()
            } else {
                with_copyright(literal("input"))
            };
            let result = copyright_placeholders(&mut config, &clock_in_2030());
            if let Some(cause) = row["after_placeholders"]["raises"].as_str() {
                let crash = result.map_err(|crash| crash.to_string());
                if !crash
                    .as_ref()
                    .is_err_and(|crash| crash.ends_with(&format!("(exception: {cause})")))
                {
                    mismatches.push(format!("{row}: {crash:?}"));
                }
                continue;
            }
            assert!(result.is_ok(), "{row}");
            let unset = PyLiteral::Str(String::new());
            let held = |config: &BuildConfig| {
                let held = config.conf_literals.get("copyright");
                for name in ["copyright", "project_copyright"] {
                    let value = config.conf_values.get(name);
                    assert_eq!(value, held.map(PyLiteral::to_json).as_ref(), "{row}");
                }
                held.cloned().unwrap_or(unset.clone())
            };
            let after_placeholders = held(&config);
            correct_copyright_year(&mut config, row["epoch"].as_str(), &clock_in_2030());
            let after_year = held(&config);
            let epub_type = row["epub_record"].as_bool().unwrap().then_some("list");
            if after_placeholders != literal("after_placeholders")
                || after_year != literal("final")
                || config.conf_types.get("epub_copyright").copied() != epub_type
            {
                mismatches.push(format!("{row}: {after_placeholders:?}, {after_year:?}"));
            }
        }
        assert_eq!(mismatches, [""; 0]);
    }

    #[test]
    fn copyright_years_are_rewritten_by_sphinxs_rules() {
        let epoch_2021 = Some("1622505600");
        let record = "The config value `epub_copyright' has type `list'; expected `str'.";
        let rows = [
            (s("%Y, Author"), None, s("2030, Author"), false),
            (s("%Y, Author"), epoch_2021, s("2021, Author"), false),
            (
                s("2020-%Y, Author"),
                epoch_2021,
                s("2020-2021, Author"),
                false,
            ),
            (
                s("Copyright %Y Author"),
                epoch_2021,
                s("Copyright 2030 Author"),
                false,
            ),
            (s("%%Y, A"), None, s("%2030, A"), false),
            (s("2030-2030, A"), epoch_2021, s("2030-2021, A"), false),
            (s("2030Author"), epoch_2021, s("2030Author"), false),
            (
                l([s("2030, A"), s("%Y B")]),
                epoch_2021,
                t([s("2021, A"), s("2021 B")]),
                true,
            ),
            (
                t([s("2030, A"), s("%Y B")]),
                epoch_2021,
                t([s("2021, A"), s("2021 B")]),
                false,
            ),
            (l([]), epoch_2021, t([]), true),
            (l([]), None, t([]), false),
            (s("2030, Author"), Some("-1"), s("1969, Author"), false),
            // In 2030 and in 2031.
            (s("2030, A"), Some("1893456000"), s("2030, A"), false),
            (s("2030, A"), Some("1924992000"), s("2030, A"), false),
        ];
        for (value, epoch, expected, recorded) in rows {
            let mut config = with_copyright(value.clone());
            copyright_placeholders(&mut config, &clock_in_2030()).unwrap();
            correct_copyright_year(&mut config, epoch, &clock_in_2030());
            assert_eq!(config.conf_literals["copyright"], expected, "{value:?}");
            let records: &[&str] = if recorded { &[record] } else { &[] };
            assert_eq!(config.validate_confval_types(), records, "{value:?}");
        }
        // A project with an `epub_copyright` of its own: the correction
        // leaves that value as it is.
        let mut config = from_conf("copyright = ['2030, A']\nepub_copyright = 'E'\n");
        correct_copyright_year(&mut config, epoch_2021, &clock_in_2030());
        assert_eq!(config.conf_literals["copyright"], t([s("2021, A")]));
        assert_eq!(config.validate_confval_types(), [""; 0]);
        // A `bytes` has no literal: its text is rewritten.
        let mut config = from_conf("copyright = b'%Y'\n");
        copyright_placeholders(&mut config, &clock_in_2030()).unwrap();
        let copyright = HtmlConfig::new(&config, Path::new("conf")).copyright;
        assert_eq!(copyright, Copyright::Str("2030".to_string()));
    }

    /// The `epub_copyright` record only when the value is known to be
    /// unset: Sphinx 9.1.0 over the same assignments,
    /// `S5b/t10c/fix1/epub.after.out`.
    #[test]
    fn a_set_epub_copyright_is_not_reported() {
        let list = "copyright = ['2030, A', '2030, B']\n";
        let records = |config: &mut BuildConfig| {
            correct_copyright_year(config, Some("1622505600"), &clock_in_2030());
            config.validate_confval_types()
        };
        let record = ["The config value `epub_copyright' has type `list'; expected `str'."];
        for unset in [
            "",
            "# epub_copyright = 'E'\n",
            "my_epub_copyright = 'E' + 'x'\n",
            "def f():\n    epub_copyright = 'E' + 'x'\n",
        ] {
            let mut config = from_conf(&format!("{list}{unset}"));
            assert_eq!(records(&mut config), record, "{unset}");
        }
        for set in [
            "epub_copyright = 'E'\n",
            "epub_copyright = ', '.join(copyright)\n",
            "epub_copyright = 'x' + 'y'\n",
            "epub_copyright = \\\n  ', '.join(copyright)\n",
            "epub_copyright: str = 'E' + 'x'\n",
            "a = epub_copyright = 'E'\n",
            "epub_copyright, a = 'E', 'F'\n",
            "(epub_copyright) = 'E'\n",
            "if True:\n    epub_copyright = 'E' + 'x'\n",
            "for epub_copyright in ['E']:\n    pass\n",
            "globals()['epub_copyright'] = 'E'\n",
            "def f():\n    global epub_copyright\n    epub_copyright = 'E' + 'x'\nf()\n",
            "from os import sep as epub_copyright\n",
            "import os; epub_copyright = os.sep\n",
        ] {
            let mut config = from_conf(&format!("{list}{set}"));
            assert_eq!(records(&mut config), [""; 0], "{set}");
        }
        for value in ["E", ""] {
            let mut config = from_conf(list);
            config.apply_override("epub_copyright", value).unwrap();
            // Another override's round trip keeps what the first set.
            config.apply_override("html_title", "T").unwrap();
            assert_eq!(records(&mut config), [""; 0], "-D epub_copyright={value}");
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sphinx-ultra.yaml");
        let list = "project_copyright: ['2030, A']\n";
        for (rest, expected) in [
            ("", &record[..]),
            ("epub_copyright:\n", &record),
            ("epub_copyright: E\n", &[]),
        ] {
            std::fs::write(&path, format!("{list}{rest}")).unwrap();
            let mut config = BuildConfig::from_file(&path).unwrap();
            assert_eq!(records(&mut config), expected, "{rest}");
        }
    }

    #[test]
    fn copyright_alias_matches_sphinx() {
        let rows = unit_rows("copyright_alias");
        assert_eq!(rows.len(), 11);
        for row in &rows {
            let mut config = from_conf(row["conf"].as_str().unwrap());
            for pair in row["overrides"].as_array().unwrap() {
                let (key, value) = (pair[0].as_str().unwrap(), pair[1].as_str().unwrap());
                assert_eq!(config.apply_override(key, value).unwrap(), None);
            }
            let end = inited(&mut config);
            assert!(end.records.is_empty() && end.error.is_none() && end.crash.is_none());
            assert_eq!(
                HtmlConfig::new(&config, Path::new("conf")).copyright,
                Copyright::Str(row["copyright"].as_str().unwrap().to_string()),
                "{row}"
            );
        }
    }

    #[test]
    fn highlight_options_convert_as_in_sphinx() {
        let rows = unit_rows("highlight_options");
        assert_eq!(rows.len(), 6);
        for row in &rows {
            let mut config = from_conf(row["conf"].as_str().unwrap());
            convert_highlight_options(&mut config);
            let expected = PyLiteral::from_py_json(&row["value"]).unwrap();
            assert_eq!(config.conf_literals["highlight_options"], expected, "{row}");
            assert_eq!(
                config.conf_values["highlight_options"],
                expected.to_json(),
                "{row}"
            );
        }
        let mut config = from_conf("");
        convert_highlight_options(&mut config);
        assert_eq!(config, from_conf(""));
    }

    #[test]
    fn sidebars_and_html4_errors() {
        let sidebars =
            |value: &str| sidebars_string_error(&from_conf(&format!("html_sidebars = {value}\n")));
        let message = |patterns: &str, fixed: &str| {
            Some(format!(
                "Values in 'html_sidebars' must be a list of strings. At least one pattern has \
                 a string value: {patterns}. Change to `html_sidebars = {fixed}`."
            ))
        };
        assert_eq!(
            sidebars("{'**': 'x.html'}"),
            message("'**'", "{'**': ['x.html']}")
        );
        assert_eq!(
            sidebars("{'**': 'x.html', 'index': ['a.html'], 'b*': 'y.html', 't': ('z.html',)}"),
            message(
                "'**', 'b*'",
                "{'**': ['x.html'], 'index': ['a.html'], 'b*': ['y.html'], 't': ('z.html',)}"
            )
        );
        assert_eq!(sidebars("{'**': ['x.html'], 'index': []}"), None);
        assert_eq!(sidebars("{}"), None);

        let html4 = |conf_py: &str| html4_error(&from_conf(conf_py));
        for value in ["True", "1", "'yes'"] {
            assert_eq!(
                html4(&format!("html4_writer = {value}\n")).as_deref(),
                Some(
                    "HTML 4 is no longer supported by Sphinx. (\"html4_writer=True\" detected \
                     in configuration options)"
                ),
                "{value}"
            );
        }
        for conf_py in ["html4_writer = False\n", "html4_writer = 0\n", ""] {
            assert_eq!(html4(conf_py), None, "{conf_py}");
        }
    }

    #[test]
    fn the_hook_runs_its_steps_in_sphinxs_order() {
        let run = |conf_py: &str| {
            let end = inited(&mut from_conf(conf_py));
            (
                end.records,
                end.error.map(|error| error.to_string()),
                end.crash.map(|crash| crash.to_string()),
            )
        };
        let (records, error, crash) = run(
            "copyright = 2026\nhtml_logo = 'nope.png'\nhtml_sidebars = {'a': 'x.html'}\n\
             html4_writer = True\n",
        );
        assert_eq!((records.as_slice(), error), (&[][..], None));
        assert!(crash.unwrap().contains("evaluate_copyright_placeholders"));

        let logo = ["logo file 'nope.png' does not exist"];
        let (records, error, crash) =
            run("html_logo = 'nope.png'\nhtml_sidebars = {'a': 'x.html'}\nhtml4_writer = True\n");
        assert_eq!(
            (records.as_slice(), crash),
            (&logo.map(String::from)[..], None)
        );
        assert!(error.unwrap().starts_with("Values in 'html_sidebars'"));

        let (records, error, crash) = run("html_logo = 'nope.png'\nhtml4_writer = True\n");
        assert_eq!(
            (records.as_slice(), crash),
            (&logo.map(String::from)[..], None)
        );
        assert!(error.unwrap().starts_with("HTML 4 is no longer supported"));

        let (records, error, crash) = run("html_logo = 'nope.png'\n");
        assert_eq!(
            (records.as_slice(), error, crash),
            (&logo.map(String::from)[..], None, None)
        );
    }

    #[test]
    fn notices_name_each_unsupported_value_once() {
        let config = from_conf(
            "html_additional_pages = {'a': 'a.html'}\nhtml_split_index = True\n\
             html_use_opensearch = 'https://x'\nhtml_file_suffix = '.htm'\n\
             html_link_suffix = '.htm'\n\
             html_context = {'css_files': [], 'script_files': [], 'ok': 1}\n\
             html_search_language = 'de'\nhtml_search_options = {'a': 1}\n\
             html_search_scorer = 's.js'\nmathjax_config = {'a': 1}\n\
             mathjax2_config = {'a': 1}\nmathjax_config_path = 'm.js'\nlanguage = 'de'\n\
             trim_footnote_reference_space = True\nshow_authors = True\n\
             option_emphasise_placeholders = True\nlocale_dirs = ['l10n']\n",
        );
        let ignored =
            |name: &str| format!("{name} is not supported by sphinx-ultra and is ignored");
        let expected = [
            ignored("html_additional_pages"),
            ignored("html_split_index"),
            ignored("html_use_opensearch"),
            ignored("html_file_suffix"),
            ignored("html_link_suffix"),
            ignored("html_context['css_files']"),
            ignored("html_context['script_files']"),
            ignored("html_search_language"),
            ignored("html_search_options"),
            ignored("html_search_scorer"),
            ignored("mathjax_config"),
            ignored("mathjax2_config"),
            ignored("mathjax_config_path"),
            "language 'de' is not translated by sphinx-ultra: interface strings, the search \
             language and dates stay English"
                .to_string(),
            ignored("trim_footnote_reference_space"),
            ignored("show_authors"),
            ignored("option_emphasise_placeholders"),
            ignored("locale_dirs"),
        ];
        assert_eq!(expected.len(), 18);
        for native in [false, true] {
            assert_eq!(notices(&config, native), expected);
        }

        for quiet in [
            "",
            "html_additional_pages = {}\nhtml_split_index = False\nhtml_use_opensearch = ''\n\
             html_file_suffix = None\nhtml_link_suffix = None\nhtml_context = {'ok': 1}\n\
             html_search_language = None\nhtml_search_options = {}\nhtml_search_scorer = ''\n\
             mathjax_config = None\nmathjax2_config = None\nmathjax_config_path = ''\n\
             language = 'en'\ntrim_footnote_reference_space = False\nshow_authors = False\n\
             option_emphasise_placeholders = False\nlocale_dirs = ['locales']\n",
            "language = None\n",
            "html_split_index = 0\nshow_authors = None\n",
            // False in Python's sense, whatever Sphinx's default is.
            "html_use_opensearch = False\n",
            "html_use_opensearch = None\n",
            "html_search_options = None\n",
            "html_additional_pages = []\nhtml_search_scorer = 0\nmathjax_config = {}\n\
             mathjax2_config = {}\n",
            // Another task's lines.
            "html_theme_path = ['x']\nhtml_output_encoding = 'latin-1'\n",
        ] {
            assert_eq!(notices(&from_conf(quiet), false), [""; 0], "{quiet}");
        }
        // Sphinx reads `locales` for the default and nothing for `[]`.
        assert_eq!(
            notices(&from_conf("locale_dirs = []\n"), false),
            [ignored("locale_dirs")]
        );
        // Sphinx tests these two with `is not None`: `''` takes the suffix
        // off (`S5b/t10b/fix2/false_values.after.out`).
        for key in ["html_file_suffix", "html_link_suffix"] {
            assert_eq!(
                notices(&from_conf(&format!("{key} = ''\n")), false),
                [ignored(key)]
            );
            let mut config = from_conf("");
            assert_eq!(config.apply_override(key, "").unwrap(), None);
            assert_eq!(notices(&config, false), [ignored(key)], "-D {key}=");
        }

        let dir = tempfile::tempdir().unwrap();
        let yaml = |text: &str| {
            let path = dir.path().join("sphinx-ultra.yaml");
            std::fs::write(&path, text).unwrap();
            notices(&BuildConfig::from_file(&path).unwrap(), true)
        };
        assert_eq!(
            yaml("html_use_opensearch: true\nhtml_search_options:\n  a: 1\n"),
            [
                ignored("html_use_opensearch"),
                ignored("html_search_options")
            ]
        );
        assert_eq!(
            yaml("html_use_opensearch: false\nhtml_search_options: null\n"),
            [""; 0]
        );
    }

    /// A setting with two names is one value: an unevaluable name that
    /// loses to the other has no line, and one that wins says whose value
    /// the build takes. Which wins: `S5b/t10c/two_names.out`.
    #[test]
    fn an_unevaluated_name_yields_to_its_settings_other_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("conf.py");
        let lines = |conf_py: &str, overrides: &[(&str, &str)], native: bool| {
            std::fs::write(&path, conf_py).unwrap();
            let mut config = BuildConfig::from_conf_py(&path).unwrap();
            for (key, value) in overrides {
                assert_eq!(config.apply_override(key, value).unwrap(), None);
            }
            let read = notices(&config, native);
            // The rewrites set `copyright` under both its names.
            inited(&mut config);
            correct_copyright_year(&mut config, None, &clock_in_2030());
            assert_eq!(notices(&config, native), read, "{conf_py}");
            read
        };
        let line = |line: usize, key: &str, used: &str, native: bool| {
            let form = if native {
                format!(
                    "`sphinx-ultra SOURCEDIR OUTPUTDIR -D {key}=<value>` (`sphinx-ultra build` \
                     takes no -D)"
                )
            } else {
                format!("-D {key}=<value>")
            };
            format!(
                "{}:{line}: sphinx-ultra cannot evaluate {key}; the build uses {used} for it; \
                 set the value with {form}",
                path.display()
            )
        };
        let default = "Sphinx's default";
        for (winner, loser) in ALIASES {
            let of_loser = format!("the value of {loser}");
            let unevaluable = |name: &str| format!("{name} = str('x')\n");
            let literal = |name: &str| format!("{name} = 'y'\n");
            for native in [false, true] {
                let nothing: [String; 0] = [];
                // The losing name.
                let conf_py = unevaluable(loser);
                assert_eq!(
                    lines(&conf_py, &[], native),
                    [line(1, loser, default, native)]
                );
                assert_eq!(lines(&conf_py, &[(winner, "z")], native), nothing);
                assert_eq!(lines(&conf_py, &[(loser, "z")], native), nothing);
                let conf_py = unevaluable(loser) + &literal(winner);
                assert_eq!(lines(&conf_py, &[], native), nothing);
                assert_eq!(lines(&conf_py, &[(winner, "z")], native), nothing);

                // The winning one.
                let conf_py = unevaluable(winner);
                assert_eq!(
                    lines(&conf_py, &[], native),
                    [line(1, winner, default, native)]
                );
                let taken = [line(1, winner, &of_loser, native)];
                assert_eq!(lines(&conf_py, &[(loser, "z")], native), taken);
                assert_eq!(lines(&conf_py, &[(winner, "z")], native), nothing);
                let conf_py = unevaluable(winner) + &literal(loser);
                assert_eq!(lines(&conf_py, &[], native), taken);
                assert_eq!(lines(&conf_py, &[(loser, "z")], native), taken);
                assert_eq!(lines(&conf_py, &[(winner, "z")], native), nothing);

                // Both: neither has a value to take.
                let conf_py = unevaluable(winner) + &unevaluable(loser);
                assert_eq!(
                    lines(&conf_py, &[], native),
                    [
                        line(1, winner, default, native),
                        line(2, loser, default, native)
                    ]
                );
                assert_eq!(lines(&conf_py, &[(winner, "z")], native), nothing);
                assert_eq!(lines(&conf_py, &[(loser, "z")], native), taken);
            }
        }
    }

    /// Ruling 5's lines: a value `conf.py` computes reads as its default and
    /// is named first, unless a `-D` sets it.
    #[test]
    fn unevaluated_keys_notice_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("conf.py");
        let read = |conf_py: &str| {
            std::fs::write(&path, conf_py).unwrap();
            BuildConfig::from_conf_py(&path).unwrap()
        };
        let line = |line: usize, key: &str, form: &str| {
            format!(
                "{}:{line}: sphinx-ultra cannot evaluate {key}; the build uses Sphinx's default \
                 for it; set the value with {form}",
                path.display()
            )
        };
        let split = "html_split_index is not supported by sphinx-ultra and is ignored".to_string();
        let mut config = read("copyright = f'{x}'\nhtml_split_index = True\n");
        assert_eq!(
            notices(&config, false),
            [line(1, "copyright", "-D copyright=<value>"), split.clone()]
        );
        assert_eq!(
            notices(&config, true),
            [
                line(
                    1,
                    "copyright",
                    "`sphinx-ultra SOURCEDIR OUTPUTDIR -D copyright=<value>` \
                     (`sphinx-ultra build` takes no -D)"
                ),
                split.clone()
            ]
        );
        config.apply_override("copyright", "X").unwrap();
        for native in [false, true] {
            assert_eq!(notices(&config, native), [split.as_str()]);
        }

        // An import, and each name of a chained assignment.
        let form = |key: &str| format!("-D {key}=<value>");
        for (conf_py, keys) in [
            ("from pkg import __version__ as release\n", &["release"][..]),
            ("import version\n", &["version"]),
            ("from x import html_title\n", &["html_title"]),
            ("import os\nfrom version import a as b\n", &[]),
            ("from x import release\nrelease = '1'\n", &[]),
            ("release = version = f()\n", &["release", "version"]),
            (
                "html_logo = x = html_favicon = f()\n",
                &["html_logo", "html_favicon"],
            ),
            ("a.b = release = version = '1'\n", &["release", "version"]),
            ("release = version = '1'\n", &[]),
            ("def setup(app):\n    release = app.config.release\n", &[]),
        ] {
            let expected: Vec<_> = keys.iter().map(|key| line(1, key, &form(key))).collect();
            assert_eq!(notices(&read(conf_py), false), expected, "{conf_py}");
        }
        assert_eq!(
            notices(&read("from x import html_context\n"), false),
            [format!(
                "{}:1: sphinx-ultra cannot evaluate html_context; the build uses Sphinx's \
                 default for it; set its entries with -D html_context.<name>=<value>",
                path.display()
            )]
        );

        let config = read("html_split_index = 0\nshow_authors = False\n");
        assert_eq!(notices(&config, false), [""; 0]);

        // A dict is set entry by entry. An entry of the command line, which
        // a `-A` and a dotted `-D` add, does not stand for the dict.
        let dotted = |key: &str, native: bool| {
            if native {
                format!(
                    "`sphinx-ultra SOURCEDIR OUTPUTDIR -D {key}.<name>=<value>` \
                     (`sphinx-ultra build` takes no -D)"
                )
            } else {
                format!("-D {key}.<name>=<value>")
            }
        };
        let dict_line = |key: &str, entries: bool, native: bool| {
            let (used, set) = if entries {
                (
                    "Sphinx's default for it with the entries the command line gives",
                    "the others",
                )
            } else {
                ("Sphinx's default for it", "its entries")
            };
            format!(
                "{}:1: sphinx-ultra cannot evaluate {key}; the build uses {used}; set {set} with \
                 {}",
                path.display(),
                dotted(key, native)
            )
        };
        for key in [
            "html_theme_options",
            "html_context",
            "html_sidebars",
            "mathjax_options",
            "highlight_options",
            "numfig_format",
        ] {
            for native in [false, true] {
                let mut config = read(&format!("{key} = dict(a=1)\n"));
                assert_eq!(notices(&config, native), [dict_line(key, false, native)]);
                // Sphinx refuses it, so it sets nothing.
                assert!(config.apply_override(key, "x").unwrap().is_some());
                assert_eq!(notices(&config, native), [dict_line(key, false, native)]);
                config.apply_override(&format!("{key}.x"), "1").unwrap();
                assert_eq!(notices(&config, native), [dict_line(key, true, native)]);
            }
        }
        let mut config = read("html_context = dict(a=1)\n");
        config.define_html_context("x", "1");
        for native in [false, true] {
            assert_eq!(
                notices(&config, native),
                [dict_line("html_context", true, native)]
            );
        }
        // Sphinx's default for these is `None`, which a whole `-D` sets.
        for key in ["mathjax3_config", "mathjax4_config"] {
            for native in [false, true] {
                let mut config = read(&format!("{key} = dict(a=1)\n"));
                let whole = if native {
                    format!(
                        "`sphinx-ultra SOURCEDIR OUTPUTDIR -D {key}=<value>` (`sphinx-ultra \
                         build` takes no -D)"
                    )
                } else {
                    format!("-D {key}=<value>")
                };
                assert_eq!(notices(&config, native), [line(1, key, &whole)]);
                config.apply_override(&format!("{key}.x"), "1").unwrap();
                assert_eq!(notices(&config, native), [dict_line(key, true, native)]);
                config.apply_override(key, "y").unwrap();
                assert_eq!(notices(&config, native), [""; 0]);
            }
        }

        // One line per key, the last assignment's, in the file's order.
        let config = read("release = f(1)\nhtml_title = f(2)\nrelease = f(3)\n");
        assert_eq!(
            notices(&config, false),
            [
                line(2, "html_title", "-D html_title=<value>"),
                line(3, "release", "-D release=<value>"),
            ]
        );
        // An evaluated value stands, so no default does: the reader's own
        // line about the dropped statement is printed, as for a key that is
        // not the writer's.
        let config = read("release = '1.0'\nrelease = f(1)\nauthor = f(2)\n");
        assert_eq!(release(&config), "1.0");
        assert_eq!(config.unevaluated_html_keys, []);
        assert_eq!(notices(&config, false), [""; 0]);
    }

    fn theme(name: &str) -> Theme {
        load_theme(name).unwrap_or_else(|| panic!("no theme {name}"))
    }

    // oracle: `S5b/plan5b1/probes/ws_init_probe.out`; the undotted unknown
    // name and the empty one, `S5b/design/revision_probe2.out`.
    #[test]
    fn pygments_style_choice_follows_sphinx() {
        const ALABASTER: &str = "alabaster.support.Alabaster";
        for (configured, theme_name, style) in [
            (None, "alabaster", ALABASTER),
            (None, "basic", "none"),
            (Some(""), "alabaster", ""),
            (Some("sphinx"), "alabaster", "sphinx"),
            (Some("none"), "alabaster", "none"),
            (Some(ALABASTER), "basic", ALABASTER),
        ] {
            assert_eq!(
                pygments_style(configured, &theme(theme_name)),
                StyleChoice::Vendored(style.to_string()),
                "{configured:?} under {theme_name}"
            );
        }
        for (configured, theme_name, fallback) in [
            ("monokai", "alabaster", ALABASTER),
            ("default", "basic", "none"),
            ("no.such.Style", "alabaster", ALABASTER),
            ("sphinx.pygments_styles.SphinxStyle", "alabaster", ALABASTER),
        ] {
            assert_eq!(
                pygments_style(Some(configured), &theme(theme_name)),
                StyleChoice::Fallback {
                    notice: format!(
                        "pygments_style '{configured}' is not supported by sphinx-ultra: the \
                         style '{fallback}' is used"
                    ),
                    style: fallback.to_string(),
                },
                "{configured} under {theme_name}"
            );
        }
        let module = |name: &str| format!("Could not find style module 'pygments.styles.{name}'.");
        let class =
            |stem: &str| format!("Could not find style class '{stem}Style' in style module.");
        for (configured, message) in [
            ("nosuchstyle", module("nosuchstyle")),
            ("Monokai", module("Monokai")),
            ("paraiso_dark", class("Paraiso_Dark")),
            ("_mapping", class("_Mapping")),
        ] {
            let StyleChoice::Crash(crash) = pygments_style(Some(configured), &theme("alabaster"))
            else {
                panic!("{configured} does not crash");
            };
            assert_eq!(crash.exception, "pygments.util.ClassNotFound");
            assert_eq!(crash.message, message);
            assert_eq!(crash.category, None);
            assert!(!crash.deliberate);
        }

        assert_eq!(pygments_css(ALABASTER).unwrap().len(), 5263);
        assert_eq!(pygments_css("sphinx").unwrap().len(), 4908);
        assert_eq!(pygments_css(""), pygments_css("sphinx"));
        assert_eq!(pygments_css("none").unwrap().len(), 533);
        assert_eq!(pygments_css("monokai"), None);
    }

    // oracle: `S5b/plan5b1/probes/ws_init_probe.out`.
    #[test]
    fn math_renderer_choice_follows_sphinx() {
        let imgmath = ["sphinx.ext.imgmath".to_string()];
        let notice = "html_math_renderer 'imgmath' is not supported by sphinx-ultra: math is \
                      written for MathJax";
        let unknown = |name: &str| Err(format!("Unknown math_renderer '{name}' is given."));
        for (configured, extensions, expected) in [
            (None, &[][..], Ok(None)),
            (Some("mathjax"), &[], Ok(None)),
            (Some("mathjax"), &imgmath, Ok(None)),
            (None, &imgmath, Ok(Some(notice.to_string()))),
            (Some("imgmath"), &imgmath, Ok(Some(notice.to_string()))),
            (Some("imgmath"), &[], unknown("imgmath")),
            (Some("nosuch"), &imgmath, unknown("nosuch")),
            (Some(""), &[], unknown("")),
        ] {
            assert_eq!(
                math_renderer(configured, extensions),
                expected,
                "{configured:?} with {extensions:?}"
            );
        }
    }

    // oracle: `S5b/plan5b1/probes/ws_static_probe.out` and
    // `write_step_probe.out`.
    #[test]
    fn path_validators_follow_sphinx() {
        type Validator = fn(&mut BuildConfig, &Path, &Path) -> (Vec<String>, Option<SphinxCrash>);
        // The value, the records without the key, the list left (`None`:
        // the value is not changed) and the cause of the crash.
        type Row<'a> = (&'a str, Vec<String>, Option<&'a [&'a str]>, Option<String>);
        let missing = |names: &[&str]| -> Vec<String> {
            let names = names.iter();
            names
                .map(|name| format!("entry '{name}' does not exist"))
                .collect()
        };
        let not_iterable = |name: &str| Some(format!("'{name}' object is not iterable"));
        let no_path = |name: &str| {
            Some(format!(
                "unsupported operand type(s) for /: '_StrPath' and '{name}'"
            ))
        };
        let dir = tempfile::tempdir().unwrap();
        for (parent, name) in [("_static", "a.css"), ("assets", "extra.css")] {
            let parent = dir.path().join(parent);
            std::fs::create_dir(&parent).unwrap();
            std::fs::write(parent.join(name), "").unwrap();
        }
        let rows: [Row; 13] = [
            (
                "['_static', 'missing_static', 'assets/extra.css']",
                missing(&["missing_static"]),
                Some(&["_static", "assets/extra.css"]),
                None,
            ),
            ("('_static',)", vec![], Some(&["_static"]), None),
            (
                "'_static'",
                missing(&["_", "s", "t", "a", "t", "i", "c"]),
                Some(&[]),
                None,
            ),
            (
                "{'_static': 1, 'nope': 2}",
                missing(&["nope"]),
                Some(&["_static"]),
                None,
            ),
            ("b''", vec![], Some(&[]), None),
            ("None", vec![], None, not_iterable("NoneType")),
            ("5", vec![], None, not_iterable("int")),
            ("True", vec![], None, not_iterable("bool")),
            ("1.5", vec![], None, not_iterable("float")),
            ("b'_s'", vec![], None, no_path("int")),
            ("['_static', 2]", vec![], None, no_path("int")),
            ("[None]", vec![], None, no_path("NoneType")),
            (
                "['missing', 5]",
                missing(&["missing"]),
                None,
                no_path("int"),
            ),
        ];
        let validators: [(&str, Validator); 2] = [
            ("html_static_path", validate_static_path),
            ("html_extra_path", validate_extra_path),
        ];
        for (key, validate) in validators {
            let run = |conf_py: &str| {
                let path = dir.path().join("conf.py");
                std::fs::write(&path, conf_py).unwrap();
                let mut config = BuildConfig::from_conf_py(&path).unwrap();
                let before = config.conf_values.get(key).cloned();
                let end = validate(&mut config, dir.path(), &dir.path().join("_out"));
                (config, before, end)
            };
            let (config, _, end) = run("");
            assert_eq!(end, (vec![], None), "{key} unset");
            assert!(!config.conf_values.contains_key(key));

            for (value, records, list, cause) in &rows {
                let conf_py = format!("{key} = {value}\n");
                let (config, before, (found, crash)) = run(&conf_py);
                let records: Vec<String> = records.iter().map(|r| format!("{key} {r}")).collect();
                assert_eq!(found, records, "{conf_py}");
                let after = &config.conf_values[key];
                match list {
                    Some(list) => {
                        assert_eq!(*after, serde_json::json!(list), "{conf_py}");
                        assert!(!config.discovery_types.contains_key(key), "{conf_py}");
                        let typed = match key {
                            "html_static_path" => &config.html_static_path,
                            _ => &config.html_extra_path,
                        };
                        let list: Vec<PathBuf> = list.iter().map(PathBuf::from).collect();
                        assert_eq!(*typed, list, "{conf_py}");
                    }
                    None => assert_eq!(Some(after), before.as_ref(), "{conf_py}"),
                }
                let crash = crash.map(|crash| {
                    assert_eq!(crash.exception, "sphinx.errors.ExtensionError");
                    let category = "Extension error (sphinx.builders.html)";
                    assert_eq!(crash.category, Some(category));
                    assert!(!crash.deliberate);
                    crash.message
                });
                let expected = cause.as_ref().map(|cause| {
                    format!(
                        "Handler <function validate_{key} at 0x...> for event 'config-inited' \
                         threw an exception (exception: {cause})"
                    )
                });
                assert_eq!(crash, expected, "{conf_py}");
            }

            // oracle: `S5b/t12c/fix1/validators.before.out`. The output
            // directory, which does not exist yet; the value, the record
            // and the list left.
            for (outdir, value, record, list) in [
                (
                    "_build",
                    "['_build']",
                    Some("'_build' is placed inside outdir"),
                    &[][..],
                ),
                (
                    "_build",
                    "['_build/x']",
                    Some("'_build/x' does not exist"),
                    &[],
                ),
                ("build/html", "['build']", None, &["build"]),
                (
                    "_out",
                    "['missing/../_static']",
                    None,
                    &["missing/../_static"],
                ),
                (
                    "_out",
                    "['missing/../nope']",
                    Some("'missing/../nope' does not exist"),
                    &[],
                ),
            ] {
                let conf_py = format!("{key} = {value}\n");
                let mut config = from_conf(&conf_py);
                let outdir = dir.path().join(outdir.split('/').collect::<PathBuf>());
                let (records, crash) = validate(&mut config, dir.path(), &outdir);
                assert_eq!(crash, None, "{conf_py}");
                let expected = record.map(|record| format!("{key} entry {record}"));
                assert_eq!(records, Vec::from_iter(expected), "{conf_py}");
                let after = &config.conf_values[key];
                assert_eq!(*after, serde_json::json!(list), "{conf_py}");
                assert!(!outdir.exists());
            }
        }
    }

    /// The copy refuses a file-system root; the list keeps it, for
    /// discovery's exclusions and the `.buildinfo` hash.
    // oracle: `S5b/t12c/fix3/root_list.out`.
    #[test]
    fn a_file_system_root_stays_in_the_list() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("ok")).unwrap();
        for key in ["html_static_path", "html_extra_path"] {
            let validate = match key {
                "html_static_path" => validate_static_path,
                _ => validate_extra_path,
            };
            let check = |value: &str, missing: &[&str], list: &[&str]| {
                let mut config = from_conf(&format!("{key} = {value}\n"));
                let (records, crash) = validate(&mut config, dir.path(), &dir.path().join("_out"));
                assert_eq!(crash, None, "{value}");
                let expected = missing
                    .iter()
                    .map(|entry| format!("{key} entry '{entry}' does not exist"));
                assert_eq!(records, Vec::from_iter(expected), "{value}");
                assert_eq!(config.conf_values[key], serde_json::json!(list), "{value}");
            };
            check("'/x'", &["x"], &["/"]);
            check("['/']", &[], &["/"]);
            check("['/', 'nope', 'ok']", &["nope"], &["/", "ok"]);
            if cfg!(unix) {
                check("['/usr/..']", &[], &["/usr/.."]);
            }
        }
    }

    // oracle: `S5b/plan5b1/probes/ws_static_probe.out`, "inside outdir".
    #[test]
    fn an_entry_inside_the_output_directory_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let outdir = dir.path().join("_out");
        std::fs::create_dir_all(outdir.join("keep")).unwrap();
        std::fs::create_dir(dir.path().join("_static")).unwrap();
        let mut config = from_conf("html_static_path = ['_out/keep', '_out', '_static']\n");
        let (records, crash) = validate_static_path(&mut config, dir.path(), &outdir);
        assert_eq!(crash, None);
        assert_eq!(
            records,
            [
                "html_static_path entry '_out/keep' is placed inside outdir",
                "html_static_path entry '_out' is placed inside outdir",
            ]
        );
        let expected = serde_json::json!(["_static"]);
        assert_eq!(config.conf_values["html_static_path"], expected);
    }

    // oracle: `S5b/plan5b2/probes/p02_settings.out`, section 2.
    #[test]
    fn writer_config_follows_the_configuration() {
        let writer = |conf_py: &str| {
            let (dir, config) = crate::html::context::test_config(conf_py, &[]);
            WriterConfig::new(&HtmlConfig::new(&config, dir.path()), &config)
        };
        let format = |figtype: &str, format: &str| (figtype.to_string(), s(format));

        let defaults = writer("");
        assert!(defaults.html_permalinks);
        assert!(defaults.html_compact_lists);
        assert!(defaults.html_scaled_image_link);
        assert!(defaults.math_numfig);
        assert!(!defaults.numfig);
        assert_eq!(defaults.html_permalinks_icon, "¶");
        assert_eq!(defaults.html_secnumber_suffix, ". ");
        assert_eq!(defaults.html_codeblock_linenos_style, "inline");
        assert_eq!(defaults.highlight_options, []);
        assert_eq!(
            defaults.numfig_format,
            [
                format("section", "Section %s"),
                format("figure", "Fig. %s"),
                format("table", "Table %s"),
                format("code-block", "Listing %s"),
            ]
        );
        assert_eq!(defaults.math_numsep, ".");
        assert_eq!(defaults.mathjax_inline, ["\\(", "\\)"]);
        assert_eq!(defaults.mathjax_display, ["\\[", "\\]"]);

        let set = writer(
            "html_permalinks = False\n\
             html_permalinks_icon = '<b>#</b>'\n\
             html_secnumber_suffix = ' - '\n\
             html_compact_lists = False\n\
             html_scaled_image_link = False\n\
             html_codeblock_linenos_style = 'table'\n\
             numfig = True\n\
             numfig_format = {'figure': 'Figure %s', 'x': None}\n\
             math_numfig = False\n\
             math_numsep = '-'\n\
             mathjax_inline = ['$', '$']\n\
             mathjax_display = ['$$', '$$']\n",
        );
        assert!(!set.html_permalinks);
        assert_eq!(set.html_permalinks_icon, "<b>#</b>");
        assert_eq!(set.html_secnumber_suffix, " - ");
        assert!(!set.html_compact_lists);
        assert!(!set.html_scaled_image_link);
        assert_eq!(set.html_codeblock_linenos_style, "table");
        assert!(set.numfig);
        assert_eq!(set.numfig_format.len(), 5);
        assert_eq!(set.numfig_format[1], format("figure", "Figure %s"));
        assert_eq!(set.numfig_format[4], ("x".to_string(), PyLiteral::None));
        assert!(!set.math_numfig);
        assert_eq!(set.math_numsep, "-");
        assert_eq!(set.mathjax_inline, ["$", "$"]);
        assert_eq!(set.mathjax_display, ["$$", "$$"]);

        let by_language = writer("highlight_options = {'python': {'stripall': True}}\n");
        let stripall = d([("stripall", PyLiteral::Bool(true))]);
        assert_eq!(by_language.highlight_options_of("python"), Some(&stripall));
        assert_eq!(by_language.highlight_options_of("c"), None);

        // The old form, which `config-inited` converts.
        let old_form = writer("highlight_options = {'stripall': True}\n");
        assert_eq!(old_form.highlight_options_of("default"), Some(&stripall));
    }
}
